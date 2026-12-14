// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Membership edge files, one per kind and source bucket.
//!
//! An edge file is `relations/<kind>/<bucket>.tsv`, where the bucket is the
//! source item's bucket, as for `items/<bucket>/`. Each line is
//! `source-uuid<TAB>target-uuid` in lowercase, sorted and LF-terminated, with
//! no header. A bucket without edges has no file.
use std::collections::BTreeSet;

use crate::identity::{ItemId, is_item_id};

/// Tags on notes, the only membership kind so far.
pub const TAG: &str = "tag";

/// The membership kinds that have edge files.
pub const KINDS: &[&str] = &[TAG];

/// One edge: the source item ID and the target item ID.
pub type Edge = (String, String);

#[must_use]
pub fn path(kind: &str, bucket: &str) -> String {
    format!("relations/{kind}/{bucket}.tsv")
}

/// The edge file holding `source`'s edges of `kind`.
#[must_use]
pub fn path_for(kind: &str, source: &ItemId) -> String {
    path(kind, &source.bucket())
}

/// The kind and bucket of an edge file path, if `value` is one.
#[must_use]
pub fn parse_path(value: &str) -> Option<(&'static str, String)> {
    let rest = value.strip_prefix("relations/")?;
    let (kind, file) = rest.split_once('/')?;
    let kind = KINDS.iter().find(|known| **known == kind)?;
    let bucket = file.strip_suffix(".tsv")?;
    (bucket.len() == 2
        && bucket
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)))
    .then(|| (*kind, bucket.to_owned()))
}

/// The canonical bytes of one bucket's edges: sorted, one per line.
#[must_use]
pub fn encode(edges: &BTreeSet<Edge>) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(edges.len() * 74);
    for (source, target) in edges {
        bytes.extend_from_slice(source.as_bytes());
        bytes.push(b'\t');
        bytes.extend_from_slice(target.as_bytes());
        bytes.push(b'\n');
    }
    bytes
}

fn endpoint(value: &str, line: usize) -> Result<&str, String> {
    if is_item_id(value) && !value.bytes().any(|byte| byte.is_ascii_uppercase()) {
        Ok(value)
    } else {
        Err(format!(
            "Line {line} of an edge file needs two lowercase item IDs."
        ))
    }
}

/// Read an edge file of bucket `bucket`.
///
/// Rejects anything this module would not write: a header, blank or
/// unterminated lines, uppercase or malformed IDs, an edge from another bucket,
/// and unsorted or repeated lines.
pub fn decode(bytes: &[u8], bucket: &str) -> Result<BTreeSet<Edge>, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "An edge file must be UTF-8.".to_owned())?;
    if text.is_empty() {
        return Err("An edge file without edges must be removed instead.".to_owned());
    }
    let body = text
        .strip_suffix('\n')
        .ok_or("An edge file must end with a line feed.")?;
    let mut edges = BTreeSet::new();
    let mut previous: Option<(&str, &str)> = None;
    for (index, line) in body.split('\n').enumerate() {
        let number = index + 1;
        let (source, target) = line
            .split_once('\t')
            .ok_or_else(|| format!("Line {number} of an edge file needs two item IDs."))?;
        let source = endpoint(source, number)?;
        let target = endpoint(target, number)?;
        if ItemId::try_from(source)?.bucket() != bucket {
            return Err(format!(
                "Line {number} of an edge file belongs to another bucket."
            ));
        }
        if previous.is_some_and(|previous| previous >= (source, target)) {
            return Err(format!(
                "Line {number} of an edge file is out of order or repeated."
            ));
        }
        previous = Some((source, target));
        edges.insert((source.to_owned(), target.to_owned()));
    }
    Ok(edges)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "01a0e2a0-0000-7000-8000-000000000001";
    const TARGET: &str = "01a0e2a0-0000-7000-8000-000000000002";
    const OTHER: &str = "01a0e2a0-0000-7000-8000-000000000003";

    fn bucket() -> String {
        ItemId::try_from(SOURCE).unwrap().bucket()
    }

    #[test]
    fn encodes_sorted_lines_and_reads_them_back() {
        let edges = BTreeSet::from([
            (SOURCE.to_owned(), OTHER.to_owned()),
            (SOURCE.to_owned(), TARGET.to_owned()),
        ]);
        let bytes = encode(&edges);
        assert_eq!(
            String::from_utf8(bytes.clone()).unwrap(),
            format!("{SOURCE}\t{TARGET}\n{SOURCE}\t{OTHER}\n")
        );
        assert_eq!(decode(&bytes, &bucket()).unwrap(), edges);
        assert_eq!(
            path_for(TAG, &ItemId::try_from(SOURCE).unwrap()),
            format!("relations/tag/{}.tsv", bucket())
        );
        assert_eq!(parse_path(&path(TAG, &bucket())), Some((TAG, bucket())));
        for invalid in [
            "relations/tag/AB.tsv",
            "relations/tag/abc.tsv",
            "relations/link/ab.tsv",
            "relations/tag/ab.json",
        ] {
            assert_eq!(parse_path(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn rejects_files_it_would_not_write() {
        let other_bucket = (0..4096)
            .map(|number| format!("01a0e2a0-0000-7000-8000-{number:012x}"))
            .find(|id| ItemId::try_from(id.as_str()).unwrap().bucket() != bucket())
            .unwrap();
        for invalid in [
            String::new(),
            format!("{SOURCE}\t{TARGET}"),
            format!("{SOURCE} {TARGET}\n"),
            format!("{SOURCE}\t{TARGET}\textra\n"),
            format!("{}\t{TARGET}\n", SOURCE.to_uppercase()),
            format!("{SOURCE}\tnot-an-id\n"),
            format!("{SOURCE}\t{TARGET}\n\n"),
            format!("{SOURCE}\t{TARGET}\n{SOURCE}\t{TARGET}\n"),
            format!("{SOURCE}\t{TARGET}\n{SOURCE}\t{SOURCE}\n"),
            format!("{other_bucket}\t{TARGET}\n"),
            format!("{SOURCE}\t{TARGET}\r\n"),
        ] {
            assert!(
                decode(invalid.as_bytes(), &bucket()).is_err(),
                "{invalid:?}"
            );
        }
    }
}
