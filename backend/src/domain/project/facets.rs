// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::properties::is_snake_case;
use serde_json::Value;

#[cfg(test)]
pub(crate) fn initialize(
    root: &std::path::Path,
) -> Result<(), crate::application::error::MutationError> {
    super::properties::initialize(root)
}

pub(crate) fn validate_content(content: &Value) -> Result<(), String> {
    let key = content["key"].as_str().ok_or("Label has no key")?;
    validate_label_key(key)
}

/// Labels are flat lowercase snake-case tokens, and their key is their identity.
pub(crate) fn validate_label_key(key: &str) -> Result<(), String> {
    if is_snake_case(key) {
        Ok(())
    } else {
        Err("Label keys must be lowercase snake-case tokens.".to_owned())
    }
}

/// Gives every paragraph under `node` that carries `from` the label `into` in
/// its place, or no label when `into` is absent, never twice. Returns whether
/// any paragraph changed.
pub(crate) fn relabel(node: &mut Value, from: &str, into: Option<&str>) -> bool {
    let mut changed = node["type"] == "paragraph"
        && node
            .get_mut("attrs")
            .and_then(|attrs| attrs.get_mut("labels"))
            .and_then(Value::as_array_mut)
            .is_some_and(|labels| replace_label(labels, from, into));
    if let Some(children) = node.get_mut("content").and_then(Value::as_array_mut) {
        for child in children {
            changed |= relabel(child, from, into);
        }
    }
    changed
}

/// One paragraph's labels with `from` replaced, or dropped; whether it had `from`.
fn replace_label(labels: &mut Vec<Value>, from: &str, into: Option<&str>) -> bool {
    if !labels.iter().any(|label| label == from) {
        return false;
    }
    let keeps_into = into.is_some_and(|into| labels.iter().any(|label| label == into));
    for label in std::mem::take(labels) {
        if label != from {
            labels.push(label);
        } else if let Some(into) = into
            && !keeps_into
        {
            labels.push(Value::from(into));
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{relabel, validate_label_key};
    use serde_json::json;

    #[test]
    fn relabelling_renames_merges_and_removes_in_place() {
        let mut document = json!({"type":"doc","content":[
            {"type":"paragraph","attrs":{"labels":["quote","claim"]}},
            {"type":"table","content":[{"type":"table_row","content":[{"type":"table_cell","content":[
                {"type":"paragraph","attrs":{"labels":["quote","evidence"]}}]}]}]},
            {"type":"paragraph","attrs":{"labels":["claim"]}}
        ]});
        assert!(relabel(&mut document, "quote", Some("evidence")));
        assert_eq!(
            document["content"][0]["attrs"]["labels"],
            json!(["evidence", "claim"])
        );
        assert_eq!(
            document["content"][1]["content"][0]["content"][0]["content"][0]["attrs"]["labels"],
            json!(["evidence"])
        );
        assert!(relabel(&mut document, "claim", None));
        assert_eq!(document["content"][2]["attrs"]["labels"], json!([]));
        assert!(!relabel(&mut document, "claim", None));
    }

    #[test]
    fn label_keys_are_flat_tokens() {
        for (key, valid) in [
            ("births/1900", false),
            ("needs_review", true),
            ("1900_births", false),
            ("Needs review", false),
        ] {
            assert_eq!(validate_label_key(key).is_ok(), valid, "{key}");
        }
    }
}
