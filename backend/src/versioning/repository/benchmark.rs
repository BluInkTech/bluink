// SPDX-License-Identifier: MPL-2.0
//! Explicit tree construction comparison on a disposable repository.

use super::*;
use git2::{Index, IndexEntry, IndexTime};
use std::time::{Duration, Instant};

fn entry(path: &str, id: Oid) -> IndexEntry {
    IndexEntry {
        ctime: IndexTime::new(0, 0),
        mtime: IndexTime::new(0, 0),
        dev: 0,
        ino: 0,
        mode: 0o100_644,
        uid: 0,
        gid: 0,
        file_size: 0,
        id,
        flags: 0,
        flags_extended: 0,
        path: path.as_bytes().to_vec(),
    }
}

fn sample(build: impl FnOnce() -> Oid, expected: Oid) -> Duration {
    let started = Instant::now();
    let actual = build();
    let elapsed = started.elapsed();
    assert_eq!(actual, expected);
    elapsed
}

fn print_samples(label: &str, samples: &mut [Duration]) {
    samples.sort_unstable();
    let ms = |sample: Duration| sample.as_secs_f64() * 1000.0;
    println!(
        "{label}: median {:.3} ms, p95 {:.3} ms",
        ms(samples[samples.len() / 2]),
        ms(samples[(samples.len() * 95).div_ceil(100) - 1])
    );
}

#[test]
#[ignore = "Explicit sparse tree construction benchmark"]
fn sparse_checkpoint_tree_construction() {
    let root = tempfile::tempdir().unwrap();
    let repo = Repository::init_bare(root.path()).unwrap();
    let old = repo.blob(b"Original").unwrap();
    let new = repo.blob(b"Updated").unwrap();
    let files = (0..55_000)
        .map(|id| (format!("items/{:02x}/{id:08x}.json", id % 256), Some(old)))
        .collect::<BTreeMap<_, _>>();
    let tree = changed_tree(&repo, None, &files).unwrap();
    let parent_tree = repo.find_tree(tree).unwrap();
    let signature = git2::Signature::now("Fixture", "fixture@bluink.invalid").unwrap();
    let parent = repo
        .commit(None, &signature, &signature, "Fixture", &parent_tree, &[])
        .unwrap();
    let path = files.first_key_value().unwrap().0;
    let delta = BTreeMap::from([(path.clone(), Some(new))]);
    let expected = changed_tree(&repo, Some(parent), &delta).unwrap();
    let mut retained = Index::new().unwrap();
    retained.read_tree(&parent_tree).unwrap();
    let mut current = Vec::new();
    let mut loaded = Vec::new();
    let mut reused = Vec::new();
    for _ in 0..40 {
        current.push(sample(
            || changed_tree(&repo, Some(parent), &delta).unwrap(),
            expected,
        ));
        loaded.push(sample(
            || {
                let mut index = Index::new().unwrap();
                index.read_tree(&parent_tree).unwrap();
                index.add(&entry(path, new)).unwrap();
                index.write_tree_to(&repo).unwrap()
            },
            expected,
        ));
        retained.add(&entry(path, old)).unwrap();
        reused.push(sample(
            || {
                retained.add(&entry(path, new)).unwrap();
                retained.write_tree_to(&repo).unwrap()
            },
            expected,
        ));
    }
    println!("55,000 paths, 256 buckets, one edit, 40 samples, identical tree IDs");
    print_samples("Current tree builder", &mut current);
    print_samples("Index loaded from parent", &mut loaded);
    print_samples("Retained index", &mut reused);
}
