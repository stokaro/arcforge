//! Reads `tests/fixtures/native-preview-corpus.json` (#99) for the tests of
//! the core and of both native preview hosts.

use std::path::PathBuf;

use serde_json::Value;

/// One archive of the corpus and what a preview of it must say.
pub struct Case {
    pub file: String,
    pub bytes: Vec<u8>,
    /// The state, the totals without hidden items, and every row in archive
    /// order, hidden ones included.
    pub preview: Value,
}

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn decode(hex: &str) -> Vec<u8> {
    assert!(hex.len().is_multiple_of(2));
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect()
}

/// The bytes in the case, or those of the hex fixture it names. In a fixture
/// of several files a line that names each comes before its bytes.
fn archive(case: &Value) -> Vec<u8> {
    let Some(fixture) = case["fixture"].as_str() else {
        let lines = case["bytes"].as_array().expect("bytes or a fixture");
        return decode(
            &lines
                .iter()
                .map(|line| line.as_str().unwrap())
                .collect::<String>(),
        );
    };
    let text = std::fs::read_to_string(fixtures().join(fixture)).unwrap();
    let mut lines = text.split_whitespace();
    if let Some(member) = case["member"].as_str() {
        assert!(
            lines.any(|line| line == member),
            "{fixture} has no {member}"
        );
    }
    let is_hex = |line: &&str| line.bytes().all(|byte| byte.is_ascii_hexdigit());
    decode(&lines.take_while(is_hex).collect::<String>())
}

pub fn cases(unpacker_free: bool) -> Vec<Case> {
    let text = std::fs::read_to_string(fixtures().join("native-preview-corpus.json")).unwrap();
    let corpus: Value = serde_json::from_str(&text).unwrap();
    let cases = corpus["cases"].as_array().unwrap();
    assert!(cases.len() >= 20, "{} cases", cases.len());
    cases
        .iter()
        .map(|case| Case {
            file: case["file"].as_str().unwrap().to_owned(),
            bytes: archive(case),
            preview: if unpacker_free {
                case.get("unpacker_free").unwrap_or(&case["preview"])
            } else {
                &case["preview"]
            }
            .clone(),
        })
        .collect()
}
