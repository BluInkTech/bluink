// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use crate::records::PassageRecord;
use serde_json::{Value as JsonValue, json};

const MAX_FRAGMENT_BYTES: usize = 65_536;
const MAX_PREVIEW_CHARS: usize = 8_192;

fn labels(value: Option<&JsonValue>) -> Vec<String> {
    let mut result = value
        .and_then(JsonValue::as_array)
        .into_iter()
        .flatten()
        .filter_map(JsonValue::as_str)
        .filter(|key| !key.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    result.sort();
    result.dedup();
    result
}

fn text_of(node: &JsonValue, output: &mut String) {
    if let Some(text) = node.get("text").and_then(JsonValue::as_str) {
        output.push_str(text);
    }
    if let Some(children) = node.get("content").and_then(JsonValue::as_array) {
        for child in children {
            text_of(child, output);
        }
    }
}

fn bounded_fragment(node: &JsonValue) -> (JsonValue, bool) {
    let complete = json!({"type":"doc","content":[node]});
    if serde_json::to_vec(&complete).is_ok_and(|bytes| bytes.len() <= MAX_FRAGMENT_BYTES) {
        return (complete, false);
    }
    let mut text = String::new();
    text_of(node, &mut text);
    let clipped = text.chars().take(MAX_PREVIEW_CHARS).collect::<String>();
    (
        json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":clipped}]}]}),
        true,
    )
}

struct Projection<'a> {
    item_id: &'a str,
    revision: &'a str,
    note_title: &'a str,
    records: Vec<PassageRecord>,
    /// Citation numbers as the note shows them: a snippet keeps the number
    /// of its first citation, and each inline citation takes the next.
    cited: std::collections::HashMap<String, u64>,
    citations: u64,
}

impl Projection<'_> {
    fn number(&mut self, citation: &JsonValue) -> u64 {
        let snippet = citation["attrs"]["snippetId"]
            .as_str()
            .filter(|_| citation["attrs"]["source"] == "snippet");
        if let Some(number) = snippet.and_then(|id| self.cited.get(id)) {
            return *number;
        }
        self.citations += 1;
        if let Some(id) = snippet {
            self.cited.insert(id.to_owned(), self.citations);
        }
        self.citations
    }

    fn numbers_in(&mut self, node: &JsonValue, numbers: &mut Vec<u64>) {
        if node["type"] == "citation" {
            numbers.push(self.number(node));
        }
        if let Some(children) = node.get("content").and_then(JsonValue::as_array) {
            for child in children {
                self.numbers_in(child, numbers);
            }
        }
    }

    fn visit(&mut self, node: &JsonValue) {
        if node["type"] == "citation" {
            self.number(node);
            return;
        }
        if node["type"] == "paragraph" {
            let mut numbers = Vec::new();
            self.numbers_in(node, &mut numbers);
            let labels = labels(node.get("attrs").and_then(|attrs| attrs.get("labels")));
            let block_id = node["attrs"]["id"].as_str().unwrap_or_default();
            if labels.is_empty() || block_id.is_empty() {
                return;
            }
            let mut text = String::new();
            text_of(node, &mut text);
            // A paragraph of only citations or footnotes is still a passage;
            // only one with nothing in it is not.
            let holds_atoms = node
                .get("content")
                .and_then(JsonValue::as_array)
                .is_some_and(|children| children.iter().any(|child| child["type"] != "text"));
            if text.trim().is_empty() && !holds_atoms {
                return;
            }
            let (mut fragment, truncated) = bounded_fragment(node);
            // The page reads a passage's citations by the note's numbers.
            if !truncated && !numbers.is_empty() {
                fragment["citations"] = json!(numbers);
            }
            self.records.push(PassageRecord {
                item_id: self.item_id.to_owned(),
                block_id: block_id.to_owned(),
                revision: self.revision.to_owned(),
                note_title: self.note_title.to_owned(),
                labels,
                text: text.chars().take(MAX_PREVIEW_CHARS).collect(),
                fragment,
                truncated,
            });
            return;
        }
        if let Some(children) = node.get("content").and_then(JsonValue::as_array) {
            for child in children {
                self.visit(child);
            }
        }
    }
}

pub(crate) fn project(
    item_id: &str,
    revision: &str,
    note_title: &str,
    content: &JsonValue,
) -> Vec<PassageRecord> {
    let root = crate::domain::document::document_root(content);
    let mut projection = Projection {
        item_id,
        revision,
        note_title,
        records: Vec::new(),
        cited: std::collections::HashMap::new(),
        citations: 0,
    };
    projection.visit(root);
    projection.records
}
#[cfg(test)]
mod tests {
    use super::project;
    use serde_json::json;
    #[test]
    fn a_passage_carries_its_citations_numbered_as_the_note_numbers_them() {
        let cite = |source: &str, id: Option<&str>| json!({"type":"citation","attrs":{"source":source,"snippetId":id}});
        let content = json!({"document": {"type":"doc","content":[
            {"type":"heading","attrs":{"level":2},"content":[cite("snippet", Some("a"))]},
            {"type":"paragraph","attrs":{"id":"plain"},"content":[{"type":"text","text":"x"}, cite("inline", None)]},
            {"type":"paragraph","attrs":{"id":"marked","labels":["point"]},"content":[
                {"type":"text","text":"y"}, cite("inline", None), cite("snippet", Some("a")), cite("snippet", Some("b"))
            ]}
        ]}});
        let records = project("item", "rev", "Title", &content);
        assert_eq!(records[0].fragment["citations"], json!([3, 1, 4]));
    }
    #[test]
    fn projects_labelled_paragraphs_once_with_their_formatting() {
        let content = json!({"document": {"type":"doc","content":[
            {"type":"box","attrs":{"kind":"quote"},"content":[
                {"type":"paragraph","attrs":{"id":"block-1","labels":["source","point"]},"content":[
                    {"type":"text","text":"Hello "},
                    {"type":"text","text":"world","marks":[{"type":"strong"}]}
                ]}
            ]},
            {"type":"paragraph","attrs":{"id":"block-2"},"content":[{"type":"text","text":"Unlabelled"}]}
        ]}});
        let records = project("item", "revision", "Title", &content);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].labels, vec!["point", "source"]);
        assert_eq!(records[0].text, "Hello world");
        assert_eq!(
            records[0].fragment["content"][0]["content"][1]["marks"][0]["type"],
            "strong"
        );
    }

    #[test]
    fn a_labelled_paragraph_of_only_citations_is_a_passage_and_an_empty_one_is_not() {
        let content = json!({"document": {"type":"doc","content":[
            {"type":"paragraph","attrs":{"id":"block-1","labels":["review"]},"content":[
                {"type":"citation","attrs":{"source":"inline","paragraph":null,"snippetId":null}}
            ]},
            {"type":"paragraph","attrs":{"id":"block-2","labels":["review"]},"content":[
                {"type":"text","text":"  "}
            ]},
            {"type":"paragraph","attrs":{"id":"block-3","labels":["review"]}}
        ]}});
        let records = project("item", "revision", "Title", &content);
        assert_eq!(
            records
                .iter()
                .map(|record| record.block_id.as_str())
                .collect::<Vec<_>>(),
            vec!["block-1"]
        );
    }
}
