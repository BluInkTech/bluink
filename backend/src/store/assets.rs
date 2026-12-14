// SPDX-License-Identifier: MPL-2.0
//! Portable attachment names map to immutable binary objects. Install the bytes
//! before publishing their mapping, then recheck the owner in the writer.
use super::{Error, Result, Store, git};
use crate::{
    domain::project::{asset::valid_filename, identity::ItemId},
    versioning::checkpoints,
};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    io::Write,
    path::{Path, PathBuf},
};

pub(crate) struct Object {
    pub(crate) oid: String,
    pub(crate) size: u64,
}
impl Object {
    /// Read the captured identity once, bounded by its declared size and the caller's limit.
    pub(crate) fn read_verified(&self, root: &Path, limit: u64) -> Result<Vec<u8>> {
        use sha2::{Digest, Sha256};
        use std::io::Read;
        if self.size > limit {
            return Err(Error::Invalid(
                "Attachment exceeds the permitted size.".into(),
            ));
        }
        let mut bytes = Vec::new();
        std::fs::File::open(self.available(root)?)?
            .take(self.size.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if u64::try_from(bytes.len()).ok() != Some(self.size)
            || checkpoints::digest_hex(&Sha256::digest(&bytes)) != self.oid
        {
            return Err(Error::corrupt(
                "Attachment content does not match its captured identity.",
            ));
        }
        Ok(bytes)
    }

    /// Stream the captured identity into `output`, verifying its size and digest.
    /// The caller discards `output` on failure.
    pub(crate) fn copy_verified(&self, root: &Path, output: &mut impl Write) -> Result<()> {
        use sha2::{Digest, Sha256};
        use std::io::Read;
        let mut input =
            std::fs::File::open(self.available(root)?)?.take(self.size.saturating_add(1));
        let mut digest = Sha256::new();
        let mut buffer = vec![0; 64 * 1024];
        let mut size = 0_u64;
        loop {
            let length = input.read(&mut buffer)?;
            if length == 0 {
                break;
            }
            digest.update(&buffer[..length]);
            output.write_all(&buffer[..length])?;
            size += length as u64;
        }
        if size != self.size || checkpoints::digest_hex(&digest.finalize()) != self.oid {
            return Err(Error::corrupt(
                "Attachment content does not match its captured identity.",
            ));
        }
        Ok(())
    }

    pub(crate) fn available(&self, root: &Path) -> Result<PathBuf> {
        checkpoints::available_asset_path(root, &self.oid, self.size)
            .map_err(|error| Error::Internal(error.into()))
    }
}

pub(crate) fn owner_path(id: &str, name: &str) -> Result<String> {
    if !valid_filename(name) {
        return Err(Error::Invalid(
            "Asset filename must not contain a path or reserved character.".into(),
        ));
    }
    Ok(owner_directory(id)?
        .join(name)
        .to_string_lossy()
        .replace('\\', "/"))
}

fn owner_directory(id: &str) -> Result<PathBuf> {
    Ok(ItemId::try_from(id)
        .map_err(Error::Invalid)?
        .asset_directory(Path::new("")))
}

pub(crate) fn mapping(tx: &Transaction<'_>, path: &str) -> Result<Option<Object>> {
    lookup(
        tx,
        path,
        "SELECT a.oid,a.size FROM asset_path p JOIN asset a ON a.oid=p.oid WHERE p.path=?1",
    )
}

/// Live HTTP previews can see staged images as soon as they are ready.
pub(crate) fn preview(tx: &Transaction<'_>, path: &str) -> Result<Option<Object>> {
    lookup(tx, path, "SELECT oid,size FROM asset WHERE oid=COALESCE(
         (SELECT oid FROM asset_path WHERE path=?1),
         (SELECT object_id FROM object_pin WHERE owner_kind='staged-image' AND owner_id=?1 AND object_kind='asset'))")
}

fn lookup(tx: &Transaction<'_>, path: &str, source: &str) -> Result<Option<Object>> {
    let row = tx
        .prepare_cached(source)?
        .query_row([path], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .optional()?;
    row.map(|(oid, size)| {
        Ok(Object {
            oid,
            size: u64::try_from(size).map_err(|error| Error::Internal(error.into()))?,
        })
    })
    .transpose()
}

pub(crate) fn install_bytes(root: &Path, bytes: &[u8]) -> Result<checkpoints::VerifiedAsset> {
    checkpoints::install_asset_bytes(root, bytes).map_err(|error| Error::Internal(error.into()))
}

/// Stage the verified master without changing the live item or its dirty paths.
pub(crate) fn stage_image(root: &Path, id: &str, extension: &str, bytes: &[u8]) -> Result<String> {
    ItemId::try_from(id).map_err(Error::Invalid)?;
    let store = Store::shared(root)?;
    store.read(|tx| owner(tx, id))?;
    let asset = install_bytes(root, bytes)?;
    let filename = format!("{}.{extension}", asset.oid());
    let path = owner_path(id, &filename)?;
    let id = id.to_owned();
    store.write(move |tx| {
        owner(tx, &id)?;
        if let Some(existing) = mapping(tx, &path)? {
            if existing.oid == asset.oid() {
                return Ok(());
            }
            return Err(Error::Invalid(
                "An attachment already uses that name.".into(),
            ));
        }
        git::record_asset(tx, &asset)?;
        tx.execute(
            "INSERT INTO object_pin(owner_kind,owner_id,object_kind,object_id)
             VALUES ('staged-image',?1,'asset',?2) ON CONFLICT DO NOTHING",
            rusqlite::params![path, asset.oid()],
        )?;
        Ok(())
    })?;
    Ok(filename)
}

pub(super) fn authored_paths(
    id: &str,
    value: &Value,
    image_sources: &[String],
) -> BTreeSet<String> {
    fn decision_values(fragment: &Value, add: &mut impl FnMut(&str)) {
        match fragment {
            Value::String(text) => add(text),
            Value::Object(fields) => fields
                .values()
                .for_each(|value| decision_values(value, add)),
            Value::Array(entries) => entries.iter().for_each(|value| decision_values(value, add)),
            _ => {}
        }
    }
    let decision =
        (value["meta"]["type"] == "conflict").then(|| &value["content"]["proposal"]["decision"]);
    let id = decision
        .and_then(|decision| decision["target"].as_str())
        .unwrap_or(id);
    let mut paths = BTreeSet::new();
    let mut add = |src: &str| {
        if let Some((owner, filename)) =
            src.strip_prefix("/assets/").and_then(|s| s.split_once('/'))
            && owner == id
            && let Ok(path) = owner_path(id, filename)
        {
            paths.insert(path);
        }
    };
    if let Some(decision) = decision {
        // A stale editor save may preserve an image only in a Decision alternative.
        decision_values(decision, &mut add);
    } else {
        let meta = &value["meta"];
        for src in meta
            .as_object()
            .into_iter()
            .flat_map(|fields| fields.values().filter_map(Value::as_str))
            .chain(
                ["icon", "cover"]
                    .into_iter()
                    .filter_map(|key| meta[key]["url"].as_str()),
            )
            .chain(image_sources.iter().map(String::as_str))
        {
            add(src);
        }
    }
    paths
}

/// Advance exactly the staged mappings the saved revision uses. A rollback
/// leaves the staging rows and the existing item intact.
pub(super) fn attach(
    tx: &Transaction<'_>,
    paths: &BTreeSet<String>,
    generation: i64,
) -> Result<()> {
    for path in paths {
        let Some(oid) = tx.prepare_cached(
            "DELETE FROM object_pin WHERE owner_kind='staged-image' AND owner_id=?1 AND object_kind='asset' RETURNING object_id",
        )?.query_row([path], |row| row.get::<_, String>(0))
            .optional()?
        else {
            continue;
        };
        if let Some(existing) = mapping(tx, path)? {
            if existing.oid != oid {
                return Err(Error::Invalid(
                    "An attachment already uses that name.".into(),
                ));
            }
            continue;
        }
        let id = path
            .split('/')
            .nth(2)
            .ok_or_else(|| Error::corrupt("A staged attachment has no owner."))?;
        tx.execute(
            "INSERT INTO asset_path(path,owner_id,oid,generation) VALUES (?1,?2,?3,?4)",
            rusqlite::params![path, owner(tx, id)?, oid, generation],
        )?;
        git::mark_mapping(tx, path, "asset", generation)?;
    }
    Ok(())
}

pub(super) fn discard_for_owner(tx: &Transaction<'_>, id: &str) -> Result<()> {
    let directory = owner_directory(id)?.to_string_lossy().replace('\\', "/");
    let pattern = format!("{directory}/*");
    tx.execute(
        "DELETE FROM object_pin WHERE owner_kind='staged-image' AND owner_id GLOB ?1 AND object_kind='asset'",
        [pattern],
    )?;
    Ok(())
}

pub(crate) fn upload(root: &Path, id: &str, name: &str, bytes: &[u8]) -> Result<String> {
    let path = owner_path(id, name)?;
    let store = Store::shared(root)?;
    store.read(|tx| owner(tx, id))?;
    let asset = install_bytes(root, bytes)?;
    let owner_uuid = id.to_owned();
    store.write(move |tx| {
        let owner = owner(tx, &owner_uuid)?;
        if mapping(tx, &path)?.is_some_and(|existing| existing.oid == asset.oid()) {
            return Ok(());
        }
        let generation = super::changes::publish(
            tx,
            &BTreeSet::from([
                super::changes::ChangeDomain::Items,
                super::changes::ChangeDomain::History,
            ]),
            &[],
        )?;
        git::put_asset(tx, &path, Some(owner), &asset, generation)
    })?;
    Ok(format!("/assets/{id}/{name}"))
}

fn owner(tx: &Transaction<'_>, uuid: &str) -> Result<i64> {
    tx.query_row("SELECT id FROM item WHERE uuid=?1", [uuid], |row| {
        row.get(0)
    })
    .optional()?
    .ok_or(Error::NotFound)
}
