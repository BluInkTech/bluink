// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::{
    Application,
    error::{Result, internal_error, internal_message, invalid_request},
};
use crate::catalogue;
use crate::domain::project::{
    facets, properties, tags,
    types::{ChoiceAppearance, MetadataFieldValueType},
};
use crate::store::Store;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Load one observed declaration, prepare its edit, then commit against that revision.
/// The writer still enforces declaration relationships and cross-record invariants.
pub(super) fn edit_declaration<T: DeserializeOwned + Serialize>(
    store: &Store,
    kind: &str,
    key: &str,
    expected_revision: Option<&str>,
    edit: impl FnOnce(Option<T>) -> Result<T>,
) -> Result<Value> {
    let id = crate::domain::project::named_items::id(kind, key);
    let existing = store.read(|tx| crate::store::item::read(tx, &id, true))?;
    let revision = existing.as_ref().and_then(|item| item["revision"].as_str());
    if expected_revision.is_some_and(|expected| revision != Some(expected)) {
        return Err(invalid_request(
            "This declaration changed. Reload it before saving.",
        ));
    }
    let declaration = existing
        .as_ref()
        .filter(|item| item["meta"]["state"] == "active")
        .map(|item| serde_json::from_value::<T>(item["content"].clone()))
        .transpose()
        .map_err(internal_error)?;
    let mut content = serde_json::to_value(edit(declaration)?).map_err(internal_error)?;
    content
        .as_object_mut()
        .ok_or_else(|| internal_message("Declaration attributes must be an object"))?
        .insert("key".into(), json!(key));
    Ok(crate::store::commands::write(
        store,
        json!({"id":id,"meta":{"type":kind,"state":"active","title":key},"content":content}),
        revision,
        &crate::time::utc_date(jiff::Timestamp::now()).to_string(),
    )?)
}

pub(crate) fn create_property(store: &Store, input: &Value) -> Result<Value> {
    let key = input.get("key").and_then(Value::as_str).unwrap_or("");
    let declaration = properties::new_declaration(key, input).map_err(invalid_request)?;
    edit_declaration(
        store,
        "property",
        key,
        None,
        |existing: Option<properties::Declaration>| {
            if existing.is_some() {
                return Err(invalid_request(format!("Property {key} already exists.")));
            }
            Ok(declaration)
        },
    )
}

/// Add choices without changing existing values; an authored order needs a revision.
pub(crate) fn update_property_options(
    store: &Store,
    key: &str,
    requested_type: &str,
    additions: &Value,
    appearance: Option<BTreeMap<String, ChoiceAppearance>>,
    order: Option<Vec<String>>,
    expected_revision: Option<&str>,
) -> Result<Value> {
    let additions =
        properties::option_additions(key, requested_type, additions).map_err(invalid_request)?;
    if order.is_some() && expected_revision.is_none() {
        return Err(invalid_request(
            "Reordering choices requires the property's expected revision.",
        ));
    }
    edit_declaration(store, "property", key, expected_revision, |existing| {
        let declaration =
            existing.ok_or_else(|| invalid_request(format!("Property {key} does not exist.")))?;
        properties::update_options(
            key,
            declaration,
            requested_type,
            additions,
            appearance,
            order,
        )
        .map_err(invalid_request)
    })
}

pub(crate) fn create_label(store: &Store, key: &str) -> Result<Value> {
    facets::validate_label_key(key).map_err(invalid_request)?;
    edit_declaration(
        store,
        "label",
        key,
        None,
        |existing: Option<BTreeMap<String, Value>>| {
            if existing.is_some() {
                return Err(invalid_request(format!("Label {key} already exists.")));
            }
            Ok(BTreeMap::new())
        },
    )
}

fn today() -> String {
    crate::time::utc_date(jiff::Timestamp::now()).to_string()
}

/// A trimmed, valid tag name, as the writer will store it.
fn tag_name(name: &str) -> Result<&str> {
    let name = name.trim();
    tags::validate_name(name).map_err(invalid_request)?;
    Ok(name)
}

/// Creates a tag with a fresh identity. The writer checks that no active tag
/// already has the name in any case.
pub(crate) fn create_tag(store: &Store, name: &str) -> Result<catalogue::Tag> {
    let name = tag_name(name)?;
    let item = crate::store::commands::write(
        store,
        json!({"meta":{"type":"tag","state":"active","title":name},"content":{"name":name}}),
        None,
        &today(),
    )?;
    tag_record(&item)
}

/// The active tag record `id`, or a clear error when there is none.
fn active_tag(store: &Store, id: &str) -> Result<Value> {
    crate::domain::project::identity::ItemId::try_from(id).map_err(invalid_request)?;
    store
        .read(|tx| crate::store::item::read(tx, id, true))?
        .filter(|item| item["meta"]["type"] == "tag" && item["meta"]["state"] == "active")
        .ok_or_else(|| invalid_request("Unknown tag."))
}

/// Renames a tag in one write to its own record; notes keep its ID.
pub(crate) fn rename_tag(store: &Store, id: &str, name: &str) -> Result<catalogue::Tag> {
    let name = tag_name(name)?;
    let existing = active_tag(store, id)?;
    let mut content = existing["content"].clone();
    content["name"] = json!(name);
    let item = crate::store::commands::write(
        store,
        json!({"id":id,"meta":{"title":name},"content":content}),
        existing["revision"].as_str(),
        &today(),
    )?;
    tag_record(&item)
}

/// Archives a tag; the writer refuses while any active item still has it.
pub(crate) fn remove_tag(store: &Store, id: &str) -> Result<()> {
    let existing = active_tag(store, id)?;
    crate::store::commands::metadata(
        store,
        id,
        existing["revision"].as_str(),
        serde_json::Map::from_iter([("state".into(), json!("archived"))]),
        false,
    )?;
    Ok(())
}

fn tag_record(item: &Value) -> Result<catalogue::Tag> {
    Ok(catalogue::Tag {
        id: item["id"]
            .as_str()
            .ok_or_else(|| internal_message("Tag has no ID."))?
            .to_owned(),
        name: item["content"]["name"]
            .as_str()
            .ok_or_else(|| internal_message("Tag has no name."))?
            .to_owned(),
    })
}

#[derive(Deserialize, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(optional_fields = nullable))]
pub(crate) struct CreatePropertyRequest {
    key: String,
    value_type: MetadataFieldValueType,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    options: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(optional_fields = nullable))]
pub(crate) struct UpdatePropertyOptionsRequest {
    key: String,
    value_type: MetadataFieldValueType,
    /// Options to add; existing ones are kept.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    options: Option<Vec<String>>,
    /// When given, replaces how every option looks; options left out are automatic.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    option_appearance: Option<std::collections::BTreeMap<String, ChoiceAppearance>>,
    /// Complete authored order, including any options added in this request.
    #[cfg_attr(test, ts(optional))]
    option_order: Option<Vec<String>>,
    /// Required when reordering to avoid overwriting another editor's changes.
    #[cfg_attr(test, ts(optional))]
    expected_revision: Option<String>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(optional_fields = nullable))]
pub(crate) struct RemovePropertyRequest {
    key: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(optional_fields = nullable))]
pub(crate) struct FacetRequest {
    /// The label's key.
    key: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(optional_fields = nullable))]
pub(crate) struct CreateTagRequest {
    name: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(optional_fields = nullable))]
pub(crate) struct RenameTagRequest {
    id: String,
    name: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(optional_fields = nullable))]
pub(crate) struct RemoveTagRequest {
    id: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(optional_fields = nullable))]
pub(crate) struct RelabelRequest {
    /// The label taken off every paragraph that carries it, and archived.
    from: String,
    /// The label those paragraphs get in its place; none removes it.
    into: Option<String>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct Removed {
    removed: bool,
}

impl Application {
    pub(crate) fn create_property(
        &self,
        request: CreatePropertyRequest,
    ) -> Result<catalogue::MetadataField> {
        let _operation = self.begin_operation()?;
        let item = create_property(
            self.database()?.as_ref(),
            &serde_json::to_value(request).map_err(internal_error)?,
        )?;
        Self::property_changed(&item)
    }

    pub(crate) fn update_property_options(
        &self,
        request: UpdatePropertyOptionsRequest,
    ) -> Result<catalogue::MetadataField> {
        let _operation = self.begin_operation()?;
        let item = update_property_options(
            self.database()?.as_ref(),
            &request.key,
            request.value_type.as_str(),
            &serde_json::to_value(request.options.unwrap_or_default()).map_err(internal_error)?,
            request.option_appearance,
            request.option_order,
            request.expected_revision.as_deref(),
        )?;
        Self::property_changed(&item)
    }
    /// Describes the declaration this request wrote, at the revision it wrote.
    fn property_changed(item: &Value) -> Result<catalogue::MetadataField> {
        let mut field = catalogue::metadata_field(&item["content"])?;
        field.revision = item["revision"].as_str().map(str::to_owned);
        Ok(field)
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "The service consumes its decoded request or owned work at the application boundary."
    )]
    pub(crate) fn remove_property(&self, request: RemovePropertyRequest) -> Result<Removed> {
        let _operation = self.begin_operation()?;
        crate::store::commands::archive_named(self.database()?.as_ref(), "property", &request.key)?;
        Ok(Removed { removed: true })
    }

    pub(crate) fn create_facet(&self, request: FacetRequest) -> Result<catalogue::FacetEntry> {
        let _operation = self.begin_operation()?;
        create_label(self.database()?.as_ref(), &request.key)?;
        Ok(catalogue::FacetEntry {
            key: request.key,
            usage_count: 0,
            inferred: false,
        })
    }
    #[expect(
        clippy::needless_pass_by_value,
        reason = "The service consumes its decoded request or owned work at the application boundary."
    )]
    pub(crate) fn relabel_paragraphs(
        &self,
        request: RelabelRequest,
    ) -> Result<crate::store::labels::Relabelled> {
        let _operation = self.begin_operation()?;
        crate::store::labels::relabel(
            self.database()?.as_ref(),
            &request.from,
            request.into.as_deref(),
        )
        .map_err(Into::into)
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "The service consumes its decoded request or owned work at the application boundary."
    )]
    pub(crate) fn create_tag(&self, request: CreateTagRequest) -> Result<catalogue::Tag> {
        let _operation = self.begin_operation()?;
        create_tag(self.database()?.as_ref(), &request.name)
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "The service consumes its decoded request or owned work at the application boundary."
    )]
    pub(crate) fn rename_tag(&self, request: RenameTagRequest) -> Result<catalogue::Tag> {
        let _operation = self.begin_operation()?;
        rename_tag(self.database()?.as_ref(), &request.id, &request.name)
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "The service consumes its decoded request or owned work at the application boundary."
    )]
    pub(crate) fn remove_tag(&self, request: RemoveTagRequest) -> Result<Removed> {
        let _operation = self.begin_operation()?;
        remove_tag(self.database()?.as_ref(), &request.id)?;
        Ok(Removed { removed: true })
    }
}
