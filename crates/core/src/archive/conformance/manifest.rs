//! The fixture manifest: what each provider is run against and what the
//! result must be. Parsing is strict, so a misspelled field fails instead
//! of being ignored.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use super::mutate::{Mutation, apply};

pub(super) const MANIFEST_PATH: &str = "tests/fixtures/conformance-manifest.json";
pub(super) const SCHEMA: &str = "arcforge.conformance-manifest";
pub(super) const VERSION: u32 = 1;

/// The negative cases every provider answers: with a case, or with a
/// reason why the case cannot happen in its formats.
pub(super) const REQUIRED_CATEGORIES: [&str; 8] = [
    "truncated",
    "corrupt_header",
    "wrong_password",
    "path_traversal",
    "oversized_entry",
    "unsupported_method",
    "duplicate_name",
    "missing_volume",
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    pub schema: String,
    pub version: u32,
    #[serde(default)]
    pub note: String,
    pub inputs: Inputs,
    pub fixtures: Vec<Fixture>,
    pub negative: Vec<Negative>,
    pub not_applicable: Vec<NotApplicable>,
    pub writes: Vec<Write>,
    /// Operations a record offers that the manifest does not run yet, each
    /// with the reason and where the evidence lives instead.
    #[serde(default)]
    pub exemptions: Vec<Exemption>,
    /// The targets that have no independent reader for a written format.
    /// Everywhere else a report needs one that passed, for every write.
    pub reader_exceptions: Vec<ReaderException>,
}

/// Files the write cases archive.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Inputs {
    /// The folder archives are created from; its name is the archives' top
    /// folder.
    pub folder: String,
    pub tree: Vec<InputFile>,
    /// The file single-file streams are created from.
    pub single: InputFile,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InputFile {
    pub path: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub directory: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Tool {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub generator: Option<String>,
}

impl Tool {
    pub fn label(&self) -> String {
        format!("{} {}", self.name, self.version)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum EntryPoint {
    /// Opened as a user opens a file.
    #[default]
    Open,
    /// Only an explicit choice of the fixture's format can open it.
    Explicit,
    /// Read by Scan for Entries, the zip-scan provider's entry point.
    Scan,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Fixture {
    /// `<format>/<label>`; case IDs append the operation.
    pub id: String,
    pub provider: String,
    /// The format record ID the open must report.
    pub format: String,
    /// `path` or `path#member`, relative to the repository root.
    pub source: String,
    /// The file name the fixture is written under.
    pub name: String,
    /// Another fixture whose bytes, changed by `mutation`, make this one.
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub mutation: Vec<Mutation>,
    pub creator: Tool,
    pub input_sha256: String,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub entry_point: EntryPoint,
    /// The reader that found `entries`; never ArcForge.
    pub expected_by: Tool,
    pub entries: Vec<ExpectedEntry>,
    /// The test outcome: `verified`, `unverified` for a format that
    /// records no check, or `not_offered` for a format whose record offers
    /// no Test.
    pub test: String,
    /// Members that extraction turns into another representation.
    #[serde(default)]
    pub transformed: Option<Transformed>,
    /// Members whose bytes export checks but that extraction never writes
    /// under their own name, each with the rule that says so.
    #[serde(default)]
    pub unwritten: Vec<Unwritten>,
    /// Files written beside the fixture that it names, such as the BIN
    /// files of a CUE sheet.
    #[serde(default)]
    pub sidecars: Vec<SidecarFile>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SidecarFile {
    /// `path` or `path#member`, as a fixture's source.
    pub source: String,
    pub name: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Unwritten {
    pub path: String,
    pub reason: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct ExpectedEntry {
    pub id: u64,
    pub path: String,
    /// `file`, `directory` or `symlink`.
    pub kind: String,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub sha256: Option<String>,
}

impl ExpectedEntry {
    pub fn is_file(&self) -> bool {
        self.kind == "file"
    }
}

/// A transformed export can supplement or replace a member's bytes.
/// Check the output's structure and origin separately from raw digests.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Transformed {
    /// `apple_double_metadata`: an AppleDouble member becomes the macOS
    /// metadata of the item it describes. `resource_bitmap` pairs a DIB
    /// with the separate BMP file that contains it. `intel_hex_data` and
    /// `lzma_section` associate original records with their decoded views.
    /// `mail_message` pairs the folder of a message with the mail file that
    /// an export builds from it.
    pub kind: String,
    /// Each member and the item it describes, as archive paths.
    pub members: Vec<TransformedMember>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TransformedMember {
    pub member: String,
    pub describes: String,
    /// Of a mail file, which is no entry. Python's `email` package read the
    /// file with this digest, and `tests/fixtures/outlook/eml.txt` has what it
    /// found.
    #[serde(default)]
    pub sha256: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Negative {
    /// `<format>/<label>/<category>`.
    pub id: String,
    pub category: String,
    /// The fixture whose bytes the case changes, and whose provider,
    /// format and file name it has.
    pub from: String,
    /// Other bytes than the fixture's: a reference file that the provider
    /// must refuse, such as one in a method it does not decode.
    #[serde(default)]
    pub source: Option<String>,
    /// SHA-256 of what `source` names, before the mutation. The fixture's
    /// bytes have their own in `input_sha256`.
    #[serde(default)]
    pub source_sha256: Option<String>,
    #[serde(default)]
    pub mutation: Vec<Mutation>,
    /// Overrides the fixture's file name, such as for one volume of a set.
    #[serde(default)]
    pub name: Option<String>,
    /// Overrides the fixture's password.
    #[serde(default)]
    pub password: Option<String>,
    /// A limit the operation runs with.
    #[serde(default)]
    pub max_entry_bytes: Option<u64>,
    pub expect: Expect,
    #[serde(default)]
    pub note: String,
}

/// Where a negative case must stop and how.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Expect {
    /// The support operation, by its record name, that must report it.
    pub operation: String,
    /// The `kind` of the typed error, as JSON names it.
    #[serde(default)]
    pub error: Option<String>,
    /// For an open that fails: how ArcForge explains it to the user, the
    /// `kind` of its open diagnosis.
    #[serde(default)]
    pub diagnosis: Option<String>,
    /// For `test`: the outcome the report must have.
    #[serde(default)]
    pub test: Option<String>,
    /// The operation succeeds and writes nothing outside its destination;
    /// for a name the format stores but never uses, or damage a provider
    /// reads past.
    #[serde(default)]
    pub contained: bool,
    /// How many entries the archive lists, when it opens.
    #[serde(default)]
    pub listed: Option<usize>,
    /// For `read_stream` and `test`: the files that must fail. Every other
    /// file must still read as the fixture's bytes, or not be damaged. A
    /// `test` that names none expects damage after the last entry.
    #[serde(default)]
    pub fails: Vec<String>,
    /// For `read_stream`: files that have the changed bytes in them, so
    /// they have to read, but not as the fixture's bytes.
    #[serde(default)]
    pub changed: Vec<String>,
    /// For a `contained` extraction: every file it writes, and the fixture's
    /// file whose bytes it has.
    #[serde(default)]
    pub written: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NotApplicable {
    pub provider: String,
    pub category: String,
    pub reason: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Write {
    /// `<format>/<label>/<operation>`.
    pub id: String,
    pub provider: String,
    pub format: String,
    /// `create` or `rewrite`.
    pub operation: String,
    /// For `create`: the writer and its options.
    #[serde(default)]
    pub create: Option<CreateSpec>,
    /// For `rewrite`: the fixture that is renamed and deleted from.
    #[serde(default)]
    pub fixture: Option<String>,
    /// For `create`: the password the archive is encrypted with. A rewrite
    /// has its fixture's.
    #[serde(default)]
    pub password: Option<String>,
    /// Independent readers, in order of preference: `python:<module>` or
    /// `tool:<program>`.
    pub readers: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CreateSpec {
    /// `zip`, `cab`, `7z`, `rar`, `tar` or `stream`.
    pub writer: String,
    /// For `tar`: `ustar`, `pax` or `gnu`.
    #[serde(default)]
    pub variant: Option<String>,
    /// For `stream`, and `tar` in a stream: the stream format ID.
    #[serde(default)]
    pub stream: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Exemption {
    pub format: String,
    pub operation: String,
    pub reason: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReaderException {
    pub format: String,
    /// A release target.
    pub target: String,
    pub reason: String,
}

pub(super) fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub(super) fn manifest_text() -> String {
    std::fs::read_to_string(repository().join(MANIFEST_PATH))
        .unwrap_or_else(|error| panic!("{MANIFEST_PATH}: {error}"))
}

pub(super) fn load() -> Manifest {
    let manifest: Manifest = serde_json::from_str(&manifest_text())
        .unwrap_or_else(|error| panic!("{MANIFEST_PATH}: {error}"));
    assert_eq!(manifest.schema, SCHEMA, "{MANIFEST_PATH}");
    assert_eq!(manifest.version, VERSION, "{MANIFEST_PATH}");
    manifest
}

impl Manifest {
    pub fn fixture(&self, id: &str) -> &Fixture {
        self.fixtures
            .iter()
            .find(|fixture| fixture.id == id)
            .unwrap_or_else(|| panic!("the manifest has no fixture {id}"))
    }

    /// A fixture's bytes: its source, or the fixture it comes from, with
    /// its mutations applied.
    pub fn bytes(&self, fixture: &Fixture) -> Vec<u8> {
        let mut seen = BTreeSet::new();
        self.bytes_of(fixture, &mut seen)
    }

    fn bytes_of<'a>(&'a self, fixture: &'a Fixture, seen: &mut BTreeSet<&'a str>) -> Vec<u8> {
        assert!(
            seen.insert(&fixture.id),
            "{}: fixtures derive from each other in a cycle",
            fixture.id
        );
        let base = match &fixture.from {
            Some(parent) => self.bytes_of(self.fixture(parent), seen),
            None => source_bytes(&fixture.source),
        };
        apply(&fixture.id, base, &fixture.mutation)
    }
}

/// The bytes `source` names: a whole file, hexadecimal text, one member of
/// a hexadecimal file set, or one line of a corpus whose last field is the
/// member's bytes in hexadecimal.
pub(super) fn source_bytes(source: &str) -> Vec<u8> {
    let (path, member) = match source.split_once('#') {
        Some((path, member)) => (path, Some(member)),
        None => (source, None),
    };
    let file = repository().join(path);
    let hex_of = |text: &str| -> Vec<u8> { decode_hex(source, text) };
    if path.ends_with(".gz") && member == Some("disk") {
        use std::io::Read;
        let mut disk = Vec::new();
        let packed = std::fs::File::open(&file).unwrap();
        flate2::read::GzDecoder::new(packed)
            .take((64 << 20) + 1)
            .read_to_end(&mut disk)
            .unwrap();
        assert!(
            disk.len() <= 64 << 20,
            "{path} exceeds the disk fixture limit"
        );
        disk
    } else if path.ends_with(".hex") {
        let text = std::fs::read_to_string(&file).unwrap_or_else(|error| panic!("{path}: {error}"));
        match member {
            None => hex_of(&text),
            Some(member) => {
                // A set: a line with a file's name, then its bytes.
                let mut lines = text.lines().skip_while(|line| line.trim() != member);
                assert!(lines.next().is_some(), "{source}: no member {member}");
                let body: String = lines
                    .take_while(|line| line.bytes().all(|byte| byte.is_ascii_hexdigit()))
                    .collect();
                hex_of(&body)
            }
        }
    } else if path.ends_with(".txt") {
        let member = member.unwrap_or_else(|| panic!("{source}: a corpus needs #member"));
        let text = std::fs::read_to_string(&file).unwrap_or_else(|error| panic!("{path}: {error}"));
        let line = text
            .lines()
            .filter(|line| !line.starts_with('#'))
            .find(|line| line.split(' ').next() == Some(member))
            .unwrap_or_else(|| panic!("{source}: no member {member}"));
        hex_of(line.rsplit(' ').next().unwrap_or_default())
    } else {
        assert!(member.is_none(), "{source}: a binary file has no members");
        std::fs::read(&file).unwrap_or_else(|error| panic!("{path}: {error}"))
    }
}

pub(super) fn decode_hex(what: &str, text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    assert!(
        digits.len().is_multiple_of(2),
        "{what}: odd number of hex digits"
    );
    digits
        .chunks(2)
        .map(|pair| {
            u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16)
                .unwrap_or_else(|_| panic!("{what}: not hexadecimal"))
        })
        .collect()
}

pub(super) fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
