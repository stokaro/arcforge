//! The JSON documents a command writes for a script, and the status it
//! exits with (#57). docs/automation.md publishes them as a compatibility
//! contract.
//!
//! With `--json` every document is `{"data": …, "kind": …,
//! "schema_version": 1}`. A result goes to standard output; a failure is one
//! line on standard error with the exit status in `data.exit_code`, which is
//! also the status of the process.

use std::cell::Cell;
use std::ffi::OsString;
use std::io::{self, Write as _};

use serde::Serialize;
use serde_json::{Value, json};

use super::{Output, interrupt};

/// The version of the envelope and of the documents in it. A version only
/// gains members, kinds and values; removing or renaming one, or changing
/// what one means, takes a new version.
pub(crate) const SCHEMA_VERSION: u32 = 1;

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
            text: format!("arcforge-cli: serialization failed: {error}\n"),
        },
    }
}

/// A document of `kind` on one line, for standard error, where a script
/// reads one document per line.
pub(crate) fn json_line(kind: &str, data: impl Serialize) -> String {
    match serde_json::to_string(&Document::new(kind, data)) {
        Ok(text) => format!("{text}\n"),
        Err(error) => format!("arcforge-cli: serialization failed: {error}\n"),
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
/// command goes on: as a `note` document when JSON was asked for.
pub(crate) fn note(message: &str) {
    let text = if json_requested() {
        json_line("note", json!({"message": message}))
    } else {
        format!("arcforge-cli: {message}\n")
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

/// Remember for this thread whether `args`, a command and its arguments,
/// ask for JSON: `--json` before `--` (after it, an archive may have that
/// name), or `inventory` and `export-entry`, which write only JSON.
pub(crate) fn note_request(args: &[OsString]) {
    let implied = args
        .first()
        .is_some_and(|name| name == "inventory" || name == "export-entry");
    let asked = args
        .iter()
        .skip(1)
        .take_while(|argument| *argument != "--")
        .any(|argument| argument == "--json");
    JSON.set(implied || asked);
}

/// With JSON requested, a failure that a command reported as text, such as
/// invalid usage, becomes an error document, so standard error holds only
/// documents. `kind` is `usage` for exit status 2, `output` for 1 and
/// `failed` otherwise; `message` is the text without the program's name.
pub(crate) fn as_json(output: Output) -> Output {
    let failed = !matches!(output.code, 0 | super::post_actions::EXIT_CODE);
    if !json_requested() || !failed || output.text.is_empty() || output.text.starts_with('{') {
        return output;
    }
    let kind = match output.code {
        1 => "output",
        2 => "usage",
        _ => "failed",
    };
    let message = output
        .text
        .trim_end()
        .lines()
        .map(|line| line.strip_prefix("arcforge-cli: ").unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n");
    let message = message.strip_suffix(" See --help.").unwrap_or(&message);
    error_output(
        output.code,
        json!({"error": {"kind": kind, "message": message}}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_request(args: &[&str], test: impl FnOnce()) {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        note_request(&args);
        test();
        JSON.set(false);
    }

    #[test]
    fn every_document_carries_the_schema_version_in_sorted_order() {
        let output = tagged_json("list", json!({"a": 1}));
        let value: Value = serde_json::from_str(&output.text).unwrap();
        assert_eq!(
            value,
            json!({"data": {"a": 1}, "kind": "list", "schema_version": 1})
        );
        let output = json_output(json!({"kind": "delete", "data": {"changed": false}}));
        assert!(
            output.text.ends_with("\"schema_version\": 1\n}\n"),
            "{}",
            output.text
        );
        assert_eq!(
            json_line("note", json!({"message": "m"})),
            "{\"data\":{\"message\":\"m\"},\"kind\":\"note\",\"schema_version\":1}\n"
        );
    }

    #[test]
    fn an_error_document_is_one_line_with_its_exit_code() {
        let output = error_output(4, json!({"error": {"kind": "io"}, "outcome": "unchanged"}));
        assert_eq!(output.code, 4);
        assert_eq!(output.text.lines().count(), 1);
        let value: Value = serde_json::from_str(&output.text).unwrap();
        assert_eq!(value["kind"], "error");
        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["data"]["exit_code"], 4);
        assert_eq!(value["data"]["outcome"], "unchanged");
    }

    #[test]
    fn a_text_failure_becomes_a_document_only_when_json_was_asked_for() {
        let usage = || Output {
            code: 2,
            text: "arcforge-cli: unrecognized argument \"--x\". See --help.\n".into(),
        };
        with_request(&["list", "--json", "a.zip"], || {
            let output = as_json(usage());
            assert_eq!(output.code, 2);
            let value: Value = serde_json::from_str(&output.text).unwrap();
            assert_eq!(value["data"]["error"]["kind"], "usage");
            assert_eq!(
                value["data"]["error"]["message"],
                "unrecognized argument \"--x\"."
            );
            let success = as_json(Output {
                code: 0,
                text: "Listed.\n".into(),
            });
            assert_eq!(success.text, "Listed.\n");
        });
        with_request(&["list", "--", "--json"], || {
            assert_eq!(as_json(usage()).text, usage().text);
        });
        with_request(&["inventory", "a.zip"], || {
            assert!(as_json(usage()).text.starts_with('{'));
        });
        with_request(&["list", "a.zip"], || {
            assert_eq!(as_json(usage()).text, usage().text);
        });
    }
}
