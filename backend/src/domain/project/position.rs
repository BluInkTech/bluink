// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Fractional order keys: a record's place among its siblings, as a string
//! of base-36 digits (`0`–`9`, `a`–`z`) compared as plain strings. A key never
//! ends in `0`, so there is always room for another key between two keys,
//! and moving one record rewrites only that record.

const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
/// The longest key stored. Repeatedly inserting at one place grows keys by
/// about one digit per five insertions.
pub(crate) const MAX_LENGTH: usize = 256;

pub(crate) fn is_valid(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_LENGTH
        && key.bytes().all(|byte| DIGITS.contains(&byte))
        && !key.ends_with('0')
}

/// A key after `before` and before `after`; `None` is the open end.
pub(crate) fn between(before: Option<&str>, after: Option<&str>) -> Result<String, String> {
    for key in before.into_iter().chain(after) {
        if !is_valid(key) {
            return Err(format!("Invalid order key {key}."));
        }
    }
    if let (Some(before), Some(after)) = (before, after)
        && before >= after
    {
        return Err("Order keys must be given in order.".to_owned());
    }
    let key = midpoint(before.unwrap_or(""), after);
    if key.len() > MAX_LENGTH {
        return Err("There is no more room at this place; move another item first.".to_owned());
    }
    Ok(key)
}

fn value(digit: u8) -> usize {
    DIGITS
        .iter()
        .position(|candidate| *candidate == digit)
        .unwrap_or(0)
}

/// `a` is empty or a valid key below `b`; `b` is a valid key or the end.
fn midpoint(a: &str, b: Option<&str>) -> String {
    if let Some(b) = b {
        let (left, right) = (a.as_bytes(), b.as_bytes());
        let mut shared = 0;
        while shared < right.len() && left.get(shared).copied().unwrap_or(b'0') == right[shared] {
            shared += 1;
        }
        if shared > 0 {
            return format!(
                "{}{}",
                &b[..shared],
                midpoint(a.get(shared..).unwrap_or(""), Some(&b[shared..]))
            );
        }
    }
    let low = a.bytes().next().map_or(0, value);
    let high = b.and_then(|b| b.bytes().next()).map_or(DIGITS.len(), value);
    if high - low > 1 {
        return char::from(DIGITS[(low + high).div_ceil(2)]).to_string();
    }
    match b {
        Some(b) if b.len() > 1 => b[..1].to_owned(),
        _ => format!(
            "{}{}",
            char::from(DIGITS[low]),
            midpoint(a.get(1..).unwrap_or(""), None)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_sort_between_their_neighbours() {
        assert_eq!(between(None, None).unwrap(), "i");
        assert_eq!(between(Some("i"), None).unwrap(), "r");
        assert_eq!(between(None, Some("i")).unwrap(), "9");
        assert_eq!(between(Some("a"), Some("b")).unwrap(), "ai");
        assert_eq!(between(Some("az"), Some("b")).unwrap(), "azi");
        assert_eq!(between(Some("a1"), Some("a2")).unwrap(), "a1i");
        assert_eq!(between(None, Some("01")).unwrap(), "00i");
        for (before, after) in [("i", "r"), ("1", "2"), ("0001", "0002"), ("y", "z")] {
            let key = between(Some(before), Some(after)).unwrap();
            assert!(
                before < key.as_str() && key.as_str() < after,
                "{before} {key} {after}"
            );
            assert!(is_valid(&key));
        }
    }

    #[test]
    fn repeated_insertions_keep_order_at_either_end_and_in_the_middle() {
        let mut keys = vec![between(None, None).unwrap()];
        for round in 0..200 {
            let key = match round % 3 {
                0 => between(None, Some(&keys[0])).unwrap(),
                1 => between(Some(keys.last().unwrap()), None).unwrap(),
                _ => {
                    let middle = keys.len() / 2;
                    between(Some(&keys[middle - 1]), Some(&keys[middle])).unwrap()
                }
            };
            assert!(is_valid(&key), "{key}");
            keys.push(key);
            keys.sort();
            keys.windows(2).for_each(|pair| assert!(pair[0] < pair[1]));
        }
        assert!(keys.iter().all(|key| key.len() < 40));
    }

    #[test]
    fn rejects_invalid_or_misordered_keys() {
        for key in ["", "A", "a0", "a-b", &"z".repeat(MAX_LENGTH + 1)] {
            assert!(!is_valid(key), "{key}");
            assert!(between(Some(key), None).is_err());
        }
        assert!(between(Some("b"), Some("a")).is_err());
        assert!(between(Some("a"), Some("a")).is_err());
    }
}
