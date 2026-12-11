//! The harness report: one JSON document per run, written when
//! `ARCFORGE_CONFORMANCE_REPORT` names a file. Its case objects carry the
//! same fields as the packaged evidence `xtask verify-package` writes, so
//! one reader handles both. `docs/conformance.md` gives the schema.

use std::process::Command;

use serde::Serialize;

use super::manifest::{MANIFEST_PATH, Manifest, manifest_text, sha256};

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
    /// `passed`, `failed` or `unavailable`.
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
    /// The checkout's `HEAD`, or `GITHUB_SHA` without `git`.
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
    /// `rosetta-2` when an x86_64 macOS build ran on Apple silicon, as in
    /// CI: the target's code ran, its hardware did not.
    #[serde(skip_serializing_if = "Option::is_none")]
    translation: Option<&'static str>,
    passed: usize,
    failed: usize,
    /// Set by a run that records evidence (`ARCFORGE_RECORDING_EVIDENCE`).
    recording: bool,
    /// The digest of each evidence set's inputs in this checkout, which
    /// `scripts/update_support_evidence.py` records with the revision.
    evidence: Vec<EvidenceDigest>,
    cases: &'a [Case],
}

#[derive(Debug, Serialize)]
struct EvidenceDigest {
    id: &'static str,
    inputs_sha256: String,
    /// The IDs of the report's cases that the set names. A set is recorded
    /// only when each of them is in `cases` and passed.
    cases: Vec<String>,
}

fn evidence(cases: &[Case]) -> Vec<EvidenceDigest> {
    let root = super::manifest::repository();
    crate::archive::support::inputs::all_evidence()
        .into_iter()
        .map(|evidence| EvidenceDigest {
            id: evidence.id,
            inputs_sha256: crate::archive::support::inputs::inputs_sha256(evidence, &root)
                .unwrap_or_else(|problem| panic!("evidence {}: {problem}", evidence.id)),
            cases: cases
                .iter()
                .filter(|case| evidence.cases.iter().any(|named| names(named, &case.id)))
                .map(|case| case.id.clone())
                .collect(),
        })
        .collect()
}

/// The evidence sets' case names that no case of a full run has.
pub(super) fn evidence_without_cases(cases: &[Case]) -> Vec<String> {
    crate::archive::support::inputs::all_evidence()
        .into_iter()
        .flat_map(|evidence| evidence.cases.iter().map(move |named| (evidence.id, named)))
        .filter(|(_, named)| !cases.iter().any(|case| names(named, &case.id)))
        .map(|(id, named)| format!("evidence {id} names {named}, which is no case of this run"))
        .collect()
}

/// Whether an evidence set's case name, an ID or a prefix that ends in
/// `/`, names the case `id`.
fn names(named: &str, id: &str) -> bool {
    id == named || (named.ends_with('/') && id.starts_with(named))
}

/// How this binary runs: `rosetta-2` for an x86_64 build on Apple silicon,
/// `None` on its own hardware.
pub(super) fn translation() -> Option<&'static str> {
    if target() != Some("x86_64-apple-darwin") {
        return None;
    }
    let output = Command::new("/usr/sbin/sysctl")
        .args(["-n", "hw.optional.arm64"])
        .output()
        .ok()?;
    (output.stdout.trim_ascii() == b"1").then_some("rosetta-2")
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
    // HEAD is what was built; GITHUB_SHA names a merge commit for a pull
    // request, or the workflow's commit when a job checks out another.
    let revision = git(&["rev-parse", "HEAD"]).or_else(|| std::env::var("GITHUB_SHA").ok());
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

/// Every write that no independent reader has passed on `target`, and every
/// exception that is no longer needed there. `verify-release` refuses a
/// report with either, so a CI run that writes one fails at once.
pub(super) fn unread_writes(
    manifest: &Manifest,
    cases: &[Case],
    target: Option<&str>,
) -> Vec<String> {
    cases
        .iter()
        .filter(|case| ["create", "rewrite"].contains(&case.operation.as_str()))
        .filter_map(|case| {
            let excepted = manifest
                .reader_exceptions
                .iter()
                .any(|item| item.format == case.format && Some(item.target.as_str()) == target);
            let (outcome, reason) = case
                .independent_reader
                .as_ref()
                .map_or(("missing", ""), |reader| (reader.outcome, &*reader.reason));
            match (outcome, excepted) {
                ("passed", false) | ("unavailable", true) => None,
                ("passed", true) => Some(format!(
                    "{}: an independent reader passed, so remove its exception from the manifest",
                    case.id
                )),
                _ => Some(format!(
                    "{}: the independent reader is {outcome}: {reason}",
                    case.id
                )),
            }
        })
        .collect()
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
        translation: translation(),
        passed: cases
            .iter()
            .filter(|case| case.outcome == Outcome::Passed)
            .count(),
        failed: cases
            .iter()
            .filter(|case| case.outcome == Outcome::Failed)
            .count(),
        recording: std::env::var_os("ARCFORGE_RECORDING_EVIDENCE").is_some(),
        evidence: evidence(cases),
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
