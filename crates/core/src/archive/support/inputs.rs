//! An evidence set's inputs as the tests and the conformance report see
//! them: each fixture's bytes, each named test's source and what defines
//! each named conformance case, reduced to one digest. CI records the
//! digest with the revision it ran (`support/evidence.json`); a different
//! digest now means the evidence is about other inputs and is stale.

use std::fs;
use std::path::Path;

use sha2::{Digest as _, Sha256};

use super::Evidence;

mod gates;

const MANIFEST: &str = "tests/fixtures/conformance-manifest.json";

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Text with Windows line endings reads as the same text: a checkout with
/// `core.autocrlf` must not make evidence stale.
fn normalized(bytes: Vec<u8>) -> Vec<u8> {
    match String::from_utf8(bytes) {
        Ok(text) => text.replace("\r\n", "\n").into_bytes(),
        Err(error) => error.into_bytes(),
    }
}

/// The source of the test `path::function`: its attributes, doc comment
/// and body. The function must be a `#[test]` that every target compiles
/// and runs, and the only function of that name in the file; a name in a
/// comment or a helper of that name does not count. See [`gates`].
pub(crate) fn test_source(root: &Path, test: &str) -> Result<String, String> {
    let (path, function) = test
        .rsplit_once("::")
        .ok_or_else(|| format!("{test}: not path::function"))?;
    gates::test_source(root, path, function).map_err(|problem| format!("{test}: {problem}"))
}

/// What defines the conformance case of a manifest entry: the entry, and
/// for a write that creates an archive also the shared `inputs` it
/// archives, which no entry repeats. `xtask` computes the same text to
/// check a report against the manifest (`CoreManifest` in
/// `xtask/src/release/conformance.rs`).
pub(crate) fn case_definition(manifest: &serde_json::Value, entry: &serde_json::Value) -> String {
    let mut text = serde_json::to_string(entry).unwrap();
    if entry["operation"] == "create" {
        text.push('\n');
        text += &serde_json::to_string(&manifest["inputs"]).unwrap();
    }
    text
}

/// The manifest entries `cases` name, by ID, with each case's definition.
pub(crate) fn case_entries(root: &Path, cases: &[&str]) -> Result<Vec<(String, String)>, String> {
    if cases.is_empty() {
        return Ok(Vec::new());
    }
    let text =
        fs::read_to_string(root.join(MANIFEST)).map_err(|error| format!("{MANIFEST}: {error}"))?;
    let manifest: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| format!("{MANIFEST}: {error}"))?;
    let entries: Vec<&serde_json::Value> = ["fixtures", "negative", "writes"]
        .iter()
        .filter_map(|section| manifest[section].as_array())
        .flatten()
        .collect();
    let mut found = std::collections::BTreeMap::new();
    for case in cases {
        let mut matched = false;
        for entry in &entries {
            let id = entry["id"].as_str().unwrap_or_default();
            // A fixture's cases are its ID and an operation; a prefix
            // ending in `/` names every entry under it.
            let named = id == *case
                || case.starts_with(&format!("{id}/"))
                || (case.ends_with('/') && id.starts_with(case));
            if named {
                matched = true;
                found.insert(id.to_owned(), case_definition(&manifest, entry));
            }
        }
        if !matched {
            return Err(format!("{case}: no conformance case of that name"));
        }
    }
    Ok(found.into_iter().collect())
}

/// The digest of everything `evidence` names, as it is in `root` now.
pub(crate) fn inputs_sha256(evidence: &Evidence, root: &Path) -> Result<String, String> {
    let mut lines = String::new();
    for fixture in evidence.fixtures {
        let bytes = fs::read(root.join(fixture)).map_err(|error| format!("{fixture}: {error}"))?;
        lines += &format!("fixture {fixture} {}\n", sha256(&normalized(bytes)));
    }
    for test in evidence.tests {
        let source = test_source(root, test)?;
        lines += &format!("test {test} {}\n", sha256(source.as_bytes()));
    }
    for (id, definition) in case_entries(root, evidence.cases)? {
        lines += &format!("case {id} {}\n", sha256(definition.as_bytes()));
    }
    Ok(sha256(lines.as_bytes()))
}

/// Every distinct evidence set the records name, in record order.
pub(crate) fn all_evidence() -> Vec<&'static Evidence> {
    let mut all: Vec<&'static Evidence> = Vec::new();
    let named = super::RECORDS
        .iter()
        .flat_map(|record| {
            record
                .operations
                .iter()
                .filter_map(|item| item.evidence)
                .chain(record.features.iter().filter_map(|item| item.evidence))
                .chain(record.codecs.iter().filter_map(|item| item.evidence))
        })
        .chain(super::PREVIEW_HOSTS.iter().filter_map(|host| host.evidence));
    for evidence in named {
        if !all.iter().any(|known| known.id == evidence.id) {
            all.push(evidence);
        }
    }
    all
}
