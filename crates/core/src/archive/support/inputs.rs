//! An evidence set's inputs as the tests and the conformance report see
//! them: each fixture's bytes, each named test's source and each named
//! conformance case's manifest entry, reduced to one digest. CI records the
//! digest with the revision it ran (`support/evidence.json`); a different
//! digest now means the evidence is about other inputs and is stale.

use std::fs;
use std::path::Path;

use sha2::{Digest as _, Sha256};

use super::Evidence;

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

/// The source of the test `path::function`: its attributes and body. The
/// function must be a `#[test]` that is not ignored or compiled only on
/// some systems, and the only function of that name in the file; a name in
/// a comment or a helper of that name does not count.
pub(crate) fn test_source(root: &Path, test: &str) -> Result<String, String> {
    let (path, function) = test
        .rsplit_once("::")
        .ok_or_else(|| format!("{test}: not path::function"))?;
    let text = fs::read_to_string(root.join(path)).map_err(|error| format!("{path}: {error}"))?;
    let lines: Vec<&str> = text.lines().collect();
    let signature = |line: &str| {
        let line = line.trim_start();
        let line = line.strip_prefix("pub(crate) ").unwrap_or(line);
        let line = line.strip_prefix("pub ").unwrap_or(line);
        line.strip_prefix("fn ")
            .and_then(|rest| rest.strip_prefix(function))
            .is_some_and(|rest| rest.starts_with('(') || rest.starts_with('<'))
    };
    let found: Vec<usize> = (0..lines.len())
        .filter(|&at| signature(lines[at]))
        .collect();
    let [at] = found[..] else {
        return Err(format!("{test}: {} functions of that name", found.len()));
    };
    let mut start = at;
    while start > 0 {
        let above = lines[start - 1].trim_start();
        if above.starts_with("#[") || above.starts_with("///") {
            start -= 1;
        } else {
            break;
        }
    }
    let attributes: Vec<&str> = lines[start..at]
        .iter()
        .map(|line| line.trim())
        .filter(|line| line.starts_with("#["))
        .collect();
    if !attributes.contains(&"#[test]") {
        return Err(format!("{test}: not a #[test] function"));
    }
    if let Some(attribute) = attributes
        .iter()
        .find(|attribute| attribute.starts_with("#[ignore") || attribute.starts_with("#[cfg"))
    {
        return Err(format!(
            "{test}: {attribute} keeps it from running on every target"
        ));
    }
    // rustfmt closes a function at its own indentation.
    let indent = &lines[at][..lines[at].len() - lines[at].trim_start().len()];
    let closing = format!("{indent}}}");
    let end = (at..lines.len())
        .find(|&line| lines[line] == closing || (line == at && lines[at].trim_end().ends_with('}')))
        .ok_or_else(|| format!("{test}: no end of the function"))?;
    Ok(lines[start..=end].join("\n"))
}

/// The manifest entries `cases` name, by ID, with each entry's JSON.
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
                found.insert(id.to_owned(), serde_json::to_string(entry).unwrap());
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
    for (id, entry) in case_entries(root, evidence.cases)? {
        lines += &format!("case {id} {}\n", sha256(entry.as_bytes()));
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
