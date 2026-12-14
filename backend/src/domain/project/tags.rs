// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Tags are ordinary items with a stable identity and a display name. Notes
//! refer to them by ID, so renaming a tag writes only its own record.
use serde_json::Value;

/// The longest tag name, in Unicode scalar values.
pub(crate) const MAX_NAME_LENGTH: usize = 80;

/// A name is trimmed, 1–80 characters, without control characters or `"`,
/// and does not start with `#`, which typing a tag uses.
pub(crate) fn validate_name(name: &str) -> Result<(), String> {
    if name.trim() != name {
        return Err("A tag name cannot start or end with spaces.".to_owned());
    }
    let length = name.chars().count();
    if length == 0 {
        return Err("Enter a tag name.".to_owned());
    }
    if length > MAX_NAME_LENGTH {
        return Err(format!(
            "A tag name can have at most {MAX_NAME_LENGTH} characters."
        ));
    }
    if name.chars().any(char::is_control) {
        return Err("A tag name cannot contain control characters.".to_owned());
    }
    if name.contains('"') {
        return Err("A tag name cannot contain quotation marks.".to_owned());
    }
    if name.starts_with('#') {
        return Err("A tag name cannot start with #.".to_owned());
    }
    Ok(())
}

/// Names are unique among active tags regardless of case.
pub(crate) fn name_key(name: &str) -> String {
    name.to_lowercase()
}

/// A tag record names itself in `content.name`; its title is the same name.
pub(crate) fn validate_record(item: &Value, id: &str) -> Result<(), String> {
    let name = item["content"]["name"]
        .as_str()
        .ok_or_else(|| format!("Tag {id} has no name."))?;
    validate_name(name).map_err(|error| format!("Tag {id}: {error}"))?;
    if item["meta"]["title"].as_str() != Some(name) {
        return Err(format!("Tag {id} must use its name as its title."));
    }
    Ok(())
}

/// The address part a published tag archive uses: lowercase ASCII letters and
/// digits, with every other run of characters as one `-`.
pub(crate) fn slug(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    for character in name.chars().flat_map(char::to_lowercase) {
        if character.is_ascii_alphanumeric() {
            slug.push(character);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_allow_spaces_and_capitals_within_their_rules() {
        for name in ["Weekly review", "births 1900", "Café", "C++", "a"] {
            assert_eq!(validate_name(name), Ok(()), "{name}");
        }
        let long = "x".repeat(MAX_NAME_LENGTH);
        assert_eq!(validate_name(&long), Ok(()));
        for name in [
            "",
            " padded",
            "padded ",
            "#hash",
            "say \"hi\"",
            "line\nbreak",
            &format!("{long}x"),
        ] {
            assert!(validate_name(name).is_err(), "{name:?}");
        }
        // Length counts characters, not bytes.
        assert_eq!(validate_name(&"é".repeat(MAX_NAME_LENGTH)), Ok(()));
    }

    #[test]
    fn records_carry_their_name_as_title() {
        let id = "01a0e2a0-0000-7000-8000-000000000001";
        let mut tag = json!({"meta":{"type":"tag","title":"Weekly review"},"content":{"name":"Weekly review"}});
        assert_eq!(validate_record(&tag, id), Ok(()));
        tag["meta"]["title"] = json!("Other");
        assert!(validate_record(&tag, id).unwrap_err().contains("title"));
        tag["content"] = json!({"key":"weekly_review"});
        assert!(validate_record(&tag, id).unwrap_err().contains("name"));
    }

    #[test]
    fn names_compare_without_case_and_slug_to_ascii() {
        assert_eq!(name_key("Weekly Review"), name_key("weekly review"));
        assert_eq!(name_key("ÉTÉ"), "été");
        assert_eq!(slug("Weekly review"), "weekly-review");
        assert_eq!(slug("  C++ & Rust!  "), "c-rust");
        assert_eq!(slug("births 1900"), "births-1900");
        assert_eq!(slug("Café"), "caf");
        assert_eq!(slug("日本"), "");
    }
}
