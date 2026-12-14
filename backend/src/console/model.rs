// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use jiff::{Timestamp, tz::TimeZone};
use serde_json::Value;

use crate::diagnostics::DiagnosticEvent;

const ENTRY_CHARACTERS: usize = 16_384;

/// Treat every external string as text, never as terminal instructions.
pub(super) fn text(value: &str) -> String {
    value
        .chars()
        .filter(|character| {
            !character.is_control()
                && !matches!(*character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(ENTRY_CHARACTERS)
        .collect()
}

/// The event's local time of day.
pub(super) fn clock(timestamp_ms: u128) -> String {
    i64::try_from(timestamp_ms)
        .ok()
        .and_then(|millis| Timestamp::from_millisecond(millis).ok())
        .map_or_else(
            || "--:--:--".to_owned(),
            |instant| {
                instant
                    .to_zoned_datetime(TimeZone::system())
                    .strftime("%H:%M:%S")
                    .to_string()
            },
        )
}

/// What happened, without time or level.
pub(super) fn description(event: &DiagnosticEvent) -> String {
    let operation = event
        .fields
        .get("operation")
        .and_then(Value::as_str)
        .or(event.name.as_deref())
        .unwrap_or("event");
    let message = event.message.as_deref().unwrap_or(operation);
    let suffix = if message == operation {
        String::new()
    } else {
        format!(" · {operation}")
    };
    let duration = event
        .duration_ms
        .map(|duration| format!(" ({duration:.1} ms)"))
        .unwrap_or_default();
    let detail = event
        .detail
        .as_ref()
        .map(|detail| format!(": {detail}"))
        .unwrap_or_default();
    text(&format!(
        "{message}{detail}{suffix}{duration}{}",
        request_timings(event)
    ))
}

pub(super) fn summary(event: &DiagnosticEvent) -> String {
    format!(
        "{}  {:5}  {}",
        clock(event.timestamp_ms),
        text(&event.level.to_uppercase()),
        description(event)
    )
}

fn request_timings(event: &DiagnosticEvent) -> String {
    if event.target != "bluink.http"
        || event.name.as_deref() != Some("request_complete")
        || !matches!(event.level.as_str(), "warn" | "error")
    {
        return String::new();
    }
    let timings = [
        ("body_read_ms", "body"),
        ("decode_ms", "decode"),
        ("worker_queue_ms", "queue"),
        ("admission_ms", "admission"),
        ("sqlite_queue_ms", "writer queue"),
        ("sqlite_reader_ms", "reader wait"),
        ("execute_ms", "execute"),
        // Lock acquisition and publication are included in execute, not added to it.
        ("storage_lock_ms", "locks"),
        ("sqlite_begin_ms", "database lock"),
        ("sqlite_write_ms", "write"),
        ("encode_ms", "encode"),
    ]
    .into_iter()
    .filter_map(|(field, label)| {
        let duration = event.fields.get(field)?.as_f64()?;
        (duration.is_finite() && duration >= 1.0).then(|| format!("{label} {duration:.1} ms"))
    })
    .collect::<Vec<_>>();
    if timings.is_empty() {
        String::new()
    } else {
        format!(" [{}]", timings.join(", "))
    }
}

/// Plain-language meaning of an event, for writers rather than developers.
/// Technical details stay available beneath it.
pub(super) fn explain(event: &DiagnosticEvent) -> &'static str {
    let name = event.name.as_deref().unwrap_or_default();
    let message = event.message.as_deref().unwrap_or_default();
    match (event.level.as_str(), name, message) {
        (_, "browser_open_failed", _) => {
            "Bluink couldn't open your browser. Copy the address shown below into your browser instead."
        }
        (_, _, "Export generation failed") => {
            "An export couldn't be created. Bluink shows the reason in its export panel."
        }
        ("error", "request_complete", _) => {
            "Something you did in the browser couldn't be completed. Try again; if it keeps happening, quit and restart Bluink."
        }
        ("warn", "request_complete", _) => {
            "Bluink took longer than usual to respond. Nothing needs doing; this note is for troubleshooting."
        }
        (_, "host_error", _) => {
            "Bluink hit a problem it couldn't recover from. Quitting and restarting Bluink usually helps."
        }
        ("error", _, _) => {
            "Something unexpected happened. Your saved writing is safe; the technical details below help if you report it."
        }
        ("warn", _, _) => "Bluink noticed something unusual but kept working.",
        _ => "",
    }
}

#[derive(Default, PartialEq, Eq)]
pub(super) struct Status {
    pub(super) project: String,
    /// The application's own phase name, kept for diagnostics.
    pub(super) phase: String,
    pub(super) ready: bool,
    pub(super) failed: bool,
    pub(super) processed: u64,
    pub(super) total: u64,
}

impl Status {
    pub(super) fn from_value(project: String, value: &Value) -> Self {
        let progress = &value["progress"];
        Self {
            project,
            phase: text(value["phase"].as_str().unwrap_or("Starting")),
            ready: value["ready"].as_bool() == Some(true),
            failed: !value["error"].is_null(),
            processed: progress["processed"].as_u64().unwrap_or(0),
            total: progress["total"].as_u64().unwrap_or(0),
        }
    }

    pub(super) fn percent(&self) -> Option<u64> {
        self.processed
            .min(self.total)
            .saturating_mul(100)
            .checked_div(self.total)
    }

    /// The startup step in a writer's words.
    pub(super) fn step(&self) -> &'static str {
        match self.phase.as_str() {
            "Opening project" | crate::application::OPENING_DATABASE => "Opening your project",
            crate::application::CREATING_PROJECT => "Creating a new project",
            "Recovering local Git history" => "Checking your project's history",
            "Preparing local history" => "Preparing your project's history",
            "Checkpointing saved changes" => "Saving a history checkpoint",
            crate::store::migrations::BACKING_UP => {
                "Upgrading your project: backing it up first (a large project takes a while)"
            }
            crate::store::migrations::CHECKING_BACKUP => {
                "Upgrading your project: checking the backup (a large project takes a while)"
            }
            crate::store::migrations::UPGRADING => "Upgrading your project",
            crate::store::migrations::CHECKING_UPGRADE => {
                "Upgrading your project: checking the result (a large project takes a while)"
            }
            "Stopping" | "Stopped" => "Closing Bluink",
            _ => "Getting your project ready",
        }
    }

    pub(super) fn closing(&self) -> bool {
        matches!(self.phase.as_str(), "Stopping" | "Stopped")
    }

    pub(super) fn activity(&self) -> String {
        let step = self.step();
        self.percent().map_or_else(
            || format!("{step}…"),
            |percent| format!("{step}… {percent}%"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(level: &str, message: &str) -> DiagnosticEvent {
        DiagnosticEvent {
            timestamp_ms: 0,
            level: level.to_owned(),
            target: "test".to_owned(),
            name: None,
            message: Some(message.to_owned()),
            fields: std::collections::BTreeMap::default(),
            spans: vec![],
            duration_ms: None,
            detail: None,
        }
    }

    #[test]
    fn request_summary_displays_operation_and_elapsed_milliseconds() {
        let mut request = event("warn", "slow HTTP request");
        request
            .fields
            .insert("operation".to_owned(), "list_facets".into());
        request.duration_ms = Some(1250.25);
        assert!(summary(&request).ends_with("WARN   slow HTTP request · list_facets (1250.2 ms)"));
    }

    #[test]
    fn slow_request_summary_explains_waits_without_dumping_request_data() {
        let mut request = event("warn", "slow HTTP request");
        request.target = "bluink.http".into();
        request.name = Some("request_complete".into());
        request.fields = serde_json::from_value(serde_json::json!({
            "operation": "create_item", "worker_queue_ms": 200.0,
            "sqlite_reader_ms": 40.0, "execute_ms": 100.0, "storage_lock_ms": 12.0,
            "sqlite_write_ms": 70.0,
            "encode_ms": 0.3, "body_read_ms": "private", "query": "private"
        }))
        .unwrap();
        request.duration_ms = Some(300.5);
        assert!(summary(&request).ends_with(
            "(300.5 ms) [queue 200.0 ms, reader wait 40.0 ms, execute 100.0 ms, locks 12.0 ms, write 70.0 ms]"
        ));
        assert!(!summary(&request).contains("private"));
        request.level = "debug".into();
        assert!(summary(&request).ends_with("(300.5 ms)"));
        request.level = "error".into();
        assert!(summary(&request).contains("queue 200.0 ms"));
    }

    #[test]
    fn terminal_control_strings_are_inert() {
        assert_eq!(text("hello\x1b[2J\n\r\u{202e}world"), "hello[2Jworld");
        assert!(!summary(&event("warn", "\x1b[31mBAD")).contains('\x1b'));
    }

    #[test]
    fn status_reads_as_plain_progress() {
        let mut snapshot = serde_json::json!({
            "phase": crate::application::OPENING_DATABASE,
            "ready": false,
        });
        let status = |snapshot: &Value| Status::from_value(String::new(), snapshot);
        assert_eq!(status(&snapshot).activity(), "Opening your project…");
        snapshot["phase"] = serde_json::json!(crate::application::CREATING_PROJECT);
        assert_eq!(status(&snapshot).activity(), "Creating a new project…");
        // A long schema upgrade says what it is doing rather than "Opening".
        snapshot["phase"] = serde_json::json!(crate::store::migrations::CHECKING_BACKUP);
        assert!(
            status(&snapshot)
                .activity()
                .starts_with("Upgrading your project: checking the backup")
        );
        snapshot["phase"] = serde_json::json!("Checkpointing saved changes");
        snapshot["progress"] = serde_json::json!({"processed":64,"total":128});
        assert_eq!(
            status(&snapshot).activity(),
            "Saving a history checkpoint… 50%"
        );
        snapshot["ready"] = serde_json::json!(true);
        assert!(status(&snapshot).ready);
        snapshot = serde_json::json!({"phase": "Stopping", "ready": true});
        assert_eq!(status(&snapshot).activity(), "Closing Bluink…");
        let failed = serde_json::json!({"phase":"Project initialization failed","error":"locked"});
        assert!(status(&failed).failed);
    }

    #[test]
    fn unknown_totals_never_claim_zero_percent() {
        let status = Status::from_value(
            "fixture".to_owned(),
            &serde_json::json!({"phase":"Discovering project files"}),
        );
        assert_eq!(status.activity(), "Getting your project ready…");
    }

    #[test]
    fn events_explain_themselves_in_plain_language() {
        let mut failed = event("error", "HTTP request failed");
        failed.name = Some("request_complete".into());
        assert!(explain(&failed).starts_with("Something you did in the browser"));
        let mut slow = event("warn", "slow HTTP request");
        slow.name = Some("request_complete".into());
        assert!(explain(&slow).contains("Nothing needs doing"));
        assert!(explain(&event("error", "Export generation failed")).starts_with("An export"));
        assert!(explain(&event("error", "anything else")).contains("saved writing is safe"));
        assert_eq!(explain(&event("info", "routine")), "");
    }
}
