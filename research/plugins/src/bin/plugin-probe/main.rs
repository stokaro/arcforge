//! Runs providers and reports what happened as JSON.
//!
//! `conformance MANIFEST FIXTURE` runs an installed provider on every system
//! against a fixture. `manifest PROGRAM` writes the toy provider's manifest
//! for this system, and `fixture` this research's fixture. `windows
//! WORKER MODULE [OTHER-MODULE]` runs the WCX module through the worker, with
//! each of its switches, and compares what happened with what must happen.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use arcforge_plugins_research::host::{Fault, Limits, Outcome, Session, Sink, State};
use arcforge_plugins_research::manifest::{Expected, PROVIDER_SCHEMA, ProviderManifest, digest};
use arcforge_plugins_research::message::{Entry, NameEncoding, PROTOCOL, RawName};
use arcforge_plugins_research::process::{ProcessLink, Rules};
use arcforge_plugins_research::toy::{FORMAT_ID, MAGIC, PROVIDER_ID, Writer};
use arcforge_plugins_research::{from_hex, to_hex};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let report = match arguments.as_slice() {
        ["conformance", manifest, fixture] => conformance(manifest.as_ref(), fixture.as_ref()),
        ["manifest", program] => manifest(program.as_ref()),
        ["fixture"] => Ok((true, json!(fixture()))),
        #[cfg(windows)]
        ["windows", worker, module, others @ ..] => {
            windows::run(worker.as_ref(), module.as_ref(), others)
        }
        _ => Err("usage: plugin-probe conformance MANIFEST FIXTURE | manifest PROGRAM | fixture | windows WORKER MODULE [OTHER-MODULE]".into()),
    };
    match report {
        Ok((passed, report)) => {
            println!("{report:#}");
            ExitCode::from(u8::from(!passed))
        }
        Err(error) => {
            eprintln!("plugin-probe: {error}");
            ExitCode::from(2)
        }
    }
}

/// Keeps each entry's data apart by its ID, as the product's placement does.
#[derive(Default)]
struct Kept(BTreeMap<u64, Vec<u8>>);

impl Sink for Kept {
    fn write(&mut self, entry: &Entry, bytes: &[u8]) -> std::io::Result<()> {
        self.0.entry(entry.id).or_default().extend_from_slice(bytes);
        Ok(())
    }
}

/// One archive and what a provider must say about it.
#[derive(Deserialize, Serialize)]
struct Fixture {
    schema: String,
    version: u32,
    format: String,
    extension: String,
    cases: Vec<Case>,
}

#[derive(Deserialize, Serialize)]
struct Case {
    name: String,
    archive_hex: String,
    /// The listing, or nothing when the archive must not open.
    entries: Option<Vec<Listed>>,
    /// The error class when it must not.
    error: Option<String>,
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
struct Listed {
    kind: String,
    name: RawName,
    bytes: Option<u64>,
    /// `verified`, `unverified`, or the class of the entry's own error.
    state: String,
    /// Of the data, unless the entry failed: what came before an error is
    /// not defined.
    sha256: Option<String>,
}

const FIXTURE_SCHEMA: &str = "arcforge.provider-fixture";

type Report = Result<(bool, Value), String>;

fn conformance(manifest: &Path, fixture: &Path) -> Report {
    let read =
        |path: &Path| std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()));
    let fixture: Fixture =
        serde_json::from_slice(&read(fixture)?).map_err(|error| error.to_string())?;
    if fixture.schema != FIXTURE_SCHEMA || fixture.version != 1 {
        return Err("not a fixture of version 1".into());
    }
    let folder = manifest.parent().unwrap_or(Path::new("."));
    let folder = std::path::absolute(folder).map_err(|error| error.to_string())?;
    let manifest = ProviderManifest::parse(&read(manifest)?)?;
    let (program, expected) = manifest.select(&folder)?;
    let (passed, results) = check(&fixture, |archive| {
        let link = start(&program, Rules::default())?;
        list_and_read(link, &expected, &fixture.format, archive)
    })?;
    let report = json!({
        "provider": manifest.id,
        "provider_version": manifest.provider_version,
        "system": format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        "passed": passed,
        "cases": results,
    });
    Ok((passed, report))
}

fn manifest(program: &Path) -> Report {
    let bytes = std::fs::read(program).map_err(|error| error.to_string())?;
    let file = program.file_name().and_then(|name| name.to_str());
    let manifest = json!({
        "schema": PROVIDER_SCHEMA,
        "version": 1,
        "id": PROVIDER_ID,
        "provider_version": "1.0.0",
        "name": "Toy archives",
        "license": "MIT",
        "protocol": PROTOCOL,
        "formats": [{
            "id": FORMAT_ID,
            "name": "Toy archive",
            "extensions": ["toy"],
            "signatures": [{"offset": 0, "hex": to_hex(MAGIC)}],
            "operations": ["list", "read"],
        }],
        "programs": [{
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "path": file.ok_or("the program has no plain file name")?,
            "sha256": digest(&bytes),
        }],
    });
    ProviderManifest::parse(manifest.to_string().as_bytes())?;
    Ok((true, manifest))
}

/// Run `read` on each case and compare.
fn check(
    fixture: &Fixture,
    read: impl Fn(&[u8]) -> Result<Vec<Listed>, Fault>,
) -> Result<(bool, Vec<Value>), String> {
    let (mut passed, mut results) = (true, Vec::new());
    for case in &fixture.cases {
        let archive = from_hex(&case.archive_hex).ok_or("an archive is not hexadecimal")?;
        let opened = read(&archive);
        let (result, detail) = match (&opened, &case.entries, &case.error) {
            (Ok(found), Some(wanted), _) => (found == wanted, json!(found)),
            (Err(Fault::Failed(failure)), None, Some(class)) => {
                (json!(failure.class) == json!(class), json!(failure))
            }
            (Ok(found), ..) => (false, json!(found)),
            (Err(fault), ..) => (false, json!(fault)),
        };
        passed &= result;
        let mut line = json!({"case": case.name, "passed": result});
        if !result {
            line["found"] = detail;
        }
        results.push(line);
    }
    Ok((passed, results))
}

fn list_and_read(
    link: ProcessLink,
    expected: &Expected,
    format: &str,
    archive: &[u8],
) -> Result<Vec<Listed>, Fault> {
    let mut source = archive;
    let mut session = Session::connect(link, expected, Limits::default())?;
    session.open(&mut source, format, Some("toy"))?;
    let ids: Vec<u64> = session.entries().iter().map(|entry| entry.id).collect();
    let mut kept = Kept::default();
    let outcomes = session.read(&mut source, &ids, &mut kept)?;
    let listed = session
        .entries()
        .iter()
        .zip(&outcomes)
        .map(|(entry, outcome)| listed(entry, outcome, &kept))
        .collect();
    session.close().finish();
    Ok(listed)
}

fn listed(entry: &Entry, outcome: &Outcome, kept: &Kept) -> Listed {
    let word = |value: Value| value.as_str().unwrap_or_default().to_owned();
    Listed {
        kind: word(json!(entry.kind)),
        name: entry.name.clone(),
        bytes: entry.bytes,
        state: match &outcome.state {
            State::Verified => "verified".into(),
            State::Unverified => "unverified".into(),
            State::Failed(failure) => word(json!(failure.class)),
        },
        sha256: (!matches!(outcome.state, State::Failed(_)))
            .then(|| digest(kept.0.get(&entry.id).map_or(&[], Vec::as_slice))),
    }
}

/// The fixture of the toy format: what a listing must keep, and three
/// archives that must not open.
fn fixture() -> Fixture {
    let unpaired = [0x0061, 0xd800, 0x0062];
    let same = "docs\\same.txt";
    let archive = Writer::default()
        .folder("docs")
        .file(same, b"first")
        .file(same, b"second")
        .record(
            b'F',
            &unpaired,
            b"odd",
            arcforge_plugins_research::crc32(b"odd"),
        )
        .file("..\\outside.txt", b"up")
        .record(b'F', &[0x78], b"damaged", 1)
        .file("empty", b"")
        .finish();
    let name = |units: &[u16]| RawName {
        encoding: NameEncoding::Utf16le,
        hex: to_hex(
            &units
                .iter()
                .flat_map(|unit| unit.to_le_bytes())
                .collect::<Vec<u8>>(),
        ),
    };
    let text = |text: &str| name(&text.encode_utf16().collect::<Vec<u16>>());
    let item = |kind: &str, name: RawName, data: &[u8], state: &str| Listed {
        kind: kind.into(),
        name,
        bytes: Some(data.len() as u64),
        state: state.into(),
        sha256: state.ends_with("verified").then(|| digest(data)),
    };
    let good = Case {
        name: "names, duplicates and one damaged entry".into(),
        archive_hex: to_hex(&archive),
        entries: Some(vec![
            item("directory", text("docs"), b"", "unverified"),
            item("file", text(same), b"first", "verified"),
            item("file", text(same), b"second", "verified"),
            item("file", name(&unpaired), b"odd", "verified"),
            item("file", text("..\\outside.txt"), b"up", "verified"),
            item("file", text("x"), b"damaged", "checksum_mismatch"),
            item("file", text("empty"), b"", "unverified"),
        ]),
        error: None,
    };
    let mut miscounted = archive.clone();
    let last = miscounted.len() - 4;
    miscounted[last] ^= 1;
    let refused = |name: &str, bytes: &[u8]| Case {
        name: name.into(),
        archive_hex: to_hex(bytes),
        entries: None,
        error: Some("invalid_archive".into()),
    };
    Fixture {
        schema: FIXTURE_SCHEMA.into(),
        version: 1,
        format: FORMAT_ID.into(),
        extension: "toy".into(),
        cases: vec![
            good,
            refused("cut inside a record", &archive[..archive.len() - 20]),
            refused("another number of entries", &miscounted),
            refused("another format", b"PK\x03\x04 is not a toy archive"),
        ],
    }
}

#[cfg(unix)]
fn start(program: &Path, rules: Rules) -> Result<ProcessLink, Fault> {
    arcforge_plugins_research::process::start(program, &[], rules)
}

/// A native provider needs no more than its module-loading sibling, so it
/// runs in an AppContainer as well.
#[cfg(windows)]
fn start(program: &Path, rules: Rules) -> Result<ProcessLink, Fault> {
    use arcforge_plugins_research::windows::launch::{self, Folders, Isolation};
    let isolation = Isolation::AppContainer;
    let folders = Folders::new(program, None, isolation)
        .map_err(|error| Fault::NotStarted(error.to_string()))?;
    launch::start(folders, &[], isolation, None, rules)
}

#[cfg(windows)]
mod windows;
