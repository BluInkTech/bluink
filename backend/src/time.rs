// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Time conversions at Bluink's portable JSON and SQLite boundaries.

use jiff::{
    Timestamp,
    civil::{self, Date, DateTime},
    tz::{TimeZone, TimeZoneDatabase},
};
use std::sync::LazyLock;

static PROJECT_ZONES: LazyLock<TimeZoneDatabase> = LazyLock::new(TimeZoneDatabase::bundled);

pub(crate) fn project_timezone(name: &str) -> Result<TimeZone, String> {
    let zone = PROJECT_ZONES.get(name).map_err(|error| error.to_string())?;
    if zone.iana_name() != Some(name) {
        return Err("Choose a valid project timezone.".to_owned());
    }
    Ok(zone)
}

pub(crate) fn system_timezone_name() -> String {
    TimeZone::try_system()
        .ok()
        .and_then(|zone| zone.iana_name().map(str::to_owned))
        .filter(|name| project_timezone(name).is_ok())
        .unwrap_or_else(|| "UTC".to_owned())
}

pub(crate) fn utc_date(timestamp: Timestamp) -> Date {
    timestamp.to_zoned_datetime(TimeZone::UTC).date()
}

pub(crate) fn format_millis(timestamp: Timestamp) -> String {
    format!("{timestamp:.3}")
}

pub(crate) fn format_seconds(timestamp: Timestamp) -> String {
    format!("{timestamp:.0}")
}

pub(crate) fn epoch_millis(timestamp: Timestamp) -> i64 {
    let millis = timestamp.as_millisecond();
    // SQLite's existing signed epoch values floor sub-millisecond instants.
    millis - i64::from(timestamp.subsec_nanosecond() % 1_000_000 < 0)
}

pub(crate) fn epoch_days(date: Date) -> i64 {
    date.duration_since(civil::date(1970, 1, 1)).as_secs() / 86_400
}

/// Project RFC 3339 text to the existing signed SQLite epoch representation.
pub(crate) fn parse_instant_millis(value: &str) -> Result<i64, String> {
    let invalid = || "Enter a valid RFC 3339 timestamp.".to_owned();
    let body = value.as_bytes().get(..19).ok_or_else(invalid)?;
    // Jiff also accepts shorter times and basic date and offset forms.
    if !body.iter().enumerate().all(|(index, byte)| match index {
        4 | 7 => *byte == b'-',
        10 => matches!(byte, b'T' | b't' | b' '),
        13 | 16 => *byte == b':',
        _ => byte.is_ascii_digit(),
    }) {
        return Err(invalid());
    }
    let tail = &value[19..];
    let (end, offset) = match tail.strip_prefix('.') {
        Some(fraction) => {
            let offset = fraction.trim_start_matches(|c: char| c.is_ascii_digit());
            let digits = fraction.len() - offset.len();
            if digits == 0 {
                return Err(invalid());
            }
            (20 + digits.min(3), offset)
        }
        None => (19, tail),
    };
    let offset_ms = match offset.as_bytes() {
        [b'Z' | b'z'] => 0,
        [sign @ (b'+' | b'-'), h1, h2, b':', m1, m2]
            if [h1, h2, m1, m2].iter().all(|byte| byte.is_ascii_digit())
                && (*h1, *h2) <= (b'2', b'3')
                && *m1 <= b'5' =>
        {
            let decimal = |tens, units| i64::from(tens - b'0') * 10 + i64::from(units - b'0');
            let minutes = decimal(*h1, *h2) * 60 + decimal(*m1, *m2);
            if *sign == b'+' {
                minutes * 60_000
            } else {
                -minutes * 60_000
            }
        }
        _ => return Err(invalid()),
    };
    // Civil arithmetic covers all four-digit years. Keep only the fractional
    // digits SQLite stores, even for instants before the Unix epoch.
    let local = value[..end]
        .parse::<DateTime>()
        .map_err(|error| error.to_string())?;
    let elapsed = local.duration_since(civil::date(1970, 1, 1).at(0, 0, 0, 0));
    let local_ms = i64::try_from(elapsed.as_millis()).map_err(|_| invalid())?;
    // Jiff clamps a leap second to :59. The SQLite projection has always
    // assigned that leap second the epoch value of the following second.
    let leap_ms = i64::from(&value[17..19] == "60") * 1000;
    Ok(local_ms - offset_ms + leap_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_formats_and_epoch_projections_match_existing_values() {
        let instant: Timestamp = "2026-11-09T23:30:00+00:00".parse().unwrap();
        assert_eq!(format_millis(instant), "2026-11-09T23:30:00.000Z");
        assert_eq!(format_seconds(instant), "2026-11-09T23:30:00Z");
        let before_epoch: Timestamp = "1969-12-31T23:59:59.999999999Z".parse().unwrap();
        assert_eq!(epoch_millis(before_epoch), -1);
        assert_eq!(format_millis(before_epoch), "1969-12-31T23:59:59.999Z");
        assert_eq!(
            parse_instant_millis("1970-01-01t05:29:59.999999999123+05:30"),
            Ok(-1)
        );
        assert_eq!(
            parse_instant_millis("2016-12-31T23:59:60.123Z"),
            Ok(1_483_228_800_123)
        );
        assert_eq!(
            parse_instant_millis("9999-12-31T23:59:59.999Z"),
            Ok(253_402_300_799_999)
        );
        assert_eq!(epoch_days(civil::date(1969, 12, 31)), -1);
        assert!(parse_instant_millis("2026-11-09T23:30:00+0000").is_err());
        assert!(parse_instant_millis("2026-11-09T23:30:00Z[UTC]").is_err());
    }

    #[test]
    fn bundled_zones_require_iana_names_with_their_published_spelling() {
        assert!(project_timezone("US/Eastern").is_ok());
        assert!(project_timezone("UTC").is_ok());
        assert!(project_timezone("europe/london").is_err());
        assert!(project_timezone("Etc/Unknown").is_err());
    }
}
