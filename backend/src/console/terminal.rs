// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Server output: a banner for a person at the terminal, then a plain log.
//! Nothing is redrawn and no input is read, so the output scrolls and copies
//! like any other program's. Ctrl+C and closing the window stop Bluink.

use std::io::{self, Write};
use std::sync::atomic::Ordering;
use std::time::Duration;

use crossbeam_channel::Receiver;
use jiff::ZonedDateTime;

use super::Core;
use super::banner;
use super::model::{Status, clock, description, explain, summary, text};
use super::style::{Colour, Look, paint};
use super::system;
use crate::diagnostics::DiagnosticEvent;

const STOPPED: &str = "Bluink has stopped. You can close this window.";
const KEEP_OPEN: &str = "Keep this window open while you write. To quit, press Ctrl+C or close it.";
/// Continuation lines start under the text that follows the time.
const INDENT: &str = "          ";

/// Resident memory in whole megabytes, as Task Manager and Activity Monitor show it.
fn megabytes(core: &Core) -> Option<u64> {
    let rss = core.rss.load(Ordering::Relaxed);
    (rss > 0).then_some(rss / 1_048_576)
}

fn plural(count: u64, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn duration(seconds: u64) -> String {
    match (seconds / 3_600, seconds / 60 % 60) {
        (0, 0) => "less than a minute".to_owned(),
        (0, minutes) => plural(minutes, "minute", "minutes"),
        (hours, minutes) => format!(
            "{} {}",
            plural(hours, "hour", "hours"),
            plural(minutes, "minute", "minutes")
        ),
    }
}

fn diagnostics_file() -> Option<String> {
    let file = std::env::var("BLUINK_DIAGNOSTICS_FILE")
        .ok()
        .filter(|file| !file.is_empty())?;
    crate::diagnostics::file_capture_active().then(|| text(&file))
}

fn project_name(project: &str) -> String {
    text(
        &std::path::Path::new(project)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy(),
    )
}

fn now() -> String {
    ZonedDateTime::now().strftime("%H:%M:%S").to_string()
}

fn banner_lines(
    core: &Core,
    status: &Status,
    system: &str,
    width: usize,
    colour: Colour,
) -> Vec<String> {
    let name = core
        .options
        .project_name
        .as_deref()
        .map_or_else(|| project_name(&status.project), text);
    let title = if name.is_empty() {
        "Bluink".to_owned()
    } else {
        format!("Bluink · {name}")
    };
    let mut facts = vec![("Version", text(&core.options.cli_version))];
    if !status.project.is_empty() {
        let project = text(&status.project);
        facts.push((
            "Project",
            if core.options.new_project {
                format!("{project} (new)")
            } else {
                project
            },
        ));
    }
    facts.push(("System", system.to_owned()));
    if let Some(file) = diagnostics_file() {
        facts.push(("Log", file));
    }
    facts.push((
        "Started",
        ZonedDateTime::now().strftime("%Y-%m-%d %H:%M").to_string(),
    ));
    let mut lines = banner::render(&title, &facts, width, colour);
    lines.extend([String::new(), KEEP_OPEN.to_owned(), String::new()]);
    lines
}

/// A problem as a writer reads it: what it means, then what happened.
/// Warnings are troubleshooting notes and stay one quiet line.
fn problem(event: &DiagnosticEvent, colour: Colour) -> Vec<String> {
    let time = paint(colour, Look::Dim, &clock(event.timestamp_ms));
    if event.level != "error" {
        return vec![format!(
            "{time}  {}",
            paint(colour, Look::Dim, &description(event))
        )];
    }
    // The description ends with what the error said. A host failure's own
    // explanation, such as how to free a port, prints after the console stops.
    vec![
        format!(
            "{time}  {}",
            paint(colour, Look::Problem, &format!("! {}", explain(event)))
        ),
        format!("{INDENT}{}", paint(colour, Look::Dim, &description(event))),
    ]
}

/// Plain facts to paste into a problem report, free of the logo and colour so
/// that an ordinary selection copies them cleanly.
fn report(
    core: &Core,
    project: &str,
    system: &str,
    event: &DiagnosticEvent,
    colour: Colour,
) -> Vec<String> {
    let rule = paint(colour, Look::Dim, &"─".repeat(60));
    let mut facts = vec![
        ("Bluink", text(&core.options.cli_version)),
        ("System", system.to_owned()),
    ];
    if !project.is_empty() {
        facts.push(("Project", text(project)));
    }
    facts.extend([
        (
            "Address",
            core.address()
                .map_or_else(|| "Not ready".to_owned(), |address| format!("{address}/")),
        ),
        (
            "Memory",
            megabytes(core).map_or_else(
                || "Not measured".to_owned(),
                |megabytes| format!("{megabytes} MB"),
            ),
        ),
        (
            "Running",
            format!(
                "{} · process {}",
                duration(core.started.elapsed().as_secs()),
                std::process::id()
            ),
        ),
        (
            "Problems",
            format!(
                "{} · {} · {} not shown",
                plural(core.errors.load(Ordering::Relaxed), "error", "errors"),
                plural(core.warnings.load(Ordering::Relaxed), "warning", "warnings"),
                core.dropped.load(Ordering::Relaxed)
            ),
        ),
    ]);
    if let Some(file) = diagnostics_file() {
        facts.push(("Log", file));
    }
    facts.push((
        "Event",
        text(&serde_json::to_string(event).unwrap_or_default()),
    ));
    let mut lines = vec![
        String::new(),
        "If you report this problem, copy everything between the lines.".to_owned(),
        rule.clone(),
    ];
    lines.extend(
        facts
            .into_iter()
            .map(|(key, value)| format!("{key:9} {value}")),
    );
    lines.extend([rule, String::new()]);
    lines
}

pub(super) fn run(core: &Core, incoming: &Receiver<DiagnosticEvent>) -> io::Result<()> {
    let colour = Colour::detect(core.interactive);
    let width = crossterm::terminal::size().map_or(80, |(columns, _)| usize::from(columns));
    write(core, incoming, &mut io::stderr(), colour, width)
}

fn write(
    core: &Core,
    incoming: &Receiver<DiagnosticEvent>,
    output: &mut impl Write,
    colour: Colour,
    width: usize,
) -> io::Result<()> {
    let interactive = core.interactive;
    if !interactive {
        writeln!(output, "Bluink · {}", text(&core.options.cli_version))?;
    }
    let mut system = None::<String>;
    let mut banner = !interactive;
    let mut reported = false;
    let mut project_shown = false;
    let mut previous_step = None;
    let mut previous_address = None;
    loop {
        let stopping = core.stop_requested.load(Ordering::Acquire);
        if stopping && incoming.is_empty() {
            break;
        }
        let status = core.status();
        let events: Vec<_> = incoming.try_iter().take(128).collect();
        // Wait for the project so the banner can name it; never hold back a
        // problem or the final line for it.
        let problems = events
            .iter()
            .any(|event| matches!(event.level.as_str(), "error" | "warn"));
        if !banner && (!status.project.is_empty() || problems || stopping) {
            let system = system.get_or_insert_with(system::describe);
            for line in banner_lines(core, &status, system, width, colour) {
                writeln!(output, "{line}")?;
            }
            banner = true;
        }
        for event in events {
            if !interactive {
                writeln!(output, "{}", summary(&event))?;
                continue;
            }
            if !matches!(event.level.as_str(), "error" | "warn") {
                continue;
            }
            for line in problem(&event, colour) {
                writeln!(output, "{line}")?;
            }
            if event.level == "error" && !reported {
                reported = true;
                let system = system.get_or_insert_with(system::describe);
                for line in report(core, &status.project, system, &event, colour) {
                    writeln!(output, "{line}")?;
                }
            }
        }
        if !interactive && !project_shown && !status.project.is_empty() {
            let new = if core.options.new_project {
                " (new)"
            } else {
                ""
            };
            let name = core
                .options
                .project_name
                .as_deref()
                .map_or_else(|| project_name(&status.project), text);
            writeln!(output, "Project: {name}{new}")?;
            project_shown = true;
        }
        let milestone = status.percent().filter(|_| !status.failed).map(|p| p / 10);
        let step = Some((status.step(), milestone));
        if !status.phase.is_empty() && step != previous_step {
            previous_step = step;
            if !interactive {
                writeln!(output, "{}", status.activity())?;
            } else if !status.ready || status.closing() {
                let time = paint(colour, Look::Dim, &now());
                writeln!(output, "{time}  {}", status.activity())?;
            }
        }
        let address = core.address();
        if address != previous_address
            && let Some(address) = &address
        {
            if interactive {
                let time = paint(colour, Look::Dim, &now());
                if let Some(url) = &core.options.open_url {
                    // A development frontend serves the pages and sends its
                    // requests here.
                    let link = paint(colour, Look::Accent, url);
                    let server = paint(colour, Look::Dim, &format!("(server {address}/)"));
                    writeln!(output, "{time}  Bluink is ready at {link} {server}")?;
                } else {
                    let link = paint(colour, Look::Accent, &format!("{address}/"));
                    writeln!(output, "{time}  Bluink is ready at {link}")?;
                }
            } else {
                // Scripts wait for this exact line.
                writeln!(output, "Server started at {address}/")?;
            }
            previous_address = Some(address.clone());
        }
        output.flush()?;
        std::thread::sleep(Duration::from_millis(100));
    }
    writeln!(output, "{STOPPED}")?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use super::*;

    fn event(level: &str, message: &str) -> DiagnosticEvent {
        DiagnosticEvent {
            timestamp_ms: 0,
            level: level.to_owned(),
            target: "test".to_owned(),
            name: None,
            message: Some(message.to_owned()),
            fields: BTreeMap::new(),
            spans: Vec::new(),
            duration_ms: None,
            detail: None,
        }
    }

    fn session(interactive: bool, events: &[DiagnosticEvent]) -> String {
        let mut core = super::super::tests::fixture();
        let fixture = Arc::get_mut(&mut core).unwrap();
        fixture.interactive = interactive;
        let (sender, incoming) = crossbeam_channel::bounded(16);
        for event in events {
            fixture.admit(event);
            sender.send(event.clone()).unwrap();
        }
        core.stop_requested.store(true, Ordering::Release);
        let mut output = Vec::new();
        write(&core, &incoming, &mut output, Colour::None, 100).unwrap();
        String::from_utf8(output).unwrap()
    }

    #[test]
    fn plain_mode_streams_every_event_for_scripts() {
        let output = session(false, &[event("info", "routine"), event("warn", "slow")]);
        assert!(output.starts_with("Bluink · 26.10.1-alpha\n"));
        assert!(output.contains("INFO   routine"));
        assert!(output.contains("WARN   slow"));
        assert!(output.ends_with(&format!("{STOPPED}\n")));
        assert!(!output.contains('█'));
    }

    #[test]
    fn a_person_sees_the_banner_then_only_problems() {
        let mut failure = event("error", "Export generation failed");
        failure
            .fields
            .insert("operation".to_owned(), "export".into());
        let output = session(
            true,
            &[
                event("info", "routine"),
                event("warn", "slow HTTP request"),
                failure,
            ],
        );
        assert!(output.contains('█'), "{output}");
        assert!(output.contains(KEEP_OPEN));
        assert!(output.contains("Version  26.10.1-alpha"));
        assert!(!output.contains("routine"));
        assert!(output.contains("00  slow HTTP request"));
        assert!(output.contains("  ! An export couldn't be created."));
        assert!(output.contains(&format!("\n{INDENT}Export generation failed · export\n")));
        assert!(output.contains("copy everything between the lines"));
        assert!(output.contains("Problems  1 error · 1 warning · 0 not shown"));
        let report = output
            .lines()
            .find(|line| line.starts_with("Event "))
            .unwrap();
        assert!(report.contains("\"level\":\"error\""), "{report}");
        assert!(output.ends_with(&format!("{STOPPED}\n")));
    }

    #[test]
    fn host_failures_leave_their_redacted_text_to_the_host() {
        let mut failure = event("error", "");
        failure.message = None;
        failure.name = Some("host_error".to_owned());
        failure
            .fields
            .insert("error".to_owned(), "[redacted]".into());
        let lines = problem(&failure, Colour::None);
        assert!(lines[0].ends_with("! Bluink hit a problem it couldn't recover from. Quitting and restarting Bluink usually helps."));
        assert_eq!(lines[1], format!("{INDENT}host_error"));
        assert_eq!(lines.len(), 2);
    }

    #[test]
    fn only_the_first_problem_prints_a_report() {
        let output = session(true, &[event("error", "one"), event("error", "two")]);
        // No project was ever attached, so the report leaves the row out.
        assert!(!output.contains("Project "), "{output}");
        assert_eq!(
            output.matches("copy everything between the lines").count(),
            1
        );
        assert!(output.contains("  ! Something unexpected happened."));
        assert_eq!(output.matches("! Something unexpected").count(), 2);
    }
}
