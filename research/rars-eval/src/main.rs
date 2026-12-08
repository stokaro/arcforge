//! Evidence for choosing rars as ArcForge's RAR provider (#81, #82).
//!
//! `fetch` downloads the third-party corpus, `reference` makes the RAR 7.23
//! archives, `expect` records what official UnRAR (and libarchive) give back,
//! `run` checks rars against all of it and `bench` measures it. `dict` and
//! `rev` are separate, heavier checks (#405): a RAR 7 dictionary over 4 GiB
//! and recovery volumes.

mod adapter;
mod bench;
mod corpus;
mod dict;
mod faults;
mod names;
mod read;
mod repair;
mod revs;
mod rewrite;
mod source;
mod util;
mod write;

/// ArcForge's RAR 5 levels, the table `crates/core` hands rars (#629), so
/// the harness measures what ArcForge writes.
#[allow(dead_code)]
#[path = "../../../crates/core/src/archive/rar/levels.rs"]
mod levels;

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::util::{Entry, Result, Tool};

/// What one reader gave back for one archive.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub entries: BTreeMap<String, Entry>,
}

/// How rars compares with the reference reader on one archive.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    /// Both read it and gave back the same tree, or both refused it.
    Agree,
    /// Both read it, with different results.
    Differ,
    /// The reference read it; rars refused it.
    RarsFails,
    /// The reference refused it; rars read it.
    RarsReads,
}

pub fn compare(rars: &Outcome, reference: &Outcome) -> (Verdict, Vec<String>) {
    match (rars.ok, reference.ok) {
        (false, false) => (Verdict::Agree, Vec::new()),
        (false, true) => (Verdict::RarsFails, rars.error.iter().cloned().collect()),
        (true, false) => (
            Verdict::RarsReads,
            reference.error.iter().cloned().collect(),
        ),
        (true, true) => {
            let mut notes = Vec::new();
            for (name, entry) in &reference.entries {
                match rars.entries.get(name) {
                    None => notes.push(format!("missing {name}")),
                    Some(found) if found != entry => {
                        notes.push(format!("{name}: {found:?} instead of {entry:?}"))
                    }
                    Some(_) => {}
                }
            }
            for name in rars.entries.keys() {
                if !reference.entries.contains_key(name) {
                    notes.push(format!("extra {name}"));
                }
            }
            if notes.is_empty() {
                (Verdict::Agree, notes)
            } else {
                (Verdict::Differ, notes)
            }
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Expected {
    pub unrar: String,
    pub bsdtar: String,
    pub cases: BTreeMap<String, ExpectedCase>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ExpectedCase {
    pub unrar: Outcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bsdtar: Option<Outcome>,
}

pub fn expected_path() -> PathBuf {
    corpus::root().join("corpus/expected.json")
}

/// External tools, from `RAR`, `UNRAR`, `BSDTAR` and `SEVENZIP` or `PATH`.
pub struct Tools {
    pub rar: Option<Tool>,
    pub unrar: Option<Tool>,
    pub bsdtar: Option<Tool>,
    pub sevenzip: Option<Tool>,
}

impl Tools {
    pub fn find() -> Self {
        Self {
            rar: Tool::find("rar", "RAR", &["rar"]),
            unrar: Tool::find("unrar", "UNRAR", &["unrar"]),
            bsdtar: Tool::find("bsdtar", "BSDTAR", &["bsdtar"]),
            // A 7-Zip build without the RAR codecs lists RAR archives but
            // cannot unpack them; it is no reference then.
            sevenzip: Tool::find("7z", "SEVENZIP", &["7z", "7zz"]).filter(|tool| {
                std::process::Command::new(&tool.path)
                    .arg("i")
                    .output()
                    .is_ok_and(|output| {
                        String::from_utf8_lossy(&output.stdout).lines().any(|line| {
                            line.split_whitespace().last() == Some("Rar5") && line.contains("40305")
                        })
                    })
            }),
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("fetch") => corpus::fetch(args.iter().any(|arg| arg == "--update")),
        Some("reference") => reference(),
        Some("expect") => expect(),
        Some("run") => run(&args[1..]),
        Some("bench") => {
            let out = corpus::root().join("target/report");
            std::fs::create_dir_all(&out)
                .map_err(Into::into)
                .and_then(|_| bench::run(&Tools::find(), &out))
        }
        Some("bench-op") => bench::op(&args[1..]),
        Some("dict") => dict::run(&Tools::find(), &args[1..]),
        Some("rev") => revs::run(&Tools::find(), &args[1..]),
        _ => Err("usage: rars-eval fetch [--update] | reference | expect | run [--out DIR] | bench | dict [--out DIR] [--keep] | rev [--out DIR]".into()),
    };
    if let Err(error) = result {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

fn reference() -> Result<()> {
    let tools = Tools::find();
    let rar = tools.rar.ok_or("official RAR not found; set RAR")?;
    corpus::make_reference(&rar)
}

/// Record what official UnRAR and libarchive give back for every case.
fn expect() -> Result<()> {
    let tools = Tools::find();
    let unrar = tools.unrar.ok_or("official UnRAR not found; set UNRAR")?;
    let manifest = corpus::load()?;
    let work = corpus::root().join("target/expect");
    let mut expected = Expected {
        unrar: unrar.version.clone(),
        bsdtar: tools
            .bsdtar
            .as_ref()
            .map_or("absent".into(), |tool| tool.version.clone()),
        cases: BTreeMap::new(),
    };
    for case in &manifest.cases {
        let unrar_outcome = corpus::unrar_outcome(&unrar, case, &work.join("unrar"))?;
        let bsdtar_outcome = match &tools.bsdtar {
            Some(bsdtar) if case.files.len() == 1 && case.password.is_none() => {
                Some(corpus::bsdtar_outcome(bsdtar, case, &work.join("bsdtar"))?)
            }
            _ => None,
        };
        eprintln!(
            "{:<48} unrar {:<5} bsdtar {}",
            case.id,
            unrar_outcome.ok,
            bsdtar_outcome
                .as_ref()
                .map_or("-".into(), |outcome| outcome.ok.to_string())
        );
        expected.cases.insert(
            case.id.clone(),
            ExpectedCase {
                unrar: unrar_outcome,
                bsdtar: bsdtar_outcome,
            },
        );
    }
    corpus::write_json(&expected_path(), &expected)
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a String> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|at| args.get(at + 1))
}

/// Read a case on its own thread, so a reader that never returns is
/// reported instead of stopping the run.
fn rars_outcome_bounded(case: &corpus::Case) -> Outcome {
    let (sender, receiver) = std::sync::mpsc::channel();
    let owned = case.clone();
    let spawned = std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || {
            let _ = sender.send(read::rars_outcome(&owned));
        });
    let timed_out = Outcome {
        ok: false,
        error: Some("rars did not return within 120 s".into()),
        entries: BTreeMap::new(),
    };
    match spawned {
        Ok(_) => receiver
            .recv_timeout(std::time::Duration::from_secs(120))
            .unwrap_or(timed_out),
        Err(_) => timed_out,
    }
}

/// `run [--out DIR] [--only SECTION] [--check SUMMARY] [--save SUMMARY]
/// [--require-names READERS]`
///
/// `--require-names 7z,bsdtar` fails the run unless those readers give back
/// the names outside ASCII of every format with a Unicode name field; see
/// [`names::unmet`].
fn run(args: &[String]) -> Result<()> {
    let out = flag(args, "--out")
        .map(PathBuf::from)
        .unwrap_or_else(|| corpus::root().join("target/report"));
    // Tools run in other working directories.
    let out = std::path::absolute(out)?;
    util::fresh_dir(&out)?;
    let tools = Tools::find();
    let mut summary: BTreeMap<String, String> = BTreeMap::new();
    let only = flag(args, "--only");
    let wanted = |section: &str| only.is_none_or(|only| only == section);
    let manifest = corpus::load()?;
    let expected: Expected = if wanted("read") {
        serde_json::from_slice(&std::fs::read(expected_path())?)?
    } else {
        Expected::default()
    };
    let mut rows = Vec::new();
    for case in manifest.cases.iter().filter(|_| wanted("read")) {
        let outcome = rars_outcome_bounded(case);
        let reference = &expected
            .cases
            .get(&case.id)
            .ok_or_else(|| format!("{}: no expected result; run expect", case.id))?
            .unrar;
        let (verdict, notes) = compare(&outcome, reference);
        println!(
            "{:<48} {:<10} {}",
            case.id,
            format!("{verdict:?}"),
            notes.first().map_or("", String::as_str)
        );
        summary.insert(format!("read/{}", case.id), label(&verdict));
        rows.push(serde_json::json!({
            "case": case.id,
            "source": case.source,
            "features": case.features,
            "encoder": case.encoder,
            "verdict": verdict,
            "rars_ok": outcome.ok,
            "rars_error": outcome.error,
            "unrar_ok": reference.ok,
            "unrar_error": reference.error,
            "notes": notes,
        }));
    }
    corpus::write_json(&out.join("read.json"), &rows)?;

    let rows = if wanted("write") {
        write::run(&tools, &out)?
    } else {
        Vec::new()
    };
    for row in &rows {
        summary.insert(format!("write/{}/written", row.id), row.written.to_string());
        if let Some(listed) = &row.listed_as {
            summary.insert(format!("write/{}/listed", row.id), listed.clone());
        }
        if let Some(matches) = row.comment_matches {
            summary.insert(format!("write/{}/comment", row.id), matches.to_string());
        }
        if let Some(details) = &row.details {
            summary.insert(format!("write/{}/details", row.id), details.clone());
        }
        if !row.services.is_empty() {
            summary.insert(format!("write/{}/services", row.id), row.services.join(" "));
        }
        for (reader, result) in &row.readers {
            // Here the comparison is with the source tree, not with UnRAR.
            let mut value = match result.verdict {
                Verdict::Agree => "agree",
                Verdict::Differ => "differ",
                Verdict::RarsFails | Verdict::RarsReads => "reader-fails",
            }
            .to_string();
            if !result.time_mismatches.is_empty() {
                value.push_str(" (times differ)");
            }
            summary.insert(format!("write/{}/{reader}", row.id), value);
        }
    }
    corpus::write_json(&out.join("write.json"), &rows)?;

    let rows = if wanted("names") {
        names::run(&tools, &out)?
    } else {
        Vec::new()
    };
    for row in &rows {
        summary.insert(
            format!("names/{}/non-ascii-legacy-names", row.id),
            row.non_ascii_legacy_names.len().to_string(),
        );
        for (reader, result) in &row.readers {
            summary.insert(format!("names/{}/{reader}", row.id), result.result.into());
        }
    }
    corpus::write_json(&out.join("names.json"), &rows)?;
    let unmet_names = flag(args, "--require-names")
        .map(|readers| names::unmet(&rows, readers))
        .unwrap_or_default();

    let rows = if wanted("repair") {
        repair::run(&tools, &out)?
    } else {
        Vec::new()
    };
    for row in &rows {
        summary.insert(
            format!("repair/{}/{}", row.id, row.repaired_by),
            pass(row.pass),
        );
    }
    corpus::write_json(&out.join("repair.json"), &rows)?;

    let rows = if wanted("rewrite") {
        rewrite::run(&tools, &out)?
    } else {
        Vec::new()
    };
    for row in &rows {
        summary.insert(format!("rewrite/{}", row.id), pass(row.pass));
    }
    corpus::write_json(&out.join("rewrite.json"), &rows)?;

    let rows = if wanted("faults") {
        faults::run(&out)?
    } else {
        Vec::new()
    };
    for row in &rows {
        println!("{:<32} {:<5} {}", row.id, pass(row.pass), row.observed);
        summary.insert(format!("fault/{}", row.id), pass(row.pass));
    }
    corpus::write_json(&out.join("faults.json"), &rows)?;

    let rows = if wanted("adapter") {
        adapter::run(&out)?
    } else {
        Vec::new()
    };
    for row in &rows {
        summary.insert(
            format!("adapter/{}/bytes-match", row.archive),
            row.bytes_match.to_string(),
        );
        summary.insert(
            format!("adapter/{}/last-member-reads-under-a-tenth", row.archive),
            (row.last_member_read * 10 < row.archive_bytes).to_string(),
        );
    }
    corpus::write_json(&out.join("adapter.json"), &rows)?;

    let environment = serde_json::json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "rars": "0.13.3+arcforge, the arcforge branch of stokaro/rars at the pinned commit",
        "tools": [&tools.rar, &tools.unrar, &tools.bsdtar, &tools.sevenzip],
    });
    corpus::write_json(&out.join("environment.json"), &environment)?;
    corpus::write_json(&out.join("summary.json"), &summary)?;
    if let Some(path) = flag(args, "--save") {
        corpus::write_json(std::path::Path::new(path), &summary)?;
    }
    if let Some(path) = flag(args, "--check") {
        let recorded: BTreeMap<String, String> = serde_json::from_slice(&std::fs::read(path)?)?;
        let differences: Vec<String> = recorded
            .iter()
            .filter_map(|(key, want)| {
                let got = summary.get(key)?;
                (got != want).then(|| format!("{key}: {got} (recorded: {want})"))
            })
            .collect();
        let compared = recorded
            .keys()
            .filter(|key| summary.contains_key(*key))
            .count();
        println!("checked {compared} recorded results");
        if !differences.is_empty() {
            return Err(format!("results differ from {path}:\n{}", differences.join("\n")).into());
        }
    }
    if !unmet_names.is_empty() {
        return Err(format!(
            "names outside ASCII not given back:\n{}",
            unmet_names.join("\n")
        )
        .into());
    }
    Ok(())
}

fn label(verdict: &Verdict) -> String {
    serde_json::to_value(verdict)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn pass(pass: bool) -> String {
    if pass { "pass" } else { "fail" }.into()
}
