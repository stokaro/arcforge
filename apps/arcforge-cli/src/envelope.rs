//! The JSON documents a command writes for a script, and the status it
//! exits with (#57). docs/automation.md publishes them as a compatibility
//! contract.
//!
//! With `--json` every document is `{"data": …, "kind": …,
//! "schema_version": 2}`. A result goes to standard output; a failure is one
//! line on standard error with the exit status in `data.exit_code`, which is
//! also the status of the process.

use std::cell::Cell;
use std::io::{self, Write as _};

use arcforge_core::archive::escape_display;
use serde::Serialize;
use serde_json::{Value, json};

use super::cli::style;
use super::{Output, interrupt};

/// The version of the envelope and of the documents in it. A version only
/// gains members, kinds and values; removing or renaming one, or changing
/// what one means, takes a new version.
pub(crate) const SCHEMA_VERSION: u32 = 2;

/// One JSON document, members in the sorted order `json!` gives them.
#[derive(Serialize)]
pub(crate) struct Document<'a, T> {
    pub(crate) data: T,
    pub(crate) kind: &'a str,
    pub(crate) schema_version: u32,
}

impl<'a, T> Document<'a, T> {
    pub(crate) const fn new(kind: &'a str, data: T) -> Self {
        Self {
            data,
            kind,
            schema_version: SCHEMA_VERSION,
        }
    }
}

/// A result document for standard output, written from `data` directly: a
/// `json!` document would first copy a large report, such as a review of a
/// million entries, into a tree several times its size.
pub(crate) fn tagged_json(kind: &str, data: impl Serialize) -> Output {
    pretty(&Document::new(kind, data))
}

/// `document`, a `{"kind": …, "data": …}` object built as a value, with its
/// version, for standard output.
pub(crate) fn json_output(mut document: Value) -> Output {
    if let Some(members) = document.as_object_mut() {
        members.insert("schema_version".into(), SCHEMA_VERSION.into());
    }
    pretty(&document)
}

fn pretty(document: &impl Serialize) -> Output {
    match serde_json::to_string_pretty(document) {
        Ok(mut text) => {
            text.push('\n');
            Output { code: 0, text }
        }
        Err(error) => Output {
            code: 1,
            text: format!("error: serialization failed: {error}\n"),
        },
    }
}

/// A document of `kind` on one line, for standard error, where a script
/// reads one document per line.
pub(crate) fn json_line(kind: &str, data: impl Serialize) -> String {
    match serde_json::to_string(&Document::new(kind, data)) {
        Ok(text) => format!("{text}\n"),
        Err(error) => format!("error: serialization failed: {error}\n"),
    }
}

/// A failure: `{"kind": "error", "data": DATA}` on one line, where `data`
/// holds `error` and what else the failure reports, and gains `exit_code`.
/// After a signal the process ends by it, so that is the status reported.
pub(crate) fn error_output(code: u8, mut data: Value) -> Output {
    let code = interrupt::exit_status(code);
    match data.as_object_mut() {
        Some(members) => {
            members.insert("exit_code".into(), code.into());
        }
        None => data = json!({"error": data, "exit_code": code}),
    }
    Output {
        code,
        text: json_line("error", data),
    }
}

/// Tell the user `message`, a sentence, on standard error while the
/// command goes on: as a `note` document when JSON was asked for. With
/// `--quiet` a person is not told; a script that asked for JSON still is.
pub(crate) fn note(message: &str) {
    let text = if json_requested() {
        json_line("note", json!({"message": message}))
    } else if style::quiet() {
        return;
    } else {
        format!("note: {message}\n")
    };
    let _ = io::stderr().lock().write_all(text.as_bytes());
}

/// Warn the user on standard error before the command goes on. With JSON it
/// is a `note` document like that of [`note`]. `--quiet` does not hide it.
pub(crate) fn warn(message: &str) {
    let text = if json_requested() {
        json_line("note", json!({"message": message}))
    } else {
        format!("Warning: {}\n", escape_display(message))
    };
    let _ = io::stderr().lock().write_all(text.as_bytes());
}

thread_local! {
    /// Whether the command running on this thread was asked for JSON.
    static JSON: Cell<bool> = const { Cell::new(false) };
}

/// Whether the command running on this thread was asked for JSON: with
/// `--json` among its options, or as a command that writes nothing else.
pub(crate) fn json_requested() -> bool {
    JSON.get()
}

/// Remember for this thread whether the command was asked for JSON.
pub(crate) fn set_json(json: bool) {
    JSON.set(json);
}

/// With JSON requested, a failure that a command reported as text, such as
/// invalid usage, becomes an error document, so standard error holds only
/// documents. `kind` is `output` for exit status 1 and `failed` otherwise;
/// `message` is the text without `error: `. A usage error is a document
/// already.
pub(crate) fn as_json(output: Output) -> Output {
    let failed = !matches!(output.code, 0 | super::post_actions::EXIT_CODE);
    if !json_requested() || !failed || output.text.is_empty() || output.text.starts_with('{') {
        return output;
    }
    let kind = match output.code {
        1 => "output",
        _ => "failed",
    };
    let message = output
        .text
        .trim_end()
        .lines()
        .map(|line| line.strip_prefix("error: ").unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n");
    error_output(
        output.code,
        json!({"error": {"kind": kind, "message": message}}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_json(json: bool, test: impl FnOnce()) {
        set_json(json);
        test();
        set_json(false);
    }

    #[test]
    fn every_document_carries_the_schema_version_in_sorted_order() {
        let output = tagged_json("list", json!({"a": 1}));
        let value: Value = serde_json::from_str(&output.text).unwrap();
        assert_eq!(
            value,
            json!({"data": {"a": 1}, "kind": "list", "schema_version": 2})
        );
        let output = json_output(json!({"kind": "delete", "data": {"changed": false}}));
        assert!(
            output.text.ends_with("\"schema_version\": 2\n}\n"),
            "{}",
            output.text
        );
        assert_eq!(
            json_line("note", json!({"message": "m"})),
            "{\"data\":{\"message\":\"m\"},\"kind\":\"note\",\"schema_version\":2}\n"
        );
    }

    #[test]
    fn an_error_document_is_one_line_with_its_exit_code() {
        let output = error_output(4, json!({"error": {"kind": "io"}, "outcome": "unchanged"}));
        assert_eq!(output.code, 4);
        assert_eq!(output.text.lines().count(), 1);
        let value: Value = serde_json::from_str(&output.text).unwrap();
        assert_eq!(value["kind"], "error");
        assert_eq!(value["schema_version"], 2);
        assert_eq!(value["data"]["exit_code"], 4);
        assert_eq!(value["data"]["outcome"], "unchanged");
    }

    #[test]
    fn a_text_failure_becomes_a_document_only_when_json_was_asked_for() {
        let failure = || Output {
            code: 4,
            text: "error: the volume is damaged\n".into(),
        };
        with_json(true, || {
            let output = as_json(failure());
            assert_eq!(output.code, 4);
            let value: Value = serde_json::from_str(&output.text).unwrap();
            assert_eq!(value["data"]["error"]["kind"], "failed");
            assert_eq!(value["data"]["error"]["message"], "the volume is damaged");
            let success = as_json(Output {
                code: 0,
                text: "Listed.\n".into(),
            });
            assert_eq!(success.text, "Listed.\n");
        });
        with_json(false, || {
            assert_eq!(as_json(failure()).text, failure().text);
        });
    }
}
