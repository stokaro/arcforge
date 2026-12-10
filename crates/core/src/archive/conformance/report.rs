//! The harness report: one JSON document per run, written when
//! `ARCFORGE_CONFORMANCE_REPORT` names a file. Its case objects carry the
//! same fields as the packaged evidence `xtask verify-package` writes, so
//! one reader handles both. `docs/conformance.md` gives the schema.

use std::process::Command;

use serde::Serialize;

use super::manifest::{MANIFEST_PATH, manifest_text, sha256};

pub(super) const REPORT_SCHEMA: &str = "arcforge.conformance-report";
pub(super) const REPORT_VERSION: u32 = 1;
pub(super) const REPORT_VARIABLE: &str = "ARCFORGE_CONFORMANCE_REPORT";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Outcome {
    Passed,
    Failed,
}

/// What an independent reader made of a written archive.
#[derive(Clone, Debug, Serialize)]
pub(super) struct ReaderOutcome {
    pub name: String,
    pub version: String,
    /// `passed`, `failed`, `unavailable` or `deferred`.
    pub outcome: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Case {
    /// `<format>/<label>/<operation>`, or `/<category>` for a negative case.
    pub id: String,
    pub provider: String,
    pub format: String,
    /// The support operation, as the records name it.
    pub operation: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// `path#member` of the reference input, or `None` for a write from
    /// the manifest's inputs.
    pub fixture: Option<String>,
    pub input_sha256: Option<String>,
    pub creator: Option<String>,
    /// `raw` or `transformed` for an extraction checked both ways.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assertion: Option<&'static str>,
    /// SHA-256 of the manifest entry the case ran, so a report shows when
    /// the expectation changed.
    pub case_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub independent_reader: Option<ReaderOutcome>,
    pub outcome: Outcome,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
}

#[derive(Debug, Serialize)]
struct Source {
    /// `GITHUB_SHA`, or the checkout's `HEAD`.
    revision: Option<String>,
    /// Uncommitted changes to tracked files, when `git` could tell.
    dirty: Option<bool>,
}

#[derive(Debug, Serialize)]
struct Report<'a> {
    schema: &'static str,
    version: u32,
    manifest: &'static str,
    manifest_sha256: String,
    source: Source,
    target: Option<&'static str>,
    os: &'static str,
    arch: &'static str,
    passed: usize,
    failed: usize,
    cases: &'a [Case],
}

/// The release target this test binary was built for, or `None`.
pub(super) fn target() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Some("aarch64-unknown-linux-gnu"),
        ("windows", "x86_64") => Some("x86_64-pc-windows-msvc"),
        ("windows", "aarch64") => Some("aarch64-pc-windows-msvc"),
        ("macos", "x86_64") => Some("x86_64-apple-darwin"),
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        _ => None,
    }
}

fn git(arguments: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(super::manifest::repository())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn source() -> Source {
    let revision = std::env::var("GITHUB_SHA")
        .ok()
        .or_else(|| git(&["rev-parse", "HEAD"]));
    let dirty =
        git(&["status", "--porcelain", "--untracked-files=no"]).map(|status| !status.is_empty());
    Source { revision, dirty }
}

/// Write the report when the variable names a file. Returns the path.
pub(super) fn write(cases: &[Case]) -> Option<std::path::PathBuf> {
    let path = std::path::PathBuf::from(std::env::var_os(REPORT_VARIABLE)?);
    write_to(&path, cases);
    Some(path)
}

pub(super) fn write_to(path: &std::path::Path, cases: &[Case]) {
    let report = Report {
        schema: REPORT_SCHEMA,
        version: REPORT_VERSION,
        manifest: MANIFEST_PATH,
        manifest_sha256: sha256(manifest_text().replace("\r\n", "\n").as_bytes()),
        source: source(),
        target: target(),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        passed: cases
            .iter()
            .filter(|case| case.outcome == Outcome::Passed)
            .count(),
        failed: cases
            .iter()
            .filter(|case| case.outcome == Outcome::Failed)
            .count(),
        cases,
    };
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, serde_json::to_vec_pretty(&report).unwrap())
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
}
