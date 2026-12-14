// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::*;

#[test]
fn a_cancelled_exchange_starts_no_git_process() {
    let root = tempfile::tempdir().unwrap();
    let remote = Remote::initialize_local(&root.path().join("remote.git")).unwrap();
    let repo = git2::Repository::init_bare(root.path().join("local.git")).unwrap();
    let exchange = Exchange {
        cancel: Some(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
            true,
        ))),
        access: None,
    };
    let error = fetch(&repo, &remote, &exchange).err().unwrap();
    assert!(error.to_string().contains("cancelled"), "{error}");
}

#[test]
fn urls_do_not_embed_secrets_or_enable_untrusted_protocols() {
    for value in [
        "https://token@example.com/repo.git",
        "https://example.com/repo?token=secret",
        "ssh://git:secret@example.com/repo",
        "http://example.com/repo",
        "ext::bad",
        "relative/path",
        "ssh://host/repo",
        "git@example.com:org/repo.git",
        "ssh://git@example.com:2222/org/repo.git",
    ] {
        assert!(Remote::parse(value).is_err(), "{value}");
    }
    assert!(matches!(
        Remote::parse("https://example.com/org/repo.git").unwrap(),
        Remote::Network(_)
    ));
}
