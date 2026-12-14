// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! The `bluink` executable driven from outside, as a user or supervisor would:
//! arguments and output, plain-mode lifecycle, startup failures and the
//! one-shot commands. Cargo builds the executable under test.

#![allow(
    unused_crate_dependencies,
    reason = "Integration tests use only the dependencies they exercise."
)]
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "Test helpers fail loudly, like the tests that call them."
)]

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const EXECUTABLE: &str = env!("CARGO_BIN_EXE_bluink");

fn home(directory: &Path) -> PathBuf {
    directory.join(".test-user-home")
}

/// The caller's environment without colour, with user state and the
/// project registry inside the test. The short data folder keeps managed
/// project paths within Windows path limits.
fn prepare(command: &mut Command, home: &Path) {
    let data = home.join("d");
    command
        .env_remove("FORCE_COLOR")
        .env("NO_COLOR", "1")
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("LOCALAPPDATA", &data)
        .env("XDG_DATA_HOME", &data)
        .env("BLUINK_LOG_LEVEL", "error");
}

/// Bluink's data folder under `prepare`'s environment, as `AppData::locate`
/// finds it on each platform.
fn data_folder(home: &Path) -> PathBuf {
    if cfg!(windows) {
        home.join("d").join("Bluink")
    } else if cfg!(target_os = "macos") {
        home.join("Library/Application Support/Bluink")
    } else {
        home.join("d").join("bluink")
    }
}

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run(cwd: &Path, home: &Path, args: &[&str]) -> Run {
    let mut command = Command::new(EXECUTABLE);
    prepare(&mut command, home);
    let Output {
        status,
        stdout,
        stderr,
    } = command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    Run {
        code: status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    }
}

fn succeed(cwd: &Path, home: &Path, args: &[&str]) -> String {
    let result = run(cwd, home, args);
    assert_eq!(result.code, 0, "{args:?}: {}", result.stderr);
    result.stdout
}

fn json(cwd: &Path, home: &Path, args: &[&str]) -> Value {
    serde_json::from_str(&succeed(cwd, home, args)).unwrap()
}

/// A running executable whose output is collected; plain servers stop
/// gracefully on a `stop` line.
struct Server {
    child: Child,
    stdin: Option<ChildStdin>,
    output: Arc<Mutex<String>>,
}

impl Server {
    fn launch(cwd: &Path, home: &Path, args: &[&str], environment: &[(&str, &Path)]) -> Self {
        let mut command = Command::new(EXECUTABLE);
        prepare(&mut command, home);
        command.env("BLUINK_LOG_LEVEL", "debug");
        for (name, value) in environment {
            command.env(name, value);
        }
        let mut child = command
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let output = Arc::new(Mutex::new(String::new()));
        let collect = |stream: Box<dyn Read + Send>| {
            let output = Arc::clone(&output);
            std::thread::spawn(move || {
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    let mut output = output.lock().unwrap();
                    output.push_str(&line);
                    output.push('\n');
                }
            });
        };
        collect(Box::new(child.stdout.take().unwrap()));
        collect(Box::new(child.stderr.take().unwrap()));
        Self {
            stdin: child.stdin.take(),
            child,
            output,
        }
    }

    fn output(&self) -> String {
        self.output.lock().unwrap().clone()
    }

    fn ready(&mut self) -> String {
        let pattern = regex::Regex::new(r"Server started at (http://127\.0\.0\.1:\d+)").unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if let Some(found) = pattern.captures(&self.output()) {
                return found[1].to_owned();
            }
            assert!(
                self.child.try_wait().unwrap().is_none(),
                "Bluink exited before listening: {}",
                self.output()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("Bluink did not start: {}", self.output());
    }

    fn stop(&mut self, times: usize) {
        let stdin = self.stdin.as_mut().unwrap();
        for _ in 0..times {
            stdin.write_all(b"stop\n").unwrap();
        }
        stdin.flush().unwrap();
    }

    fn exit_code(&mut self) -> i32 {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                // Let the readers drain the final lines.
                std::thread::sleep(Duration::from_millis(50));
                return status.code().unwrap_or(-1);
            }
            assert!(
                Instant::now() < deadline,
                "Bluink did not exit: {}",
                self.output()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Create the project unless it exists; opening never creates one.
fn ensure_project(project: &Path, home: &Path) {
    if !project.join("project.sqlite3").is_file() {
        succeed(project.parent().unwrap(), home, &["init", path(project)]);
    }
}

fn plain_server(project: &Path, home: &Path) -> Server {
    ensure_project(project, home);
    Server::launch(
        project.parent().unwrap(),
        home,
        &[
            "server",
            "--plain",
            "--port",
            "0",
            "--project",
            project.to_str().unwrap(),
        ],
        &[],
    )
}

/// Run `operation` against a plain server for `project`, then stop it cleanly.
fn with_server<T>(project: &Path, home: &Path, operation: impl FnOnce(&str) -> T) -> T {
    let mut server = plain_server(project, home);
    let result = operation(&server.ready());
    server.stop(1);
    assert_eq!(server.exit_code(), 0, "{}", server.output());
    result
}

/// One HTTP/1.1 request to a plain server. Bluink answers RPCs with a fixed
/// length and closes the connection when asked, so the body is what follows
/// the headers.
fn http(url: &str, method: &str, path: &str, body: &str) -> (u16, Vec<u8>) {
    let address = url.strip_prefix("http://").unwrap();
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .unwrap();
    let status = std::str::from_utf8(&response[9..12])
        .unwrap()
        .parse()
        .unwrap();
    (status, response[split + 4..].to_vec())
}

fn rpc(url: &str, operation: &str, body: &Value) -> Value {
    let (status, response) = http(url, "POST", &format!("/api/{operation}"), &body.to_string());
    let value: Value = serde_json::from_slice(&response).unwrap();
    assert_eq!(status, 200, "{operation}: {value}");
    value
}

fn page(title: &str, text: &str) -> Value {
    let paragraph = if text.is_empty() {
        json!({"type": "paragraph"})
    } else {
        json!({"type": "paragraph", "content": [{"type": "text", "text": text}]})
    };
    json!({
        "meta": {"type": "page", "title": title},
        "content": {"document": {"type": "doc", "content": [paragraph]}},
    })
}

/// Seed pages through Rust validation over the real HTTP API.
fn seed(project: &Path, home: &Path, pages: &[(&str, &str)]) -> Vec<String> {
    with_server(project, home, |url| {
        pages
            .iter()
            .map(|(title, text)| {
                rpc(url, "create_item", &page(title, text))["id"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect()
    })
}

fn path(value: &Path) -> &str {
    value.to_str().unwrap()
}

/// A project that reopens cleanly was released and left consistent.
fn reopens(project: &Path, home: &Path) {
    succeed(project, home, &["history", "--project", path(project)]);
}

#[test]
fn help_version_and_argument_errors_need_no_project_or_resources() {
    let directory = tempfile::tempdir().unwrap();
    let (root, home) = (directory.path(), &home(directory.path()));
    for name in ["server", "export", "publication"] {
        let help = run(root, home, &[name, "--help"]);
        assert_eq!(help.code, 0, "{}", help.stderr);
        assert!(help.stdout.contains(&format!("Usage: bluink {name}")));
        assert_eq!(help.stderr, "");
        assert!(!help.stdout.contains('\u{1b}'));
    }
    let version = run(root, home, &["--version"]);
    assert!(
        regex::Regex::new(r"^bluink v\S+\r?\n$")
            .unwrap()
            .is_match(&version.stdout)
    );
    let identity: Value = serde_json::from_str(&succeed(root, home, &["build-info"])).unwrap();
    assert!(identity["sourceDigest"].is_string());
    let overview = succeed(root, home, &["--help"]);
    assert!(overview.contains("Get started:") && !overview.contains("build-info"));
    // Usage errors exit with clap's usage code and suggest the likely command.
    let unknown = run(root, home, &["sever"]);
    assert_eq!(unknown.code, 2);
    assert_eq!(unknown.stdout, "");
    assert!(unknown.stderr.contains("unrecognized subcommand 'sever'"));
    assert!(unknown.stderr.contains("'server'"));
    let option = run(root, home, &["server", "--bogus"]);
    assert_eq!(option.code, 2);
    assert!(option.stderr.contains("unexpected argument '--bogus'"));
    // Nothing above created a project.
    assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
}

#[test]
fn first_run_creates_projects_only_where_asked() {
    let directory = tempfile::tempdir().unwrap();
    let (root, home) = (directory.path(), &home(directory.path()));
    // Before the first launch there is no default, and nothing creates one.
    for args in [&["notes"][..], &["--plain", "--port", "0"]] {
        let missing = run(root, home, args);
        assert_eq!(missing.code, 1);
        assert!(
            missing.stderr.contains("There is no default project yet"),
            "{}",
            missing.stderr
        );
    }
    assert!(!data_folder(home).join("projects").exists());
    // An explicit folder opens only an existing project.
    let documents = root.join("documents");
    std::fs::create_dir(&documents).unwrap();
    std::fs::write(documents.join("todo.txt"), "milk").unwrap();
    let refused = run(root, home, &["-P", "documents", "--plain", "--port", "0"]);
    assert_eq!(refused.code, 1);
    assert!(
        refused.stderr.contains("bluink init documents"),
        "{}",
        refused.stderr
    );
    assert_eq!(
        run(root, home, &["-P", "empty", "--plain", "--port", "0"]).code,
        1
    );
    assert!(!root.join("empty").exists());
    assert_eq!(std::fs::read_dir(&documents).unwrap().count(), 1);
    // The first interactive launch creates Default; later ones reopen it.
    for expected in ["Project: Default (new)", "Project: Default\n"] {
        let mut server = Server::launch(root, home, &["--no-open", "--port", "0"], &[]);
        server.ready();
        server.stop(1);
        assert_eq!(server.exit_code(), 0, "{}", server.output());
        assert!(server.output().contains(expected), "{}", server.output());
    }
    let listed: Value = json(root, home, &["projects", "list", "--json"]);
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["name"], "Default");
    assert_eq!(listed[0]["default"], true);
    assert_eq!(listed[0]["status"], "ready");
    assert_eq!(succeed(root, home, &["notes"]).trim(), "No notes yet.");
    // init creates a project on request, even beside other files, only once,
    // and registers it without changing the default.
    let created = succeed(root, home, &["init", "documents"]);
    assert!(created.contains("bluink -P documents"), "{created}");
    assert!(!created.contains("default project"), "{created}");
    let again = run(root, home, &["init", "documents"]);
    assert_eq!(again.code, 1);
    assert!(again.stderr.contains("There is already a Bluink project"));
    // Opening Default from inside another project folder points at that folder.
    let hinted = run(&documents, home, &["notes"]);
    assert_eq!(hinted.code, 0, "{}", hinted.stderr);
    assert!(hinted.stderr.contains("bluink -P ."), "{}", hinted.stderr);
    // Names select registered projects; the default changes only on request.
    assert_eq!(
        succeed(root, home, &["notes", "--project-name", " documents "]).trim(),
        "No notes yet."
    );
    succeed(
        root,
        home,
        &["projects", "rename", "Novel", "--project-name", "documents"],
    );
    succeed(
        root,
        home,
        &["projects", "default", "--project-name", "Novel"],
    );
    let listed: Value = json(root, home, &["projects", "list", "--json"]);
    let novel = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "Novel")
        .unwrap();
    assert_eq!(novel["default"], true);
    succeed(
        root,
        home,
        &["projects", "rename", "Novel", "--project-name", "Default"],
    );
    let ambiguous = run(root, home, &["notes", "--project-name", "Novel"]);
    assert_eq!(ambiguous.code, 1);
    assert!(
        ambiguous.stderr.contains("More than one project"),
        "{}",
        ambiguous.stderr
    );
    let unknown = run(root, home, &["notes", "--project-name", "Nothing"]);
    assert!(
        unknown.stderr.contains("No project is named"),
        "{}",
        unknown.stderr
    );
    // A damaged registry is reported, never replaced; folders still open.
    let registry = data_folder(home).join("registry.json");
    std::fs::write(&registry, "{").unwrap();
    let damaged = run(root, home, &["notes"]);
    assert!(damaged.stderr.contains("damaged"), "{}", damaged.stderr);
    assert_eq!(
        succeed(root, home, &["notes", "-P", "documents"]).trim(),
        "No notes yet."
    );
    assert_eq!(std::fs::read_to_string(&registry).unwrap(), "{");
}

fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// A device keeps one copy of each project: a hand-made second copy opens
/// with a warning but is never registered, and a moved project relinks.
#[test]
fn a_hand_copied_project_is_not_registered_beside_the_original() {
    let directory = tempfile::tempdir().unwrap();
    let (root, home) = (directory.path(), &home(directory.path()));
    let original = root.join("novel");
    ensure_project(&original, home);
    let copy = root.join("novel-copy");
    copy_folder(&original, &copy);
    let opened = run(root, home, &["notes", "-P", "novel-copy"]);
    assert_eq!(opened.code, 0, "{}", opened.stderr);
    assert!(
        opened.stderr.contains("another copy of the project"),
        "{}",
        opened.stderr
    );
    let refused = run(root, home, &["projects", "default", "-P", "novel-copy"]);
    assert_eq!(refused.code, 1);
    assert!(
        refused.stderr.contains("move or rename that folder"),
        "{}",
        refused.stderr
    );
    // Once the registered folder is gone, the copy takes its place.
    std::fs::rename(&original, root.join("old-novel")).unwrap();
    succeed(root, home, &["projects", "default", "-P", "novel-copy"]);
    let listed = json(root, home, &["projects", "list", "--json"]);
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["name"], "novel");
    // The relinked path is resolved: macOS's temporary folder is a symlink.
    assert_eq!(
        Path::new(listed[0]["path"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        copy.canonicalize().unwrap()
    );
    assert_eq!(succeed(root, home, &["notes"]).trim(), "No notes yet.");
}

/// libgit2 refuses repository files beyond Windows' 260 characters, so
/// projects are refused up front where their history would not fit.
#[cfg(windows)]
#[test]
fn windows_refuses_project_folders_too_long_for_their_history() {
    let directory = tempfile::tempdir().unwrap();
    let (root, home) = (directory.path(), &home(directory.path()));
    let deep = root.join("n".repeat(170));
    let refused = run(root, home, &["init", path(&deep)]);
    assert_eq!(refused.code, 1);
    assert!(
        refused.stderr.contains("at most 160 characters"),
        "{}",
        refused.stderr
    );
    assert!(!deep.exists());
    assert!(!home.join("d").join("Bluink").join("registry.json").exists());
    // A data folder too deep for Default points at init instead.
    let mut command = Command::new(EXECUTABLE);
    prepare(&mut command, home);
    let output = command
        .args(["--no-open", "--port", "0"])
        .current_dir(root)
        .env("LOCALAPPDATA", root.join("l".repeat(100)))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("the first project you create becomes your default"),
        "{stderr}"
    );
    assert!(
        !root
            .join("l".repeat(100))
            .join("Bluink")
            .join("projects")
            .exists()
    );
}

#[test]
fn plain_mode_reports_readiness_and_serves_the_saved_page() {
    let directory = tempfile::tempdir().unwrap();
    let (root, home) = (directory.path(), &home(directory.path()));
    let project = root.join("project");
    let ids = seed(&project, home, &[("Progress fixture", "")]);
    let mut server = plain_server(&project, home);
    let url = server.ready();
    assert!(!server.output().contains('\u{1b}'));
    let item = rpc(&url, "read_item", &json!({"id": ids[0]}));
    assert_eq!(item["meta"]["title"], "Progress fixture");
    server.stop(1);
    assert_eq!(server.exit_code(), 0, "{}", server.output());
    assert!(
        server
            .output()
            .contains("Bluink has stopped. You can close this window.")
    );
}

#[test]
fn stop_requests_coalesce_and_diagnostics_flush_before_release() {
    let directory = tempfile::tempdir().unwrap();
    let (root, home) = (directory.path(), &home(directory.path()));
    let diagnostics = root.join("diagnostics.jsonl");
    let project = root.join("project");
    ensure_project(&project, home);
    let mut server = Server::launch(
        root,
        home,
        &[
            "server",
            "--port",
            "0",
            "--no-open",
            "--project",
            path(&project),
        ],
        &[("BLUINK_DIAGNOSTICS_FILE", &diagnostics)],
    );
    let url = server.ready();
    assert_eq!(http(&url, "GET", "/api/read_storage_status", "").0, 200);
    server.stop(2);
    assert_eq!(server.exit_code(), 0, "{}", server.output());
    assert_eq!(server.output().matches("shutdown_requested").count(), 1);
    let captured = std::fs::read_to_string(&diagnostics).unwrap();
    assert!(captured.contains("read_storage_status"));
    assert!(captured.contains("shutdown_requested"));
    assert!(
        captured
            .lines()
            .any(|line| serde_json::from_str::<Value>(line).unwrap()["name"] == "application.stop"),
        "Final application cleanup must reach capture before exit"
    );
    reopens(&project, home);
}

#[cfg(unix)]
#[test]
fn signals_stop_the_server_gracefully() {
    let directory = tempfile::tempdir().unwrap();
    let (root, home) = (directory.path(), &home(directory.path()));
    let mut server = plain_server(&root.join("project"), home);
    server.ready();
    for signal in ["TERM", "INT"] {
        Command::new("kill")
            .args([&format!("-{signal}"), &server.child.id().to_string()])
            .status()
            .unwrap();
    }
    assert_eq!(server.exit_code(), 0, "{}", server.output());
    reopens(&root.join("project"), home);
}

#[test]
fn a_stop_during_startup_drains_the_project_once() {
    let directory = tempfile::tempdir().unwrap();
    let (root, home) = (directory.path(), &home(directory.path()));
    let project = root.join("project");
    let mut server = plain_server(&project, home);
    server.stop(1);
    assert_eq!(server.exit_code(), 0, "{}", server.output());
    // The stop may land before the project exists; a later start must work.
    with_server(&project, home, |_| {});
}

#[test]
fn a_second_launch_reuses_the_running_bluink_for_the_same_project() {
    let directory = tempfile::tempdir().unwrap();
    let (root, home) = (directory.path(), &home(directory.path()));
    let project = root.join("project");
    let mut running = plain_server(&project, home);
    let url = running.ready();
    let port = url.rsplit(':').next().unwrap();
    let again = run(
        root,
        home,
        &[
            "server",
            "--no-open",
            "--port",
            port,
            "--project",
            path(&project),
        ],
    );
    assert_eq!(again.code, 0, "{}", again.stderr);
    assert!(
        again
            .stdout
            .contains("Bluink is already running for this project")
    );
    // A different project on the same port is a real conflict.
    ensure_project(&root.join("other"), home);
    let other = run(
        root,
        home,
        &[
            "server",
            "--no-open",
            "--port",
            port,
            "--project",
            path(&root.join("other")),
        ],
    );
    assert_eq!(other.code, 1);
    assert!(
        other
            .stderr
            .contains(&format!("Port {port} is already in use"))
    );
    running.stop(1);
    assert_eq!(running.exit_code(), 0, "{}", running.output());
}

#[test]
fn startup_failures_release_the_project_and_explain_a_taken_port() {
    let directory = tempfile::tempdir().unwrap();
    let (root, home) = (directory.path(), &home(directory.path()));
    let blocker = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = blocker.local_addr().unwrap().port().to_string();
    let project = root.join("project");
    ensure_project(&project, home);
    let collision = run(
        root,
        home,
        &[
            "server",
            "--plain",
            "--port",
            &port,
            "--project",
            path(&project),
        ],
    );
    assert_eq!(collision.code, 1);
    assert!(
        collision
            .stderr
            .contains(&format!("Port {port} is already in use"))
    );
    assert!(
        collision
            .stderr
            .contains("Or choose another port with --port.")
    );
    reopens(&project, home);
    drop(blocker);
    let file = root.join("not-a-folder");
    std::fs::write(&file, "not a project directory").unwrap();
    let invalid = run(
        root,
        home,
        &["server", "--plain", "--port", "0", "--project", path(&file)],
    );
    assert_eq!(invalid.code, 1);
    assert!(!format!("{}{}", invalid.stdout, invalid.stderr).contains("Server started"));
    assert_ne!(invalid.stderr, "");
}

fn fixture(project: &Path, home: &Path) -> (String, String) {
    let ids = seed(
        project,
        home,
        &[
            ("Home 文学", "Home 文学 body <safe> & complete."),
            ("Chapter", "Chapter body <safe> & complete."),
        ],
    );
    (ids[0].clone(), ids[1].clone())
}

#[test]
fn rebuild_projections_publishes_searchable_results_to_an_open_server() {
    let directory = tempfile::tempdir().unwrap();
    let (root, home) = (directory.path(), &home(directory.path()));
    let project = root.join("project");
    let (_, chapter) = fixture(&project, home);
    let mut server = plain_server(&project, home);
    let url = server.ready();
    let saved = rpc(&url, "read_item", &json!({"id": chapter}));
    let cursor = rpc(&url, "read_changes", &json!({}))["cursor"].clone();
    // The project defaults to the current directory, as for backup and export.
    let output = succeed(&project, home, &["rebuild-projections"]);
    let changes = rpc(&url, "read_changes", &json!({"cursor": cursor}));
    assert_eq!(
        output.trim(),
        format!(
            "Rebuilt query projections at generation {}.",
            changes["cursor"]["generation"].as_str().unwrap()
        )
    );
    assert!(
        changes["batches"]
            .as_array()
            .unwrap()
            .iter()
            .any(|batch| batch["reset"] == true)
    );
    assert_eq!(rpc(&url, "read_item", &json!({"id": chapter})), saved);
    let matches = rpc(
        &url,
        "query_items",
        &json!({"query": {"version": 1, "sort": [], "clauses": [{
            "polarity": "required",
            "predicate": {"kind": "text", "value": "chapter", "mode": "terms"},
        }]}}),
    );
    assert!(
        matches["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == chapter)
    );
    server.stop(1);
    assert_eq!(server.exit_code(), 0, "{}", server.output());
}

#[test]
fn history_restore_and_sync_share_reviewed_local_project_operations() {
    let directory = tempfile::tempdir().unwrap();
    let (root, home) = (directory.path(), &home(directory.path()));
    let project = root.join("project");
    fixture(&project, home);
    let history = json(
        root,
        home,
        &["history", "--project", path(&project), "--limit", "1"],
    );
    assert_eq!(history["entries"].as_array().unwrap().len(), 1);
    let checkpoint = history["entries"][0]["id"].as_str().unwrap().to_owned();
    let restore = ["restore", &checkpoint, "--project", path(&project)];
    let extra = seed(
        &project,
        home,
        &[("Later writing", "Preserved by a checkpoint.")],
    );
    let preview = json(root, home, &restore);
    assert!(
        preview["changedItems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|change| change["id"] == extra[0])
    );
    seed(
        &project,
        home,
        &[("Newer than the preview", "Preserved by a checkpoint.")],
    );
    let token = preview["reviewToken"].as_str().unwrap();
    let stale = run(root, home, &[&restore[..], &["--confirm", token]].concat());
    assert_ne!(stale.code, 0);
    assert!(stale.stderr.to_lowercase().contains("preview changed"));
    let fresh = json(root, home, &restore);
    let token = fresh["reviewToken"].as_str().unwrap();
    json(root, home, &[&restore[..], &["--confirm", token]].concat());
    let origin = root.join("writing.git");
    let project = ["--project", path(&project)];
    let status = json(root, home, &[&["sync", "status"][..], &project].concat());
    assert!(status["origin"].is_null());
    json(
        root,
        home,
        &[
            &["sync", "connect", path(&origin), "--create"][..],
            &project,
        ]
        .concat(),
    );
    assert_eq!(
        json(root, home, &[&["sync"][..], &project].concat())["state"],
        "synced"
    );
    let disconnected = json(
        root,
        home,
        &[&["sync", "disconnect"][..], &project].concat(),
    );
    assert!(disconnected["origin"].is_null());
    // The clone is this device's second copy of the project: refused, and its
    // new folder discarded, unless the writer replaces the first copy.
    let clone = root.join("clone");
    let refused = run(root, home, &["sync", "clone", path(&origin), path(&clone)]);
    assert_eq!(refused.code, 1);
    assert!(refused.stderr.contains("--replace"), "{}", refused.stderr);
    assert!(!clone.exists());
    let replaced = run(
        root,
        home,
        &["sync", "clone", path(&origin), path(&clone), "--replace"],
    );
    assert_eq!(replaced.code, 0, "{}", replaced.stderr);
    assert!(
        replaced.stderr.contains("previous copy is kept in"),
        "{}",
        replaced.stderr
    );
    assert_eq!(
        serde_json::from_str::<Value>(&replaced.stdout).unwrap()["path"],
        path(&clone)
    );
    assert!(!root.join("project").exists());
    let aside = std::fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .find(|name| name.starts_with("project.replaced-"))
        .unwrap();
    assert!(root.join(aside).join("project.sqlite3").is_file());
    assert_ne!(
        json(root, home, &["history", "--project", path(&clone)])["entries"],
        json!([])
    );
    // The replacement keeps the project's default designation.
    let listed = json(root, home, &["projects", "list", "--json"]);
    assert_eq!(listed[0]["path"], path(&clone));
    assert_eq!(listed[0]["default"], true);
}

#[test]
fn export_forwards_flags_resolves_packaged_pdf_resources_and_separates_errors() {
    let directory = tempfile::tempdir().unwrap();
    let (root, home) = (directory.path(), &home(directory.path()));
    let project = root.join("project");
    let (page, _) = fixture(&project, home);
    let checked = run(
        root,
        home,
        &[
            "export",
            "html",
            &page,
            "--project",
            path(&project),
            "--check",
        ],
    );
    assert_eq!(checked.code, 0, "{}", checked.stderr);
    assert_eq!(
        serde_json::from_str::<Value>(&checked.stdout).unwrap()["pageId"],
        page.as_str()
    );
    assert_eq!(checked.stderr, "");
    let generated = succeed(
        root,
        home,
        &[
            "export",
            "pdf",
            &page,
            "--project",
            path(&project),
            "-o",
            "./note.pdf",
        ],
    );
    assert_eq!(
        Path::new(generated.trim()).canonicalize().unwrap(),
        root.join("note.pdf").canonicalize().unwrap()
    );
    assert!(
        std::fs::read(root.join("note.pdf"))
            .unwrap()
            .starts_with(b"%PDF-")
    );
    let invalid = run(root, home, &["export", "html", &page, "--unknown-option"]);
    assert_eq!(invalid.code, 2);
    assert_eq!(invalid.stdout, "");
    assert!(
        invalid
            .stderr
            .contains("unexpected argument '--unknown-option'")
    );
    let listed = succeed(
        root,
        home,
        &["notes", "chapter", "--project", path(&project)],
    );
    assert!(listed.starts_with("ID "), "{listed}");
    assert!(listed.trim_end().ends_with("  Chapter"), "{listed}");
}

#[test]
fn publication_create_inspect_plan_and_generate_return_json_results() {
    let directory = tempfile::tempdir().unwrap();
    let (root, home) = (directory.path(), &home(directory.path()));
    let project = root.join("project");
    let (page, chapter) = fixture(&project, home);
    std::fs::write(
        root.join("book.json"),
        json!({
            "title": "CLI book",
            "content": {
                "kind": "publication",
                "selectedOutput": "site",
                "rootPageId": page,
                "outline": [{"kind": "page", "pageId": chapter, "children": []}],
                "selectionRules": [],
                "themeId": "classic",
                "targets": {
                    "pdf": {"profile": "default", "outsideLinks": "error"},
                    "html": {"outsideLinks": "error"},
                    "docx": {"outsideLinks": "error"},
                    "epub": {"outsideLinks": "error"},
                    "site": {"layout": "documentation", "outsideLinks": "error"},
                },
            },
        })
        .to_string(),
    )
    .unwrap();
    let project = path(&project);
    let created = succeed(
        root,
        home,
        &["publication", "create", "./book.json", "--project", project],
    );
    let id = created.trim();
    assert!(regex::Regex::new(r"^[0-9a-f-]{36}$").unwrap().is_match(id));
    let inspected = json(
        root,
        home,
        &["publication", "inspect", id, "--project", project],
    );
    assert_eq!(inspected["meta"]["title"], "CLI book");
    let planned = json(
        root,
        home,
        &[
            "publication",
            "plan",
            id,
            "--format",
            "site",
            "--project",
            project,
        ],
    );
    assert_eq!(planned["pages"].as_array().unwrap().len(), 2);
    let generated = json(
        root,
        home,
        &[
            "publication",
            "generate",
            id,
            "--format",
            "site",
            "-o",
            "./site",
            "--project",
            project,
        ],
    );
    assert_eq!(
        Path::new(generated["output"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        root.join("site").canonicalize().unwrap()
    );
    assert_ne!(std::fs::read(root.join("site/index.html")).unwrap(), b"");
    let listed = json(
        root,
        home,
        &["publication", "list", "--json", "--project", project],
    );
    assert_eq!(listed[0]["id"], id);
    assert_eq!(listed[0]["title"], "CLI book");
}

#[test]
fn portable_export_import_and_full_backup_restore_preserve_uncheckpointed_saves() {
    let directory = tempfile::tempdir().unwrap();
    let (root, home) = (directory.path(), &home(directory.path()));
    let source = root.join("source");
    fixture(&source, home);
    let (portable, backup) = (root.join("portable"), root.join("backup"));
    let (imported, restored) = (root.join("imported"), root.join("restored"));
    // Export and back up while the writer is open, before any checkpoint.
    let id = with_server(&source, home, |url| {
        let page = rpc(url, "create_item", &page("Uncheckpointed page", ""));
        let exported = json(
            root,
            home,
            &[
                "export-project",
                path(&portable),
                "--project",
                path(&source),
            ],
        );
        assert!(exported["items"].as_u64().unwrap() >= 3);
        assert!(exported["snapshotBytes"].as_u64().unwrap() > 0);
        let backed_up = json(
            root,
            home,
            &["backup", path(&backup), "--project", path(&source)],
        );
        assert!(backed_up["snapshot"]["projectId"].is_string());
        page["id"].as_str().unwrap().to_owned()
    });
    let mut entries: Vec<_> = std::fs::read_dir(&portable)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    entries.sort();
    // The checkpointed writing travels with the project as stats records.
    assert_eq!(entries, ["bluink.json", "items", "stats"]);
    let title = |project: &Path| {
        with_server(project, home, |url| {
            rpc(url, "read_item", &json!({"id": id}))["meta"]["title"].clone()
        })
    };
    // Both carry the source project's identity, so each is refused before any
    // work until it replaces this device's copy, which is kept renamed aside.
    let refused = run(root, home, &["import", path(&portable), path(&imported)]);
    assert_eq!(refused.code, 1);
    assert!(
        refused.stderr.contains("already has the project"),
        "{}",
        refused.stderr
    );
    assert!(!imported.exists());
    succeed(
        root,
        home,
        &["import", path(&portable), path(&imported), "--replace"],
    );
    assert!(!source.exists());
    assert_eq!(title(&imported), "Uncheckpointed page");
    let refused = run(
        root,
        home,
        &["restore-backup", path(&backup), path(&restored)],
    );
    assert_eq!(refused.code, 1);
    assert!(!restored.exists());
    succeed(
        root,
        home,
        &[
            "restore-backup",
            path(&backup),
            path(&restored),
            "--replace",
        ],
    );
    assert!(!imported.exists());
    assert_eq!(title(&restored), "Uncheckpointed page");
    let replaced = std::fs::read_dir(root)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".replaced-")
        })
        .count();
    assert_eq!(replaced, 2);
    let duplicate = run(
        root,
        home,
        &["import", path(&portable), path(&restored), "--replace"],
    );
    assert_ne!(duplicate.code, 0);
    assert!(restored.join("project.sqlite3").is_file());
}
