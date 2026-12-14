// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Step 4 gates through the real save path: editor patches are merged and
//! written whole, and property saves write only the header.
use super::tests::{application, base};
use super::*;
use std::time::{Duration, Instant};

fn percentile(samples: &mut [Duration], share: usize) -> f64 {
    samples.sort();
    samples[(samples.len() * share).div_ceil(100) - 1].as_secs_f64() * 1000.0
}

fn wal(root: &std::path::Path) -> u64 {
    std::fs::metadata(root.join("project/project.sqlite3-wal")).map_or(0, |file| file.len())
}

fn checkpoint_wal(root: &std::path::Path) {
    let db = rusqlite::Connection::open(root.join("project/project.sqlite3")).unwrap();
    // Best effort: a reader holding an old snapshot can keep frames back.
    let _ = db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)");
}

/// A page of `blocks` paragraphs of about 1 KiB each.
fn large_page(app: &Application, blocks: usize) -> Value {
    let prose = "A writer follows a winding road through the forest and records the changes in the landscape as the seasons turn. ".repeat(9);
    let content: Vec<_> = (0..blocks)
        .map(|n| json!({"type":"paragraph","content":[{"type":"text","text":format!("{n} {prose}")}]}))
        .collect();
    let request = serde_json::from_value(json!({"meta":{"type":"page","title":"Large"},"content":{"document":{"type":"doc","content":content}}})).unwrap();
    serde_json::to_value(app.create_item(request).unwrap()).unwrap()
}

fn measure(blocks: usize, saves: usize) {
    let temp = tempfile::tempdir().unwrap();
    let app = application(temp.path());
    app.initialize_sync().unwrap();
    let mut page = large_page(&app, blocks);
    let (mut times, mut volumes) = (Vec::new(), Vec::new());
    for edit in 0..saves {
        let index = (edit * 7) % blocks;
        let blocks_now = page["content"]["document"]["content"].as_array().unwrap();
        let mut block = blocks_now[index].clone();
        block["content"][0]["text"] = json!(format!(
            "Edited {edit} {}",
            block["content"][0]["text"].as_str().unwrap()
        ));
        let id = block["attrs"]["id"].as_str().unwrap().to_owned();
        let order: Vec<_> = blocks_now
            .iter()
            .map(|block| block["attrs"]["id"].clone())
            .collect();
        let request = json!({"id":page["id"],"baseRevision":page["version"],"submissionId":uuid::Uuid::now_v7().to_string(),"device":"Gate","base":base(&page),
            "draft":{"kind":"documentPatch","meta":page["meta"],"content":{},"document":{"order":order,"blocks":{id.clone():block.clone()}}}});
        checkpoint_wal(temp.path());
        let started = Instant::now();
        let result = app
            .merge_item_draft(serde_json::from_value(request).unwrap())
            .unwrap();
        times.push(started.elapsed());
        volumes.push(wal(temp.path()));
        let MergeDraftResult::Ack { version, .. } = result else {
            panic!("expected an acknowledgement")
        };
        page["version"] = json!(version);
        page["content"]["document"]["content"][index] = block;
    }
    let mut properties = Vec::new();
    for edit in 0..saves {
        let request = serde_json::from_value(json!({"id":page["id"],"version":page["version"],"meta":{"title":format!("Large {edit}")}})).unwrap();
        let started = Instant::now();
        let item = app.update_item_meta(request).unwrap();
        properties.push(started.elapsed());
        page["version"] = json!(item.version);
        page["meta"]["title"] = json!(format!("Large {edit}"));
    }
    volumes.sort_unstable();
    let size = page["content"].to_string().len();
    println!(
        "{} KB page, {saves} saves: save p50 {:.1} ms, p95 {:.1} ms; WAL p50 {} KiB, p95 {} KiB; property save p95 {:.1} ms",
        size / 1000,
        percentile(&mut times, 50),
        percentile(&mut times, 95),
        volumes[volumes.len() / 2] / 1024,
        volumes[(volumes.len() * 95).div_ceil(100) - 1] / 1024,
        percentile(&mut properties, 95)
    );
    app.stop_sync().unwrap();
}

#[test]
#[ignore = "Step 4 gates: 1 MiB and 5 MB pages through the real merge path"]
fn whole_record_saves_against_the_step_4_gates() {
    measure(1024, 60);
    measure(5120, 20);
}
