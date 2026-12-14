// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! One search entry per page body (today) against one entry per paragraph,
//! built from a real project and queried the same way. Run with
//! `BLUINK_SEARCH_CORPUS=<project.sqlite3>`; the corpus is opened read-only.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::too_many_lines,
    reason = "A one-off measurement over page and paragraph counts far below these limits, read top to bottom."
)]

use rusqlite::{Connection, OpenFlags, params};
use serde_json::Value;
use std::time::{Duration, Instant};

/// Blocks whose own text is one search entry; containers are walked.
const UNITS: &[&str] = &[
    "paragraph",
    "heading",
    "code_block",
    "blockTitle",
    "boxHeading",
    "boxAttribution",
];
const SLOT_BITS: u32 = 20;

fn units(node: &Value, out: &mut Vec<String>) {
    if node["type"]
        .as_str()
        .is_some_and(|kind| UNITS.contains(&kind))
    {
        let mut text = String::new();
        collect(node, &mut text);
        if !text.trim().is_empty() {
            out.push(text);
        }
        return;
    }
    for child in node["content"].as_array().into_iter().flatten() {
        units(child, out);
    }
}

fn collect(node: &Value, out: &mut String) {
    if let Some(text) = node["text"].as_str() {
        out.push_str(text);
    }
    for child in node["content"].as_array().into_iter().flatten() {
        collect(child, out);
    }
}

fn index(path: &std::path::Path, name: &str) -> Connection {
    let db = Connection::open(path).unwrap();
    db.execute_batch(&format!(
        "PRAGMA journal_mode=WAL; PRAGMA synchronous=OFF; PRAGMA secure_delete=FAST;
        CREATE VIRTUAL TABLE {name} USING fts5(title, body, content='', contentless_delete=1, detail=full, columnsize=1);
        INSERT INTO {name}({name}, rank) VALUES ('deletemerge', 0);
        INSERT INTO {name}({name}, rank) VALUES ('automerge', 24);
        INSERT INTO {name}({name}, rank) VALUES ('crisismerge', 48);"
    ))
    .unwrap();
    db
}

fn percentiles(mut samples: Vec<Duration>) -> String {
    samples.sort();
    let at =
        |share: usize| samples[(samples.len() * share).div_ceil(100) - 1].as_secs_f64() * 1000.0;
    format!("{:.1} / {:.1} ms", at(50), at(95))
}

fn time(db: &Connection, sql: &str, terms: &[&str]) -> (String, usize) {
    let mut statement = db.prepare(sql).unwrap();
    let mut rows = 0;
    let mut samples = Vec::new();
    for iteration in 0..23 {
        let started = Instant::now();
        rows = statement
            .query_map(rusqlite::params_from_iter(terms), |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
            .count();
        if iteration >= 3 {
            samples.push(started.elapsed());
        }
    }
    (percentiles(samples), rows)
}

/// Ranked page results for terms that must all appear in the page, as the
/// query compiler builds them: one candidate set per term, joined by page.
fn ranked(table: &str, item: &str, aggregate: bool, count: usize) -> String {
    // bm25() cannot run inside an aggregate, so paragraph hits are listed
    // first and reduced to their best paragraph per page afterwards.
    let ctes = (0..count)
        .map(|index| {
            let hits = format!("SELECT {item} AS item, bm25({table}) AS score FROM {table} WHERE {table} MATCH ?{}", index + 1);
            if aggregate {
                format!("h{index} AS MATERIALIZED ({hits}), t{index} AS MATERIALIZED (SELECT item, min(score) AS score FROM h{index} GROUP BY item)")
            } else {
                format!("t{index} AS MATERIALIZED ({hits})")
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let joins = (1..count)
        .map(|index| format!(" JOIN t{index} USING(item)"))
        .collect::<Vec<_>>()
        .concat();
    let score = (0..count)
        .map(|index| format!("t{index}.score"))
        .collect::<Vec<_>>()
        .join("+");
    format!("WITH {ctes} SELECT item FROM t0{joins} ORDER BY {score} LIMIT 50")
}

#[test]
#[ignore = "Needs BLUINK_SEARCH_CORPUS; builds two full-text indexes from a real project"]
fn page_and_paragraph_search_entries() {
    let corpus = std::env::var("BLUINK_SEARCH_CORPUS").unwrap();
    let limit: usize =
        std::env::var("BLUINK_SEARCH_PAGES").map_or(usize::MAX, |value| value.parse().unwrap());
    let source = Connection::open_with_flags(
        format!("file:{}?mode=ro&immutable=1", corpus.replace('\\', "/")),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .unwrap();
    let temporary = tempfile::tempdir().unwrap();
    let page_path = temporary.path().join("page.sqlite3");
    let paragraph_path = temporary.path().join("paragraph.sqlite3");
    let mut page_db = index(&page_path, "page_fts");
    let mut paragraph_db = index(&paragraph_path, "para_fts");

    let started = Instant::now();
    let mut source = source;
    let read = source.transaction().unwrap();
    let ids = read
        .prepare("SELECT uuid FROM item WHERE type='page' AND state='active' ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    let (mut pages, mut paragraphs, mut text_bytes, mut largest) =
        (0_i64, 0_usize, 0_usize, (0_i64, Vec::new()));
    let total = ids.len().min(limit);
    let stride = (total / 100).max(1);
    let mut samples = Vec::new();
    let mut page_tx = page_db.transaction().unwrap();
    let mut paragraph_tx = paragraph_db.transaction().unwrap();
    for uuid in ids.iter().take(limit) {
        let Some(item) = crate::store::item::read(&read, uuid, true).unwrap() else {
            continue;
        };
        let mut found = Vec::new();
        units(&item["content"]["document"], &mut found);
        if found.is_empty() {
            continue;
        }
        pages += 1;
        text_bytes += found.iter().map(String::len).sum::<usize>();
        let found: Vec<String> = found
            .iter()
            .map(|text| crate::store::normalize::fts_text(text))
            .collect();
        page_tx
            .execute(
                "INSERT INTO page_fts(rowid, title, body) VALUES (?1, '', ?2)",
                params![2 * pages + 1, found.join("\n")],
            )
            .unwrap();
        for (slot, text) in found.iter().enumerate() {
            paragraph_tx
                .execute(
                    "INSERT INTO para_fts(rowid, title, body) VALUES (?1, '', ?2)",
                    params![(pages << SLOT_BITS) | slot as i64, text],
                )
                .unwrap();
        }
        paragraphs += found.len();
        if found.len() > largest.1.len() {
            largest = (pages, found.clone());
        }
        if (pages as usize).is_multiple_of(stride) && samples.len() < 100 {
            samples.push((pages, found.clone()));
        }
        if pages % 2000 == 0 {
            page_tx.commit().unwrap();
            paragraph_tx.commit().unwrap();
            page_tx = page_db.transaction().unwrap();
            paragraph_tx = paragraph_db.transaction().unwrap();
        }
    }
    page_tx.commit().unwrap();
    paragraph_tx.commit().unwrap();
    drop(read);
    for db in [&page_db, &paragraph_db] {
        db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA synchronous=FULL; PRAGMA wal_autocheckpoint=0;").unwrap();
    }
    println!(
        "corpus: {pages} pages, {paragraphs} paragraphs, {} MB of text, built in {:.0} s",
        text_bytes / 1_000_000,
        started.elapsed().as_secs_f64()
    );
    println!(
        "index size: page entries {} MB, paragraph entries {} MB",
        std::fs::metadata(&page_path).unwrap().len() / 1_000_000,
        std::fs::metadata(&paragraph_path).unwrap().len() / 1_000_000
    );

    // Words across the range of page frequency. Index terms are hex-encoded
    // words (`store::normalize::fts_token`), so decode them to pick words.
    page_db
        .execute_batch("CREATE VIRTUAL TABLE temp.vocab USING fts5vocab(main, page_fts, 'row')")
        .unwrap();
    let decode = |term: &str| -> Option<String> {
        let hex = term.strip_prefix('t')?;
        let bytes = (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok())
            .collect::<Option<Vec<_>>>()?;
        String::from_utf8(bytes)
            .ok()
            .filter(|word| word.len() > 2 && word.chars().all(|c| c.is_ascii_lowercase()))
    };
    let vocabulary: Vec<(String, i64)> = page_db
        .prepare("SELECT term, doc FROM temp.vocab")
        .unwrap()
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))
        .unwrap()
        .filter_map(|row| {
            let (term, doc) = row.unwrap();
            decode(&term).map(|word| (word, doc))
        })
        .collect();
    let near = |share: f64| -> (String, i64) {
        let target = (pages as f64 * share) as i64;
        vocabulary
            .iter()
            .min_by_key(|(_, doc)| (doc - target).abs())
            .unwrap()
            .clone()
    };
    let token = |word: &str| format!("\"{}\"", crate::store::normalize::fts_token(word));
    let shares = [0.9, 0.5, 0.1, 0.01, 0.001];
    let words: Vec<(String, i64)> = shares.iter().map(|share| near(*share)).collect();

    println!("| Search | Pages found | Page entries (p50 / p95) | Paragraph entries (p50 / p95) |");
    println!("| --- | --- | --- | --- |");
    let page_item = "rowid / 2";
    let paragraph_item = format!("rowid >> {SLOT_BITS}");
    let row = |label: String, page_sql: &str, paragraph_sql: &str, values: &[&str]| {
        let (page_time, page_rows) = time(&page_db, page_sql, values);
        let (paragraph_time, paragraph_rows) = time(&paragraph_db, paragraph_sql, values);
        println!("| {label} | {page_rows} / {paragraph_rows} | {page_time} | {paragraph_time} |");
    };
    for (word, doc) in &words {
        let quoted = token(word);
        row(
            format!("`{word}` (in {doc} pages), top 50"),
            &ranked("page_fts", page_item, false, 1),
            &ranked("para_fts", &paragraph_item, true, 1),
            &[&quoted],
        );
        row(
            format!("`{word}`, count of matching pages"),
            "SELECT count(*) FROM page_fts WHERE page_fts MATCH ?1",
            &format!(
                "SELECT count(DISTINCT {paragraph_item}) FROM para_fts WHERE para_fts MATCH ?1"
            ),
            &[&quoted],
        );
    }
    for (first, second) in [
        (words[2].0.clone(), near(0.12).0),
        (words[1].0.clone(), words[3].0.clone()),
        (words[0].0.clone(), words[1].0.clone()),
    ] {
        let pair = [token(&first), token(&second)];
        row(
            format!("`{first}` and `{second}`, anywhere in the page, top 50"),
            &ranked("page_fts", page_item, false, 2),
            &ranked("para_fts", &paragraph_item, true, 2),
            &[&pair[0], &pair[1]],
        );
        let together = format!("{} AND {}", pair[0], pair[1]);
        let (paragraph_time, paragraph_rows) = time(
            &paragraph_db,
            &format!(
                "WITH hits AS MATERIALIZED (SELECT {paragraph_item} AS item, bm25(para_fts) AS score FROM para_fts WHERE para_fts MATCH ?1) SELECT item, min(score) AS score FROM hits GROUP BY item ORDER BY score LIMIT 50"
            ),
            &[&together],
        );
        println!(
            "| `{first}` and `{second}`, in one paragraph, top 50 | — / {paragraph_rows} | not possible | {paragraph_time} |"
        );
    }
    for phrase in [["united", "states"], ["of", "the"]] {
        let quoted = format!(
            "\"{} {}\"",
            crate::store::normalize::fts_token(phrase[0]),
            crate::store::normalize::fts_token(phrase[1])
        );
        row(
            format!("phrase \"{} {}\", top 50", phrase[0], phrase[1]),
            &ranked("page_fts", page_item, false, 1),
            &ranked("para_fts", &paragraph_item, true, 1),
            &[&quoted],
        );
    }

    // Index writes for a one-word edit to the middle paragraph of sampled
    // pages, page by page in order: each is one save's search update.
    let wal = |path: &std::path::Path| {
        let mut name = path.as_os_str().to_owned();
        name.push("-wal");
        std::fs::metadata(name).map_or(0, |metadata| metadata.len())
    };
    let edit = |db: &Connection, path: &std::path::Path, rows: &[(i64, String)]| {
        db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
        let started = Instant::now();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        let table = if path == page_path.as_path() {
            "page_fts"
        } else {
            "para_fts"
        };
        for (rowid, body) in rows {
            db.execute(&format!("DELETE FROM {table} WHERE rowid = ?1"), [rowid])
                .unwrap();
            db.execute(
                &format!("INSERT INTO {table}(rowid, title, body) VALUES (?1, '', ?2)"),
                params![rowid, body],
            )
            .unwrap();
        }
        db.execute_batch("COMMIT").unwrap();
        (wal(path), started.elapsed())
    };
    let summary = |mut bytes: Vec<u64>, times: Vec<Duration>| {
        bytes.sort_unstable();
        let at = |share: usize| bytes[(bytes.len() * share).div_ceil(100) - 1] / 1024;
        format!(
            "WAL p50 {} KiB, p95 {} KiB, max {} KiB, mean {} KiB; time {}",
            at(50),
            at(95),
            bytes[bytes.len() - 1] / 1024,
            bytes.iter().sum::<u64>() / bytes.len() as u64 / 1024,
            percentiles(times)
        )
    };
    let (mut page_bytes, mut page_times, mut paragraph_bytes, mut paragraph_times) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (page, found) in samples.iter().chain(std::iter::once(&largest)) {
        let slot = found.len() / 2;
        let mut edited = found.clone();
        edited[slot].push(' ');
        edited[slot].push_str(&crate::store::normalize::fts_token("quietly"));
        let (bytes, elapsed) = edit(&page_db, &page_path, &[(2 * page + 1, edited.join("\n"))]);
        page_bytes.push(bytes);
        page_times.push(elapsed);
        let (bytes, elapsed) = edit(
            &paragraph_db,
            &paragraph_path,
            &[((page << SLOT_BITS) | slot as i64, edited[slot].clone())],
        );
        paragraph_bytes.push(bytes);
        paragraph_times.push(elapsed);
    }
    println!(
        "largest page: {} paragraphs; last edit wrote {} KiB (page entry) and {} KiB (paragraph entry)",
        largest.1.len(),
        page_bytes[page_bytes.len() - 1] / 1024,
        paragraph_bytes[paragraph_bytes.len() - 1] / 1024
    );
    println!(
        "{} one-word edits, page entries: {}",
        page_bytes.len(),
        summary(page_bytes, page_times)
    );
    println!(
        "{} one-word edits, paragraph entries: {}",
        paragraph_bytes.len(),
        summary(paragraph_bytes, paragraph_times)
    );
}
