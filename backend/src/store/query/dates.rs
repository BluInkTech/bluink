// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::{Compiler, compile::comparison};
use crate::domain::project::query::Comparison;
use crate::domain::project::types::MetadataFieldValueType as Type;
use crate::store::{Error, Result, fields};
use jiff::{Timestamp, ToSpan, civil::Date, tz::TimeZone};
use rusqlite::types::Value;

impl Compiler {
    pub(super) fn date(
        &mut self,
        column: &str,
        kind: Type,
        operator: Comparison,
        input: &str,
    ) -> Result<String> {
        if input.contains('T') {
            let value = self.bind(fields::time_value(kind, input)?);
            return Ok(format!("{column}{}{value}", comparison(operator)));
        }
        let (start, end, day_precision) = self.civil_bounds(input)?;
        let number = |date: Date| -> Result<i64> {
            if kind == Type::Date {
                return Ok(crate::time::epoch_days(date));
            }
            day_start(&self.timezone, date)
        };
        Ok(self.date_range(
            column,
            operator,
            number(start)?,
            number(end)?,
            kind == Type::Date && day_precision,
        ))
    }

    pub(super) fn completion_day(&mut self, operator: Comparison, input: &str) -> Result<String> {
        let (start, end, day_precision) = self.civil_bounds(input)?;
        Ok(self.date_range(
            "activity.day",
            operator,
            start.to_string(),
            end.to_string(),
            day_precision,
        ))
    }

    fn civil_bounds(&self, input: &str) -> Result<(Date, Date, bool)> {
        let today = Timestamp::now()
            .to_zoned_datetime(self.timezone.clone())
            .date();
        // A relative date is a run of whole days; it compares like a single
        // day, by its first day, except that a match covers all of them.
        if let Some((start, end)) = crate::structured_query::relative_date_range(input, today) {
            return Ok((start, end, true));
        }
        let start = match input.len() {
            4 => format!("{input}-01-01"),
            7 => format!("{input}-01"),
            10 => input.to_owned(),
            _ => return Err(Error::Invalid("Enter a valid date.".into())),
        };
        let start = Date::strptime("%Y-%m-%d", &start)
            .map_err(|error| Error::Invalid(error.to_string()))?;
        let end = match input.len() {
            4 => Date::new(start.year() + 1, 1, 1),
            7 => start.checked_add(1.months()),
            _ => start.tomorrow(),
        }
        .map_err(|_| Error::Invalid("Date range is out of bounds.".into()))?;
        Ok((start, end, input.len() == 10))
    }

    fn date_range(
        &mut self,
        column: &str,
        operator: Comparison,
        lower: impl Into<Value>,
        upper: impl Into<Value>,
        exact_day: bool,
    ) -> String {
        let lower = self.bind(lower);
        if operator == Comparison::Match {
            let upper = self.bind(upper);
            format!("({column}>={lower} AND {column}<{upper})")
        } else {
            // Values on a shorter calendar prefix's boundary sort after the prefix.
            let operator = if exact_day {
                operator
            } else {
                match operator {
                    Comparison::Gt => Comparison::Gte,
                    Comparison::Lte => Comparison::Lt,
                    other => other,
                }
            };
            format!("{column}{}{lower}", comparison(operator))
        }
    }
}

/// Use the earlier instant when midnight repeats, and the offset before the
/// transition when midnight falls in a gap.
pub(crate) fn day_start(timezone: &TimeZone, date: Date) -> Result<i64> {
    timezone
        .to_ambiguous_timestamp(date.at(0, 0, 0, 0))
        .compatible()
        .map(crate::time::epoch_millis)
        .map_err(|error| Error::Invalid(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_whose_midnight_is_skipped_starts_when_the_clock_jumps() {
        let day = |text: &str| text.parse::<Date>().unwrap();
        // Beirut skips 00:00–01:00 on 29 March 2026; 01:00 +03:00 is 22:00Z.
        assert_eq!(
            day_start(
                &crate::time::project_timezone("Asia/Beirut").unwrap(),
                day("2026-03-29")
            )
            .unwrap(),
            1_774_735_200_000
        );
        assert_eq!(
            day_start(&TimeZone::UTC, day("2026-10-31")).unwrap(),
            1_793_404_800_000
        );
    }

    #[test]
    fn repeated_midnight_uses_its_first_instant() {
        let havana = crate::time::project_timezone("America/Havana").unwrap();
        let midnight = day_start(&havana, jiff::civil::date(2026, 11, 1)).unwrap();
        let first = crate::time::parse_instant_millis("2026-11-01T04:00:00Z").unwrap();
        assert_eq!(midnight, first);
    }
}
