// SPDX-License-Identifier: MPL-2.0
//! Opt-in interoperability check. The application itself never invokes these executables.
use super::*;
use std::{
    path::Path,
    process::{Command, Output},
};

fn git(cwd: &Path, isolated_home: &Path, args: &[&str]) -> Output {
    let mut command = Command::new("git");
    command
        .current_dir(cwd)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", isolated_home.join("gitconfig"))
        .env("HOME", isolated_home)
        .env("USERPROFILE", isolated_home)
        .env("GIT_TERMINAL_PROMPT", "0");
    command.output().unwrap()
}
fn success(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
#[ignore = "Requires a stock Git client with file:// transport support"]
fn stock_git_reads_current_and_historical_blobs() {
    let fixture = Fixture::new();
    let page = fixture.page("Stock Git");
    let id = page["id"].as_str().unwrap();
    let identity = ItemId::try_from(id).unwrap();
    let relative = identity.asset_directory(Path::new("")).join("cover.png");
    let mut versions = Vec::new();
    for bytes in [
        b"unavailable version".as_slice(),
        b"available old version",
        b"current version",
    ] {
        crate::versioning::test_support::asset(&fixture.root, id, "cover.png", bytes).unwrap();
        versions.push((fixture.store.checkpoint().unwrap().head.unwrap(), bytes));
    }
    let clients = tempfile::tempdir().unwrap();
    let home = clients.path().join("home");
    std::fs::create_dir(&home).unwrap();
    let url = url::Url::from_directory_path(fixture.root.join(checkpoints::DIRECTORY)).unwrap();
    success(git(
        clients.path(),
        &home,
        &["clone", url.as_str(), "checkout"],
    ));
    let checkout = clients.path().join("checkout");
    for (commit, expected) in versions {
        let spec = format!("{commit}:{}", relative.to_string_lossy().replace('\\', "/"));
        assert_eq!(
            success(git(&checkout, &home, &["cat-file", "blob", &spec])),
            expected
        );
    }
    fixture.close();
}
