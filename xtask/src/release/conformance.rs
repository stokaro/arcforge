//! Packaged provider conformance (#43). From the unpacked bundle, with an
//! empty `PATH`, the CLI lists, tests and extracts TAR, stream, RAR,
//! package, and CAB archives that other programs wrote. It creates TAR, stream, RAR, and CAB
//! archives and reads its own output back. With
//! `--conformance-evidence`, independent readers read the created archives
//! too. The cases go into the native evidence `verify-release` checks.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::Result;

pub(crate) const SCHEMA: &str = "arcforge.packaged-conformance";
pub(crate) const SCHEMA_VERSION: u64 = 1;
/// The folder inside the unpacked bundle where the cases run.
const WORK: &str = "conformance";
/// `test` exits 11 when some or all of the entries are unverified.
const UNVERIFIED_EXIT: i32 = 11;
/// The class of the optional workflow artifact with the created archives.
pub(crate) const WRITE_EVIDENCE_CLASS: &str = "native-packaged-write-conformance";

const MANIFEST_PATH: &str = "tests/fixtures/conformance-manifest.json";
const MANIFEST: &str = include_str!("../../../tests/fixtures/conformance-manifest.json");
const TAR_CORPUS_PATH: &str = "tests/fixtures/tar-reference-corpus.txt";
const TAR_CORPUS: &str = include_str!("../../../tests/fixtures/tar-reference-corpus.txt");
const STREAM_CORPUS_PATH: &str = "tests/fixtures/stream-corpus.txt";
const STREAM_CORPUS: &str = include_str!("../../../tests/fixtures/stream-corpus.txt");
const RAR5_PATH: &str = "tests/fixtures/rar-field-notes.hex";
const RAR5_HEX: &str = include_str!("../../../tests/fixtures/rar-field-notes.hex");
const RAR7_PATH: &str = "tests/fixtures/rar-v70-solid.hex";
const RAR7_HEX: &str = include_str!("../../../tests/fixtures/rar-v70-solid.hex");
const PACKAGE_CORPUS_PATH: &str = "tests/fixtures/package-corpus.txt";
const PACKAGE_CORPUS: &str = include_str!("../../../tests/fixtures/package-corpus.txt");
const CAB_CORPUS_PATH: &str = "tests/fixtures/cab-corpus.txt";
const CAB_CORPUS: &str = include_str!("../../../tests/fixtures/cab-corpus.txt");

/// What an archive member must be after extraction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Member {
    Directory,
    File { size: u64, sha256: String },
}

impl Member {
    fn file(bytes: &[u8]) -> Self {
        Self::File {
            size: bytes.len() as u64,
            sha256: sha256(bytes),
        }
    }
}

/// Members by relative path, `/`-separated, without a trailing slash.
pub(crate) type Tree = BTreeMap<String, Member>;

/// Whether `test` can verify the data or only report it unverified.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Check {
    Verified,
    Unverified,
}

impl Check {
    fn exit_code(self) -> i32 {
        match self {
            Self::Verified => 0,
            Self::Unverified => UNVERIFIED_EXIT,
        }
    }
}

/// An archive another program wrote, with what it holds.
pub(crate) struct Reference {
    /// The name it gets in the work folder; streams name their member.
    pub name: String,
    /// The fixture's label in case ids.
    pub label: String,
    /// The committed fixture for the file opened, `path#row`.
    pub source: String,
    pub bytes: Vec<u8>,
    sidecars: Vec<(String, Vec<u8>)>,
    /// What `test` and `extract` read from standard input.
    password: Option<String>,
    /// The names are encrypted too, so `list` needs the password as well.
    names_encrypted: bool,
    pub provider: &'static str,
    pub format: String,
    /// The program that wrote it, with its version.
    pub creator: String,
    pub tree: Tree,
    /// Also listed and tested, but not written by the regular-file extraction case.
    unextracted: BTreeMap<String, &'static str>,
    pub check: Check,
    /// Whether the listing gives the size of every file. Streams do not record
    /// it, and neither does an InstallShield program for its zlib streams. In an
    /// encrypted PDF, the padding hides it. A size that is listed has to be right
    /// in any case.
    pub sizes_listed: bool,
    /// A format the reference data cannot identify on its own.
    explicit: bool,
}

impl Reference {
    fn inputs(&self) -> impl Iterator<Item = (&str, &[u8])> {
        std::iter::once((self.name.as_str(), self.bytes.as_slice())).chain(
            self.sidecars
                .iter()
                .map(|(name, bytes)| (name.as_str(), bytes.as_slice())),
        )
    }

    fn input_sha256(&self) -> String {
        if self.sidecars.is_empty() {
            return sha256(&self.bytes);
        }
        let inputs = self
            .inputs()
            .map(|(name, bytes)| (name.to_owned(), Member::file(bytes)))
            .collect();
        tree_digest(&inputs)
    }
}

/// A format the packaged CLI writes.
#[derive(Debug)]
pub(crate) struct Write {
    pub format: &'static str,
    pub provider: &'static str,
    /// `create --format` value.
    pub argument: &'static str,
    pub output: &'static str,
    /// The format the create report names.
    pub created: &'static str,
    /// Container name for the independent reader.
    pub container: &'static str,
    /// The stream layer, for streams and compressed TARs.
    pub compression: Option<&'static str>,
    pub check: Check,
}

/// Every TAR wrapper, stream and RAR version 5 the CLI writes. The earlier
/// #43 branch (`fix/archive-keyboard-row-focus-41`, a5cbdc1f) checked all
/// eight TAR wrappers; this table keeps that breadth.
pub(crate) const WRITES: [Write; 18] = [
    tar_write("tar", "packaged.tar", None, Check::Unverified),
    tar_write("tar.gz", "packaged.tar.gz", Some("gzip"), Check::Verified),
    tar_write("tar.zz", "packaged.tar.zz", Some("zlib"), Check::Verified),
    tar_write(
        "tar.bz2",
        "packaged.tar.bz2",
        Some("bzip2"),
        Check::Verified,
    ),
    tar_write("tar.xz", "packaged.tar.xz", Some("xz"), Check::Verified),
    tar_write("tar.lz", "packaged.tar.lz", Some("lzip"), Check::Verified),
    tar_write("tar.zst", "packaged.tar.zst", Some("zstd"), Check::Verified),
    tar_write(
        "tar.br",
        "packaged.tar.br",
        Some("brotli"),
        Check::Unverified,
    ),
    stream_write("gzip", "packaged-stream.txt.gz", Check::Verified),
    stream_write("zlib", "packaged-stream.txt.zz", Check::Verified),
    stream_write("bzip2", "packaged-stream.txt.bz2", Check::Verified),
    stream_write("xz", "packaged-stream.txt.xz", Check::Verified),
    stream_write("lzip", "packaged-stream.txt.lz", Check::Verified),
    stream_write("zstd", "packaged-stream.txt.zst", Check::Verified),
    stream_write("brotli", "packaged-stream.txt.br", Check::Unverified),
    Write {
        format: "rar",
        provider: "rars",
        argument: "rar",
        output: "packaged.rar",
        created: "rar5",
        container: "rar",
        compression: None,
        check: Check::Verified,
    },
    Write {
        format: "cab",
        provider: "cab-rs",
        argument: "cab",
        output: "packaged.cab",
        created: "cab",
        container: "cab",
        compression: None,
        check: Check::Verified,
    },
    Write {
        format: "wim",
        provider: "wim-rs",
        argument: "wim",
        output: "packaged.wim",
        created: "wim",
        container: "wim",
        compression: None,
        check: Check::Verified,
    },
];

const fn tar_write(
    argument: &'static str,
    output: &'static str,
    compression: Option<&'static str>,
    check: Check,
) -> Write {
    Write {
        format: "tar-pax",
        provider: "tar-rs",
        argument,
        output,
        created: "tar-pax",
        container: "tar",
        compression,
        check,
    }
}

const fn stream_write(format: &'static str, output: &'static str, check: Check) -> Write {
    Write {
        format,
        provider: "stream-rs",
        argument: format,
        output,
        created: format,
        container: "stream",
        compression: Some(format),
        check,
    }
}

impl Write {
    fn stream(&self) -> bool {
        self.container == "stream"
    }

    fn single_input(&self) -> bool {
        self.stream() || self.container == "cab"
    }

    /// `packaged-inputs`, with the compression for a compressed TAR, like
    /// the manifest's `manifest-inputs` labels.
    fn label(&self) -> String {
        match (self.container, self.compression) {
            ("tar", Some(compression)) => format!("packaged-inputs-{compression}"),
            _ => "packaged-inputs".to_owned(),
        }
    }

    fn id(&self) -> String {
        format!("{}/{}/create", self.format, self.label())
    }
}

/// The disk input for the TAR, RAR and WIM writes.
const WRITE_ROOT: &str = "Packaged";
/// The disk input and member name for single-file write fixtures.
const STREAM_INPUT: &str = "packaged-stream.txt";

fn write_inputs() -> Vec<(String, Option<Vec<u8>>)> {
    let numbers: Vec<u8> = (0..64 * 1024_u32)
        .map(|index| (index.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    vec![
        (WRITE_ROOT.to_owned(), None),
        (
            format!("{WRITE_ROOT}/README.txt"),
            Some(b"Written by the packaged ArcForge CLI.\n".to_vec()),
        ),
        (
            format!("{WRITE_ROOT}/\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}.txt"),
            Some(
                "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442} \u{438}\u{437} ArcForge.\n"
                    .as_bytes()
                    .to_vec(),
            ),
        ),
        (format!("{WRITE_ROOT}/Empty.txt"), Some(Vec::new())),
        (format!("{WRITE_ROOT}/Empty"), None),
        (format!("{WRITE_ROOT}/data"), None),
        (format!("{WRITE_ROOT}/data/numbers.bin"), Some(numbers)),
    ]
}

fn stream_input() -> Vec<u8> {
    (0..240)
        .map(|line| {
            format!(
                "{line:04} The packaged CLI writes this stream; another program reads it back.\n"
            )
        })
        .collect::<String>()
        .into_bytes()
}

fn tree_of(inputs: &[(String, Option<Vec<u8>>)]) -> Tree {
    inputs
        .iter()
        .map(|(path, bytes)| {
            let member = bytes.as_deref().map_or(Member::Directory, Member::file);
            (path.clone(), member)
        })
        .collect()
}

fn expected_tree(write: &Write) -> Tree {
    if write.single_input() {
        Tree::from([(STREAM_INPUT.to_owned(), Member::file(&stream_input()))])
    } else {
        tree_of(&write_inputs())
    }
}

pub(crate) fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn decode_hex(hex: &str) -> Result<Vec<u8>> {
    super::decode_smoke_fixture(hex)
}

/// The rows of a corpus file: its `# ` comment lines, and the other lines
/// split on whitespace.
struct Corpus<'a> {
    comments: Vec<&'a str>,
    rows: Vec<Vec<&'a str>>,
}

fn corpus(text: &str) -> Corpus<'_> {
    let mut corpus = Corpus {
        comments: Vec::new(),
        rows: Vec::new(),
    };
    for line in text.lines() {
        if let Some(comment) = line.strip_prefix("# ") {
            corpus.comments.push(comment);
        } else if !line.trim().is_empty() {
            corpus.rows.push(line.split_whitespace().collect());
        }
    }
    corpus
}

fn tar_references() -> Result<Vec<Reference>> {
    let corpus = corpus(TAR_CORPUS);
    let mut tree = Tree::new();
    for comment in &corpus.comments {
        let Some(member) = comment.strip_prefix("member ") else {
            continue;
        };
        let mut fields = member.splitn(4, ' ');
        let (Some(kind), Some(size), Some(digest), Some(path)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Err(format!("{TAR_CORPUS_PATH}: malformed member line {member:?}").into());
        };
        let member = match kind {
            "directory" => Member::Directory,
            "file" => Member::File {
                size: size.parse()?,
                sha256: digest.to_owned(),
            },
            _ => return Err(format!("{TAR_CORPUS_PATH}: unknown member kind {kind}").into()),
        };
        tree.insert(path.to_owned(), member);
    }
    corpus
        .rows
        .iter()
        .map(|row| {
            let [name, format, hex] = row.as_slice() else {
                return Err(format!("{TAR_CORPUS_PATH}: malformed fixture row").into());
            };
            Ok(Reference {
                name: (*name).to_owned(),
                label: (*name).to_owned(),
                source: format!("{TAR_CORPUS_PATH}#{name}"),
                bytes: decode_hex(hex)?,
                sidecars: Vec::new(),
                password: None,
                names_encrypted: false,
                provider: "tar-rs",
                format: (*format).to_owned(),
                creator: String::new(),
                tree: tree.clone(),
                unextracted: BTreeMap::new(),
                // Only the compressed TAR carries a check of its data.
                check: if name.ends_with(".tar") {
                    Check::Unverified
                } else {
                    Check::Verified
                },
                sizes_listed: true,
                explicit: false,
            })
        })
        .collect()
}

/// One reference-tool stream per stream format: the row and its format.
const STREAM_READS: [(&str, &str, Check); 14] = [
    ("gzip/no-name.gz", "gzip", Check::Verified),
    ("zlib/text.zz", "zlib", Check::Verified),
    ("bzip2/text.bz2", "bzip2", Check::Verified),
    ("xz/crc64.xz", "xz", Check::Verified),
    ("lzma/text.lzma", "lzma-alone", Check::Unverified),
    ("lzip/text.lz", "lzip", Check::Verified),
    ("lz4/checksums.lz4", "lz4", Check::Verified),
    ("lzop/named.lzo", "lzop", Check::Verified),
    ("szdd/text.tx_", "szdd", Check::Unverified),
    ("zstd/checksum.zst", "zstd", Check::Verified),
    ("brotli/text.br", "brotli", Check::Unverified),
    ("compress/text.Z", "compress", Check::Unverified),
    ("deflate-raw/text.deflate", "deflate-raw", Check::Unverified),
    ("lzma2-raw/text.lzma2", "lzma2-raw", Check::Unverified),
];

fn stream_references() -> Result<Vec<Reference>> {
    let corpus = corpus(STREAM_CORPUS);
    let payloads: BTreeMap<&str, (u64, &str)> = corpus
        .comments
        .iter()
        .filter_map(|comment| comment.strip_prefix("payload "))
        .filter_map(|payload| {
            let fields: Vec<_> = payload.split(' ').collect();
            match fields.as_slice() {
                [name, size, digest] => Some((*name, (size.parse().ok()?, *digest))),
                _ => None,
            }
        })
        .collect();
    STREAM_READS
        .iter()
        .map(|&(row, format, check)| {
            let [_, payload, "ok", hex] = corpus
                .rows
                .iter()
                .find(|fields| fields.first() == Some(&row))
                .ok_or_else(|| format!("{STREAM_CORPUS_PATH} has no row {row}"))?
                .as_slice()
            else {
                return Err(format!("{STREAM_CORPUS_PATH}: malformed row {row}").into());
            };
            let &(size, digest) = payloads
                .get(payload)
                .ok_or_else(|| format!("{STREAM_CORPUS_PATH}: no payload {payload}"))?;
            let name = row.replace('/', "-");
            // SZDD has an underscore for the last letter of the name, and
            // mscompress adds one behind the whole name.
            let member = name
                .strip_suffix('_')
                .or_else(|| name.rsplit_once('.').map(|(stem, _)| stem))
                .map(str::to_owned)
                .ok_or("stream fixture without an extension")?;
            Ok(Reference {
                source: format!("{STREAM_CORPUS_PATH}#{row}"),
                bytes: decode_hex(hex)?,
                sidecars: Vec::new(),
                password: None,
                names_encrypted: false,
                provider: "stream-rs",
                format: format.to_owned(),
                label: row.rsplit('/').next().unwrap_or(row).to_owned(),
                creator: String::new(),
                tree: Tree::from([(
                    member,
                    Member::File {
                        size,
                        sha256: digest.to_owned(),
                    },
                )]),
                unextracted: BTreeMap::new(),
                check,
                sizes_listed: false,
                explicit: false,
                name,
            })
        })
        .collect()
}

fn rar_references() -> Result<Vec<Reference>> {
    // UnRAR 7.23 extracted these from the RAR 6.24 sample; the sizes and
    // CRC32s match the listing apps/arcforge-cli/tests/archive/rar.rs
    // records.
    let notes = Tree::from([
        ("Field Notes".to_owned(), Member::Directory),
        ("Field Notes/Data".to_owned(), Member::Directory),
        ("Field Notes/Journal".to_owned(), Member::Directory),
        (
            "Field Notes/Data/readings.csv".to_owned(),
            Member::File {
                size: 1629,
                sha256: "98673ac640be68bfb01774fd920c20c437bfc2595c20e5ffd04ef8204a4a09d8".into(),
            },
        ),
        (
            "Field Notes/Journal/2026-11-28.txt".to_owned(),
            Member::File {
                size: 147,
                sha256: "b0e3fe2735928ccc970b2207b5748a9098154318512617ef4de2a827ae1f2397".into(),
            },
        ),
        (
            "Field Notes/Journal/2026-11-29.txt".to_owned(),
            Member::File {
                size: 153,
                sha256: "5245f5d1154d79742df121b40486e3b9a7129cd73d0d097061d3a72afba9cb1c".into(),
            },
        ),
        (
            "Field Notes/README.txt".to_owned(),
            Member::File {
                size: 368,
                sha256: "72b525eb1ed302f125a1b90ca3241d261c09c7a2d4ef61f8cbd7727d73719b53".into(),
            },
        ),
    ]);
    // THIRD_PARTY_NOTICES.md records the RAR 7 sample's text files.
    let solid = [
        ("a.txt", "alpha line\n", 1000),
        ("b.txt", "beta line\n", 900),
        ("c.txt", "gamma line\n", 700),
        ("d.txt", "delta line\n", 500),
    ]
    .into_iter()
    .map(|(name, line, count)| (name.to_owned(), Member::file(line.repeat(count).as_bytes())))
    .collect();
    Ok(vec![
        Reference {
            name: "field-notes.rar".into(),
            label: "rar-6.24-field-notes".into(),
            source: RAR5_PATH.into(),
            bytes: decode_hex(RAR5_HEX)?,
            sidecars: Vec::new(),
            password: None,
            names_encrypted: false,
            provider: "rars",
            format: "rar".into(),
            creator: String::new(),
            tree: notes,
            unextracted: BTreeMap::new(),
            check: Check::Verified,
            sizes_listed: true,
            explicit: false,
        },
        Reference {
            name: "rar7-solid.rar".into(),
            label: "rar-7.23-solid".into(),
            source: RAR7_PATH.into(),
            bytes: decode_hex(RAR7_HEX)?,
            sidecars: Vec::new(),
            password: None,
            names_encrypted: false,
            provider: "rars",
            format: "rar".into(),
            creator: String::new(),
            tree: solid,
            unextracted: BTreeMap::new(),
            check: Check::Verified,
            sizes_listed: true,
            explicit: false,
        },
    ])
}

/// Read fixtures and independent member expectations already pinned by
/// the provider conformance manifest.
fn corpus_references(fixtures: &[Value], source_path: &str, data: &str) -> Result<Vec<Reference>> {
    let source_prefix = format!("{source_path}#");
    let corpus = corpus(data);
    fixtures
        .iter()
        .filter_map(|fixture| {
            let source = fixture["source"].as_str()?;
            Some((fixture, source, source.strip_prefix(&source_prefix)?))
        })
        .map(|(fixture, source, row)| {
            let hex = corpus
                .rows
                .iter()
                .find(|fields| fields.first() == Some(&row))
                .and_then(|fields| fields.last().copied())
                .ok_or_else(|| format!("{source}: no such fixture row"))?;
            manifest_reference(fixture, source, decode_hex(hex)?)
        })
        .collect()
}

/// The bytes of a committed file-backed fixture: a whole file, or a
/// compressed disk fixture (`path.gz#disk`) inflated.
fn file_backed(source: &str) -> Result<Vec<u8>> {
    let bytes: &[u8] = match source {
        "tests/fixtures/compound/storage-v3.cfb" => {
            include_bytes!("../../../tests/fixtures/compound/storage-v3.cfb")
        }
        "tests/fixtures/compound/storage-v4.cfb" => {
            include_bytes!("../../../tests/fixtures/compound/storage-v4.cfb")
        }
        "tests/fixtures/compound/module.msm" => {
            include_bytes!("../../../tests/fixtures/compound/module.msm")
        }
        "research/game-archives/fixtures/quake.pak" => {
            include_bytes!("../../../research/game-archives/fixtures/quake.pak")
        }
        "research/game-archives/fixtures/quake.wad" => {
            include_bytes!("../../../research/game-archives/fixtures/quake.wad")
        }
        "research/game-archives/fixtures/v1_dir.vpk" => {
            include_bytes!("../../../research/game-archives/fixtures/v1_dir.vpk")
        }
        "research/game-archives/fixtures/v1_000.vpk" => {
            include_bytes!("../../../research/game-archives/fixtures/v1_000.vpk")
        }
        "research/game-archives/fixtures/v1_001.vpk" => {
            include_bytes!("../../../research/game-archives/fixtures/v1_001.vpk")
        }
        "research/game-archives/fixtures/v2_dir.vpk" => {
            include_bytes!("../../../research/game-archives/fixtures/v2_dir.vpk")
        }
        "research/game-archives/fixtures/v2_000.vpk" => {
            include_bytes!("../../../research/game-archives/fixtures/v2_000.vpk")
        }
        "research/game-archives/fixtures/v2_001.vpk" => {
            include_bytes!("../../../research/game-archives/fixtures/v2_001.vpk")
        }
        "research/game-archives/fixtures/single.vpk" => {
            include_bytes!("../../../research/game-archives/fixtures/single.vpk")
        }
        "research/game-archives/fixtures/goldsrc.bsp" => {
            include_bytes!("../../../research/game-archives/fixtures/goldsrc.bsp")
        }
        "research/game-archives/fixtures/source.bsp" => {
            include_bytes!("../../../research/game-archives/fixtures/source.bsp")
        }
        "research/game-archives/fixtures/source-lzma.bsp" => {
            include_bytes!("../../../research/game-archives/fixtures/source-lzma.bsp")
        }
        "research/game-archives/fixtures/sample.vp" => {
            include_bytes!("../../../research/game-archives/fixtures/sample.vp")
        }
        "research/game-archives/fixtures/homeworld.big" => {
            include_bytes!("../../../research/game-archives/fixtures/homeworld.big")
        }
        "research/game-archives/fixtures/homeworld-lzss.big" => {
            include_bytes!("../../../research/game-archives/fixtures/homeworld-lzss.big")
        }
        "research/game-archives/fixtures/homeworld2.big" => {
            include_bytes!("../../../research/game-archives/fixtures/homeworld2.big")
        }
        "research/game-archives/fixtures/zanzarah.pak" => {
            include_bytes!("../../../research/game-archives/fixtures/zanzarah.pak")
        }
        "research/game-archives/fixtures/x3.cat" => {
            include_bytes!("../../../research/game-archives/fixtures/x3.cat")
        }
        "research/game-archives/fixtures/x3.dat" => {
            include_bytes!("../../../research/game-archives/fixtures/x3.dat")
        }
        "research/game-archives/fixtures/x4.cat" => {
            include_bytes!("../../../research/game-archives/fixtures/x4.cat")
        }
        "research/game-archives/fixtures/x4.dat" => {
            include_bytes!("../../../research/game-archives/fixtures/x4.dat")
        }
        "research/game-archives/fixtures/masked.pck" => {
            include_bytes!("../../../research/game-archives/fixtures/masked.pck")
        }
        "research/documents-debug-media/fixtures/stored-files.pdf" => {
            include_bytes!("../../../research/documents-debug-media/fixtures/stored-files.pdf")
        }
        "tests/fixtures/pdf/no-images-aes-256.pdf" => {
            include_bytes!("../../../tests/fixtures/pdf/no-images-aes-256.pdf")
        }
        "tests/fixtures/ace/blocks.ace" => {
            include_bytes!("../../../tests/fixtures/ace/blocks.ace")
        }
        "tests/fixtures/ace/solid.ace" => {
            include_bytes!("../../../tests/fixtures/ace/solid.ace")
        }
        "tests/fixtures/ace/locked.ace" => {
            include_bytes!("../../../tests/fixtures/ace/locked.ace")
        }
        "tests/fixtures/ace/parts.ace" => {
            include_bytes!("../../../tests/fixtures/ace/parts.ace")
        }
        "tests/fixtures/ace/parts.c00" => {
            include_bytes!("../../../tests/fixtures/ace/parts.c00")
        }
        "tests/fixtures/ace/parts.c01" => {
            include_bytes!("../../../tests/fixtures/ace/parts.c01")
        }
        "tests/fixtures/ace/safe.ace" => {
            include_bytes!("../../../tests/fixtures/ace/safe.ace")
        }
        "tests/fixtures/ace/safe.c00" => {
            include_bytes!("../../../tests/fixtures/ace/safe.c00")
        }
        "tests/fixtures/ace/safe.c01" => {
            include_bytes!("../../../tests/fixtures/ace/safe.c01")
        }
        "tests/fixtures/arc/crunched.arc" => {
            include_bytes!("../../../tests/fixtures/arc/crunched.arc")
        }
        "tests/fixtures/arc/squashed.arc" => {
            include_bytes!("../../../tests/fixtures/arc/squashed.arc")
        }
        "tests/fixtures/arc/stored.arc" => {
            include_bytes!("../../../tests/fixtures/arc/stored.arc")
        }
        "tests/fixtures/arc/method1.arc" => {
            include_bytes!("../../../tests/fixtures/arc/method1.arc")
        }
        "tests/fixtures/arc/method5.arc" => {
            include_bytes!("../../../tests/fixtures/arc/method5.arc")
        }
        "tests/fixtures/arc/method6.arc" => {
            include_bytes!("../../../tests/fixtures/arc/method6.arc")
        }
        "tests/fixtures/arc/method7.arc" => {
            include_bytes!("../../../tests/fixtures/arc/method7.arc")
        }
        "tests/fixtures/arc/garbled.arc" => {
            include_bytes!("../../../tests/fixtures/arc/garbled.arc")
        }
        "tests/fixtures/arj/garbled.arj" => {
            include_bytes!("../../../tests/fixtures/arj/garbled.arj")
        }
        "tests/fixtures/arj/method1.arj" => {
            include_bytes!("../../../tests/fixtures/arj/method1.arj")
        }
        "tests/fixtures/arj/method2.arj" => {
            include_bytes!("../../../tests/fixtures/arj/method2.arj")
        }
        "tests/fixtures/arj/method3.arj" => {
            include_bytes!("../../../tests/fixtures/arj/method3.arj")
        }
        "tests/fixtures/arj/method4.arj" => {
            include_bytes!("../../../tests/fixtures/arj/method4.arj")
        }
        "tests/fixtures/arj/locked.arj" => {
            include_bytes!("../../../tests/fixtures/arj/locked.arj")
        }
        "tests/fixtures/arj/locked.a01" => {
            include_bytes!("../../../tests/fixtures/arj/locked.a01")
        }
        "tests/fixtures/arj/locked.a02" => {
            include_bytes!("../../../tests/fixtures/arj/locked.a02")
        }
        "tests/fixtures/arj/parts.arj" => {
            include_bytes!("../../../tests/fixtures/arj/parts.arj")
        }
        "tests/fixtures/arj/parts.a01" => {
            include_bytes!("../../../tests/fixtures/arj/parts.a01")
        }
        "tests/fixtures/arj/parts.a02" => {
            include_bytes!("../../../tests/fixtures/arj/parts.a02")
        }
        "tests/fixtures/chm/pages.chm" => {
            include_bytes!("../../../tests/fixtures/chm/pages.chm")
        }
        "tests/fixtures/installshield/v5/data1.hdr" => {
            include_bytes!("../../../tests/fixtures/installshield/v5/data1.hdr")
        }
        "tests/fixtures/installshield/v5/data1.cab" => {
            include_bytes!("../../../tests/fixtures/installshield/v5/data1.cab")
        }
        "tests/fixtures/installshield/v5/data2.cab" => {
            include_bytes!("../../../tests/fixtures/installshield/v5/data2.cab")
        }
        "tests/fixtures/installshield/v7/data1.hdr" => {
            include_bytes!("../../../tests/fixtures/installshield/v7/data1.hdr")
        }
        "tests/fixtures/installshield/v7/data1.cab" => {
            include_bytes!("../../../tests/fixtures/installshield/v7/data1.cab")
        }
        "tests/fixtures/installshield/v7/data2.cab" => {
            include_bytes!("../../../tests/fixtures/installshield/v7/data2.cab")
        }
        "tests/fixtures/installshield/v17/data1.hdr" => {
            include_bytes!("../../../tests/fixtures/installshield/v17/data1.hdr")
        }
        "tests/fixtures/installshield/v17/data1.cab" => {
            include_bytes!("../../../tests/fixtures/installshield/v17/data1.cab")
        }
        "tests/fixtures/installshield/v17/data2.cab" => {
            include_bytes!("../../../tests/fixtures/installshield/v17/data2.cab")
        }
        "tests/fixtures/installshield/setup/ISSetupStream.exe" => {
            include_bytes!("../../../tests/fixtures/installshield/setup/ISSetupStream.exe")
        }
        "tests/fixtures/installshield/setup/InstallShield.exe" => {
            include_bytes!("../../../tests/fixtures/installshield/setup/InstallShield.exe")
        }
        "tests/fixtures/installshield/setup/list.exe" => {
            include_bytes!("../../../tests/fixtures/installshield/setup/list.exe")
        }
        "tests/fixtures/installshield/setup/coded-list.exe" => {
            include_bytes!("../../../tests/fixtures/installshield/setup/coded-list.exe")
        }
        "tests/fixtures/installshield/setup/PackageForTheWeb.exe" => {
            include_bytes!("../../../tests/fixtures/installshield/setup/PackageForTheWeb.exe")
        }
        "tests/fixtures/installers/install4j.exe" => {
            include_bytes!("../../../tests/fixtures/installers/install4j.exe")
        }
        "tests/fixtures/installers/install4j.sh" => {
            include_bytes!("../../../tests/fixtures/installers/install4j.sh")
        }
        "tests/fixtures/installers/wise.exe" => {
            include_bytes!("../../../tests/fixtures/installers/wise.exe")
        }
        "tests/fixtures/installers/createinstall.exe" => {
            include_bytes!("../../../tests/fixtures/installers/createinstall.exe")
        }
        "tests/fixtures/installshield/demo.z" => {
            include_bytes!("../../../tests/fixtures/installshield/demo.z")
        }
        "tests/fixtures/installshield/medium.Z" => {
            include_bytes!("../../../tests/fixtures/installshield/medium.Z")
        }
        "tests/fixtures/installshield/stored.Z" => {
            include_bytes!("../../../tests/fixtures/installshield/stored.Z")
        }
        "tests/fixtures/mail/unicode.eml" => {
            include_bytes!("../../../tests/fixtures/mail/unicode.eml")
        }
        "tests/fixtures/mail/page.mht" => {
            include_bytes!("../../../tests/fixtures/mail/page.mht")
        }
        "tests/fixtures/mail/mailbox.mbox" => {
            include_bytes!("../../../tests/fixtures/mail/mailbox.mbox")
        }
        "tests/fixtures/mail/winmail.dat" => {
            include_bytes!("../../../tests/fixtures/mail/winmail.dat")
        }
        "tests/fixtures/thebat/messages.tbb" => {
            include_bytes!("../../../tests/fixtures/thebat/messages.tbb")
        }
        "tests/fixtures/libarchive-lha/test_read_format_lha_header0.lzh" => {
            include_bytes!(
                "../../../tests/fixtures/libarchive-lha/test_read_format_lha_header0.lzh"
            )
        }
        "tests/fixtures/mac-files/binhex.hqx" => {
            include_bytes!("../../../tests/fixtures/mac-files/binhex.hqx")
        }
        "tests/fixtures/mac-files/binhex-unnamed.hqx" => {
            include_bytes!("../../../tests/fixtures/mac-files/binhex-unnamed.hqx")
        }
        "tests/fixtures/asar/app.asar" => {
            include_bytes!("../../../tests/fixtures/asar/app.asar")
        }
        "tests/fixtures/asar/v3.0.asar" => {
            include_bytes!("../../../tests/fixtures/asar/v3.0.asar")
        }
        "tests/fixtures/asar/v3.2.asar" => {
            include_bytes!("../../../tests/fixtures/asar/v3.2.asar")
        }
        "tests/fixtures/outlook/ansi-permute.pst" => {
            include_bytes!("../../../tests/fixtures/outlook/ansi-permute.pst")
        }
        "tests/fixtures/outlook/large-pages.ost" => {
            include_bytes!("../../../tests/fixtures/outlook/large-pages.ost")
        }
        "tests/fixtures/outlook/unicode-cyclic.pst" => {
            include_bytes!("../../../tests/fixtures/outlook/unicode-cyclic.pst")
        }
        "tests/fixtures/outlook/unicode-permute.ost" => {
            include_bytes!("../../../tests/fixtures/outlook/unicode-permute.ost")
        }
        "tests/fixtures/outlook/unicode-permute.pst" => {
            include_bytes!("../../../tests/fixtures/outlook/unicode-permute.pst")
        }
        "tests/fixtures/game-engines/godot3.6.pck" => {
            include_bytes!("../../../tests/fixtures/game-engines/godot3.6.pck")
        }
        "tests/fixtures/game-engines/godot4.0.pck" => {
            include_bytes!("../../../tests/fixtures/game-engines/godot4.0.pck")
        }
        "tests/fixtures/game-engines/godot4.4.1.pck" => {
            include_bytes!("../../../tests/fixtures/game-engines/godot4.4.1.pck")
        }
        "tests/fixtures/game-engines/godot4.6.pck" => {
            include_bytes!("../../../tests/fixtures/game-engines/godot4.6.pck")
        }
        "tests/fixtures/game-engines/godot4.8.pck" => {
            include_bytes!("../../../tests/fixtures/game-engines/godot4.8.pck")
        }
        "tests/fixtures/game-engines/renpy1.rpi" => {
            include_bytes!("../../../tests/fixtures/game-engines/renpy1.rpi")
        }
        "tests/fixtures/game-engines/renpy1.rpa" => {
            include_bytes!("../../../tests/fixtures/game-engines/renpy1.rpa")
        }
        "tests/fixtures/game-engines/renpy2.rpa" => {
            include_bytes!("../../../tests/fixtures/game-engines/renpy2.rpa")
        }
        "tests/fixtures/game-engines/renpy3.rpa" => {
            include_bytes!("../../../tests/fixtures/game-engines/renpy3.rpa")
        }
        "tests/fixtures/game-engines/rpatool3.rpa" => {
            include_bytes!("../../../tests/fixtures/game-engines/rpatool3.rpa")
        }
        "tests/fixtures/game-engines/xp.rgssad" => {
            include_bytes!("../../../tests/fixtures/game-engines/xp.rgssad")
        }
        "tests/fixtures/game-engines/ace.rgss3a" => {
            include_bytes!("../../../tests/fixtures/game-engines/ace.rgss3a")
        }
        "tests/fixtures/game-engines/v1-zlib.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/v1-zlib.mpq")
        }
        "tests/fixtures/game-engines/v1-pkware.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/v1-pkware.mpq")
        }
        "tests/fixtures/game-engines/v1-imploded.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/v1-imploded.mpq")
        }
        "tests/fixtures/game-engines/v1-encrypted.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/v1-encrypted.mpq")
        }
        "tests/fixtures/game-engines/v1-languages.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/v1-languages.mpq")
        }
        "tests/fixtures/game-engines/v2-bzip2.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/v2-bzip2.mpq")
        }
        "tests/fixtures/game-engines/v2-single.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/v2-single.mpq")
        }
        "tests/fixtures/game-engines/v3-sparse.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/v3-sparse.mpq")
        }
        "tests/fixtures/game-engines/v4-zlib.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/v4-zlib.mpq")
        }
        "tests/fixtures/game-engines/starcraft2.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/starcraft2.mpq")
        }
        "tests/fixtures/game-engines/warcraft3.w3x" => {
            include_bytes!("../../../tests/fixtures/game-engines/warcraft3.w3x")
        }
        "tests/fixtures/game-engines/v1-huffman.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/v1-huffman.mpq")
        }
        "tests/fixtures/game-engines/v4-lzma.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/v4-lzma.mpq")
        }
        "tests/fixtures/game-engines/v1-sound.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/v1-sound.mpq")
        }
        "tests/fixtures/game-engines/v1-checksums.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/v1-checksums.mpq")
        }
        "tests/fixtures/game-engines/v2-checksums.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/v2-checksums.mpq")
        }
        "tests/fixtures/game-engines/v4-later.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/v4-later.mpq")
        }
        "tests/fixtures/game-engines/v3-packed.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/v3-packed.mpq")
        }
        "tests/fixtures/game-engines/v4-packed.mpq" => {
            include_bytes!("../../../tests/fixtures/game-engines/v4-packed.mpq")
        }
        "tests/fixtures/game-engines/unityfs-stored.bundle" => {
            include_bytes!("../../../tests/fixtures/game-engines/unityfs-stored.bundle")
        }
        "tests/fixtures/game-engines/unityfs-lz4.bundle" => {
            include_bytes!("../../../tests/fixtures/game-engines/unityfs-lz4.bundle")
        }
        "tests/fixtures/game-engines/unityfs-lzma.bundle" => {
            include_bytes!("../../../tests/fixtures/game-engines/unityfs-lzma.bundle")
        }
        "tests/fixtures/game-engines/unityfs-v6-aligned.bundle" => {
            include_bytes!("../../../tests/fixtures/game-engines/unityfs-v6-aligned.bundle")
        }
        "tests/fixtures/game-engines/unityfs-v7.bundle" => {
            include_bytes!("../../../tests/fixtures/game-engines/unityfs-v7.bundle")
        }
        "tests/fixtures/game-engines/unityfs-v8.bundle" => {
            include_bytes!("../../../tests/fixtures/game-engines/unityfs-v8.bundle")
        }
        "tests/fixtures/game-engines/unityfs-zstd.bundle" => {
            include_bytes!("../../../tests/fixtures/game-engines/unityfs-zstd.bundle")
        }
        "tests/fixtures/game-engines/old.unityraw" => {
            include_bytes!("../../../tests/fixtures/game-engines/old.unityraw")
        }
        "tests/fixtures/game-engines/old.unity3d" => {
            include_bytes!("../../../tests/fixtures/game-engines/old.unity3d")
        }
        "tests/fixtures/game-engines/old-levels.unity3d" => {
            include_bytes!("../../../tests/fixtures/game-engines/old-levels.unity3d")
        }
        "tests/fixtures/game-engines/web.data" => {
            include_bytes!("../../../tests/fixtures/game-engines/web.data")
        }
        "tests/fixtures/mac-files/binhex-no-rle.hqx" => {
            include_bytes!("../../../tests/fixtures/mac-files/binhex-no-rle.hqx")
        }
        "tests/fixtures/mac-files/macbinary1.bin" => {
            include_bytes!("../../../tests/fixtures/mac-files/macbinary1.bin")
        }
        "tests/fixtures/mac-files/macbinary2.bin" => {
            include_bytes!("../../../tests/fixtures/mac-files/macbinary2.bin")
        }
        "tests/fixtures/mac-files/macbinary3-macroman.bin" => {
            include_bytes!("../../../tests/fixtures/mac-files/macbinary3-macroman.bin")
        }
        "tests/fixtures/mac-files/applesingle.as" => {
            include_bytes!("../../../tests/fixtures/mac-files/applesingle.as")
        }
        "tests/fixtures/mac-files/appledouble.ad" => {
            include_bytes!("../../../tests/fixtures/mac-files/appledouble.ad")
        }
        "tests/fixtures/lhasa-lha/lh1.lzh" => {
            include_bytes!("../../../tests/fixtures/lhasa-lha/lh1.lzh")
        }
        "tests/fixtures/lhasa-lha/lh4.lzh" => {
            include_bytes!("../../../tests/fixtures/lhasa-lha/lh4.lzh")
        }
        "tests/fixtures/lhasa-lha/lhx.lzh" => {
            include_bytes!("../../../tests/fixtures/lhasa-lha/lhx.lzh")
        }
        "tests/fixtures/lhasa-lha/lhark.lzh" => {
            include_bytes!("../../../tests/fixtures/lhasa-lha/lhark.lzh")
        }
        "tests/fixtures/lhasa-lha/lzs.lzs" => {
            include_bytes!("../../../tests/fixtures/lhasa-lha/lzs.lzs")
        }
        "tests/fixtures/lhasa-lha/lz4.lzs" => {
            include_bytes!("../../../tests/fixtures/lhasa-lha/lz4.lzs")
        }
        "tests/fixtures/lhasa-lha/lz5.lzs" => {
            include_bytes!("../../../tests/fixtures/lhasa-lha/lz5.lzs")
        }
        "tests/fixtures/lhasa-lha/pm0.pma" => {
            include_bytes!("../../../tests/fixtures/lhasa-lha/pm0.pma")
        }
        "tests/fixtures/lhasa-lha/pm1.pma" => {
            include_bytes!("../../../tests/fixtures/lhasa-lha/pm1.pma")
        }
        "tests/fixtures/lhasa-lha/comment.pma" => {
            include_bytes!("../../../tests/fixtures/lhasa-lha/comment.pma")
        }
        "tests/fixtures/lhasa-lha/maclha-level0.lzh" => {
            include_bytes!("../../../tests/fixtures/lhasa-lha/maclha-level0.lzh")
        }
        "tests/fixtures/lhasa-lha/maclha-level1.lzh" => {
            include_bytes!("../../../tests/fixtures/lhasa-lha/maclha-level1.lzh")
        }
        "tests/fixtures/lhasa-lha/amiga-folder.lzh" => {
            include_bytes!("../../../tests/fixtures/lhasa-lha/amiga-folder.lzh")
        }
        "tests/fixtures/lhasa-lha/amiga-level2.lzh" => {
            include_bytes!("../../../tests/fixtures/lhasa-lha/amiga-level2.lzh")
        }
        "tests/fixtures/stuffit/classic.sit" => {
            include_bytes!("../../../tests/fixtures/stuffit/classic.sit")
        }
        "tests/fixtures/stuffit/stuffit5.sit" => {
            include_bytes!("../../../tests/fixtures/stuffit/stuffit5.sit")
        }
        "tests/fixtures/stuffit/stuffit5-windows.sit" => {
            include_bytes!("../../../tests/fixtures/stuffit/stuffit5-windows.sit")
        }
        "tests/fixtures/stuffit/classic-password.sit" => {
            include_bytes!("../../../tests/fixtures/stuffit/classic-password.sit")
        }
        "tests/fixtures/object-views/bitmap.bin" => {
            include_bytes!("../../../tests/fixtures/object-views/bitmap.bin")
        }
        "tests/fixtures/object-views/linux.bin" => {
            include_bytes!("../../../tests/fixtures/object-views/linux.bin")
        }
        "tests/fixtures/disk/fat12.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/fat12.img.gz")
        }
        "tests/fixtures/disk/fat16.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/fat16.img.gz")
        }
        "tests/fixtures/disk/fat32.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/fat32.img.gz")
        }
        "tests/fixtures/disk/exfat.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/exfat.img.gz")
        }
        "tests/fixtures/disk/ntfs.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/ntfs.img.gz")
        }
        "tests/fixtures/disk/ext2-1024.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/ext2-1024.img.gz")
        }
        "tests/fixtures/disk/ext3-1024.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/ext3-1024.img.gz")
        }
        "tests/fixtures/disk/ext4-1024.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/ext4-1024.img.gz")
        }
        "tests/fixtures/disk/xfs-4.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/xfs-4.img.gz")
        }
        "tests/fixtures/disk/btrfs-cards.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/btrfs-cards.img.gz")
        }
        "tests/fixtures/disk/lvm-single.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/lvm-single.img.gz")
        }
        "tests/fixtures/disk/hfs.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/hfs.img.gz")
        }
        "tests/fixtures/disk/hfsplus.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/hfsplus.img.gz")
        }
        "tests/fixtures/disk/hfs-wrapper.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/hfs-wrapper.img.gz")
        }
        "tests/fixtures/disk/hfsx.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/hfsx.img.gz")
        }
        "tests/fixtures/disk/apfs.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/apfs.img.gz")
        }
        "tests/fixtures/disk/apfs-snapshots.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/apfs-snapshots.img.gz")
        }
        "tests/fixtures/disk/vdi-dynamic.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/vdi-dynamic.img.gz")
        }
        "tests/fixtures/disk/vdi-fixed.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/vdi-fixed.img.gz")
        }
        "tests/fixtures/disk/vhd-dynamic.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/vhd-dynamic.img.gz")
        }
        "tests/fixtures/disk/vhd-fixed.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/vhd-fixed.img.gz")
        }
        "tests/fixtures/disk/qcow-v1.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/qcow-v1.img.gz")
        }
        "tests/fixtures/disk/qcow2-v2.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/qcow2-v2.img.gz")
        }
        "tests/fixtures/disk/qcow2-v3.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/qcow2-v3.img.gz")
        }
        "tests/fixtures/disk/vmdk-sparse.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/vmdk-sparse.img.gz")
        }
        "tests/fixtures/disk/vhdx-dynamic.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/vhdx-dynamic.img.gz")
        }
        "tests/fixtures/disk/vhdx-fixed.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/vhdx-fixed.img.gz")
        }
        "tests/fixtures/disk/optical-rock-ridge-joliet.iso.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/optical-rock-ridge-joliet.iso.gz")
        }
        "tests/fixtures/disk/optical-hdiutil-udf150.iso.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/optical-hdiutil-udf150.iso.gz")
        }
        "tests/fixtures/disk/optical-newfs-udf250.img.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/optical-newfs-udf250.img.gz")
        }
        "tests/fixtures/disk/udro.dmg" => {
            include_bytes!("../../../tests/fixtures/disk/udro.dmg")
        }
        "tests/fixtures/disk/udzo.dmg" => {
            include_bytes!("../../../tests/fixtures/disk/udzo.dmg")
        }
        "tests/fixtures/disk/udbz.dmg" => {
            include_bytes!("../../../tests/fixtures/disk/udbz.dmg")
        }
        "tests/fixtures/disk/ulfo.dmg" => {
            include_bytes!("../../../tests/fixtures/disk/ulfo.dmg")
        }
        "tests/fixtures/disk/ulmo.dmg" => {
            include_bytes!("../../../tests/fixtures/disk/ulmo.dmg")
        }
        "tests/fixtures/disk/little.cramfs" => {
            include_bytes!("../../../tests/fixtures/disk/little.cramfs")
        }
        "tests/fixtures/disk/big.cramfs" => {
            include_bytes!("../../../tests/fixtures/disk/big.cramfs")
        }
        "tests/fixtures/disk/fragment.sqfs" => {
            include_bytes!("../../../tests/fixtures/disk/fragment.sqfs")
        }
        "tests/fixtures/disk/stored.sqfs" => {
            include_bytes!("../../../tests/fixtures/disk/stored.sqfs")
        }
        "tests/fixtures/disk/export.sqfs" => {
            include_bytes!("../../../tests/fixtures/disk/export.sqfs")
        }
        "tests/fixtures/disk/squashfs/xz-x86.sqfs" => {
            include_bytes!("../../../tests/fixtures/disk/squashfs/xz-x86.sqfs")
        }
        "tests/fixtures/disk/squashfs/zstd.sqfs" => {
            include_bytes!("../../../tests/fixtures/disk/squashfs/zstd.sqfs")
        }
        "tests/fixtures/disk/squashfs/lzo.sqfs" => {
            include_bytes!("../../../tests/fixtures/disk/squashfs/lzo.sqfs")
        }
        "tests/fixtures/disk/squashfs/lz4.sqfs" => {
            include_bytes!("../../../tests/fixtures/disk/squashfs/lz4.sqfs")
        }
        "tests/fixtures/disk/squashfs/lzma.sqfs" => {
            include_bytes!("../../../tests/fixtures/disk/squashfs/lzma.sqfs")
        }
        "tests/fixtures/disk/squashfs/tar2sqfs.sqfs" => {
            include_bytes!("../../../tests/fixtures/disk/squashfs/tar2sqfs.sqfs")
        }
        "tests/fixtures/disk/linked/zlib.qcow2.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/linked/zlib.qcow2.gz")
        }
        "tests/fixtures/disk/linked/zstd.qcow2.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/linked/zstd.qcow2.gz")
        }
        "tests/fixtures/disk/linked/stream.vmdk.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/linked/stream.vmdk.gz")
        }
        "tests/fixtures/disk/tables/isohybrid.iso.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/tables/isohybrid.iso.gz")
        }
        "tests/fixtures/disk/mbr-extended.img" => {
            include_bytes!("../../../tests/fixtures/disk/mbr-extended.img")
        }
        "tests/fixtures/disk/gpt-512.img" => {
            include_bytes!("../../../tests/fixtures/disk/gpt-512.img")
        }
        "tests/fixtures/disk/apple.img" => {
            include_bytes!("../../../tests/fixtures/disk/apple.img")
        }
        "tests/fixtures/firmware/notes.ihex" => {
            include_bytes!("../../../tests/fixtures/firmware/notes.ihex")
        }
        "tests/fixtures/firmware/nested.fv" => {
            include_bytes!("../../../tests/fixtures/firmware/nested.fv")
        }
        "tests/fixtures/apple-archive/plain.aar" => {
            include_bytes!("../../../tests/fixtures/apple-archive/plain.aar")
        }
        "tests/fixtures/inno/encrypted.bin" => {
            include_bytes!("../../../tests/fixtures/inno/encrypted.bin")
        }
        "tests/fixtures/inno/solid-zip.bin" => {
            include_bytes!("../../../tests/fixtures/inno/solid-zip.bin")
        }
        "tests/fixtures/nsis/solid-lzma.bin" => {
            include_bytes!("../../../tests/fixtures/nsis/solid-lzma.bin")
        }
        "tests/fixtures/disk/optical-cue-bare.cue.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/optical-cue-bare.cue.gz")
        }
        "tests/fixtures/disk/optical-cue-bare.bin.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/optical-cue-bare.bin.gz")
        }
        "tests/fixtures/disk/optical-nrg-tao.nrg.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/optical-nrg-tao.nrg.gz")
        }
        "tests/fixtures/disk/optical-mds-sessions.mds.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/optical-mds-sessions.mds.gz")
        }
        "tests/fixtures/disk/optical-mds-sessions.mdf.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/optical-mds-sessions.mdf.gz")
        }
        "tests/fixtures/disk/optical-isz-zlib.isz.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/optical-isz-zlib.isz.gz")
        }
        "tests/fixtures/disk/optical-sessions-genisoimage.iso.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/optical-sessions-genisoimage.iso.gz")
        }
        "tests/fixtures/disk/optical-cue-mode1.bin.gz#disk" => {
            include_bytes!("../../../tests/fixtures/disk/optical-cue-mode1.bin.gz")
        }
        "tests/fixtures/wim/none.wim.gz#disk" => {
            include_bytes!("../../../tests/fixtures/wim/none.wim.gz")
        }
        "tests/fixtures/wim/xpress-32k.wim.gz#disk" => {
            include_bytes!("../../../tests/fixtures/wim/xpress-32k.wim.gz")
        }
        "tests/fixtures/wim/lzx-32k.wim.gz#disk" => {
            include_bytes!("../../../tests/fixtures/wim/lzx-32k.wim.gz")
        }
        "tests/fixtures/wim/lzms-128k.wim.gz#disk" => {
            include_bytes!("../../../tests/fixtures/wim/lzms-128k.wim.gz")
        }
        "tests/fixtures/wim/two-images.wim.gz#disk" => {
            include_bytes!("../../../tests/fixtures/wim/two-images.wim.gz")
        }
        "tests/fixtures/wim/solid-lzms.esd.gz#disk" => {
            include_bytes!("../../../tests/fixtures/wim/solid-lzms.esd.gz")
        }
        "tests/fixtures/wim/split.swm.gz#disk" => {
            include_bytes!("../../../tests/fixtures/wim/split.swm.gz")
        }
        "tests/fixtures/wim/split2.swm.gz#disk" => {
            include_bytes!("../../../tests/fixtures/wim/split2.swm.gz")
        }
        "tests/fixtures/wim/split3.swm.gz#disk" => {
            include_bytes!("../../../tests/fixtures/wim/split3.swm.gz")
        }
        _ => return Err(format!("unregistered file-backed fixture {source}").into()),
    };
    if !source.ends_with(".gz#disk") {
        return Ok(bytes.to_vec());
    }
    use std::io::Read;
    let mut disk = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .take((64 << 20) + 1)
        .read_to_end(&mut disk)?;
    if disk.len() > 64 << 20 {
        return Err(format!("{source} exceeds the disk fixture limit").into());
    }
    Ok(disk)
}

/// The files a manifest fixture names beside it, held to their digests.
fn sidecars(fixture: &Value, source: &str) -> Result<Vec<(String, Vec<u8>)>> {
    let Some(list) = fixture.get("sidecars") else {
        return Ok(Vec::new());
    };
    let list = list
        .as_array()
        .ok_or_else(|| format!("{source}: sidecars is not a list"))?;
    list.iter()
        .map(|sidecar| {
            let (Some(name), Some(from), Some(digest)) = (
                sidecar["name"].as_str(),
                sidecar["source"].as_str(),
                sidecar["sha256"].as_str(),
            ) else {
                return Err(format!("{source}: malformed sidecar {sidecar}").into());
            };
            let bytes = file_backed(from)?;
            if sha256(&bytes) != digest {
                return Err(
                    format!("{source}: the sidecar {name} differs from {MANIFEST_PATH}").into(),
                );
            }
            Ok((name.to_owned(), bytes))
        })
        .collect()
}

fn manifest_reference(fixture: &Value, source: &str, bytes: Vec<u8>) -> Result<Reference> {
    let field = |key: &str| {
        fixture[key]
            .as_str()
            .ok_or_else(|| format!("{source}: fixture has no {key}"))
    };
    let format = field("format")?;
    let label = field("id")?
        .strip_prefix(&format!("{format}/"))
        .ok_or_else(|| format!("{source}: fixture id does not match {format}"))?;
    let provider = match field("provider")? {
        "container-rs" => "container-rs",
        "package-rs" => "package-rs",
        "cab-rs" => "cab-rs",
        "wim-rs" => "wim-rs",
        "compound-rs" => "compound-rs",
        "object-views-rs" => "object-views-rs",
        "disk-images-rs" => "disk-images-rs",
        "mail-rs" => "mail-rs",
        "mac-files-rs" => "mac-files-rs",
        "stuffit-rs" => "stuffit-rs",
        "lha-rs" => "lha-rs",
        "arj-rs" => "arj-rs",
        "chm-rs" => "chm-rs",
        "installshield-rs" => "installshield-rs",
        "installers-rs" => "installers-rs",
        "game-archives-rs" => "game-archives-rs",
        "engines-rs" => "engines-rs",
        "asar-rs" => "asar-rs",
        "arc-rs" => "arc-rs",
        "ace-rs" => "ace-rs",
        provider => return Err(format!("{source}: unexpected provider {provider}").into()),
    };
    let check = match field("test")? {
        "verified" => Check::Verified,
        "unverified" => Check::Unverified,
        outcome => return Err(format!("{source}: unexpected test result {outcome}").into()),
    };
    let mut tree = Tree::new();
    let mut unextracted = BTreeMap::new();
    let entries = fixture["entries"]
        .as_array()
        .ok_or_else(|| format!("{source}: fixture has no entries"))?;
    for entry in entries {
        let path = entry["path"]
            .as_str()
            .ok_or_else(|| format!("{source}: entry has no path"))?;
        let member = match entry["kind"].as_str() {
            Some("file") => Member::File {
                size: entry["size"]
                    .as_u64()
                    .ok_or_else(|| format!("{source}: {path} has no size"))?,
                sha256: entry["sha256"]
                    .as_str()
                    .ok_or_else(|| format!("{source}: {path} has no digest"))?
                    .to_owned(),
            },
            Some("directory") => Member::Directory,
            Some("symlink") => {
                unextracted.insert(path.to_owned(), "symlink");
                continue;
            }
            Some("special") => {
                unextracted.insert(path.to_owned(), "special");
                continue;
            }
            _ => return Err(format!("{source}: unexpected kind for {path}").into()),
        };
        if tree.insert(path.to_owned(), member).is_some() {
            return Err(format!("{source}: {path} is listed twice").into());
        }
    }
    Ok(Reference {
        name: field("name")?.to_owned(),
        label: label.to_owned(),
        source: source.to_owned(),
        bytes,
        sidecars: Vec::new(),
        password: None,
        names_encrypted: false,
        provider,
        format: format.to_owned(),
        creator: String::new(),
        tree,
        unextracted,
        check,
        sizes_listed: format != "installshield-setup",
        explicit: false,
    })
}

/// A manifest fixture is one file, with the sidecars it names, such as a
/// CUE sheet's BIN file. The native package cases also open MakeCab sets
/// from the second volume. The corpus records
/// the member digests for the whole set under its first volume name.
fn cabinet_set_references() -> Result<Vec<Reference>> {
    let corpus = corpus(CAB_CORPUS);
    let version = corpus
        .comments
        .iter()
        .find_map(|line| line.strip_prefix("tool windows makecab.exe "))
        .ok_or("the CAB corpus does not name its MakeCab version")?;
    [
        ("stored-set", "none-set", 2),
        ("mszip-set", "mszip-set", 3),
        ("lzx-set", "lzx-set", 3),
    ]
    .into_iter()
    .map(|(label, stem, count)| {
        let mut parts = Vec::new();
        for part in 1..=count {
            let name = format!("{stem}{part}.cab");
            let row = corpus
                .rows
                .iter()
                .find(|row| row.first() == Some(&name.as_str()))
                .ok_or_else(|| format!("{CAB_CORPUS_PATH}: no fixture {name}"))?;
            let [_, hex] = row.as_slice() else {
                return Err(format!("{CAB_CORPUS_PATH}: malformed row {name}").into());
            };
            parts.push((name, decode_hex(hex)?));
        }
        let (name, bytes) = parts.remove(1);
        let prefix = format!("expect {stem}1.cab ");
        let mut tree = Tree::new();
        for member in corpus
            .comments
            .iter()
            .filter_map(|line| line.strip_prefix(&prefix))
        {
            let fields: Vec<_> = member.splitn(3, ' ').collect();
            let [size, digest, path] = fields.as_slice() else {
                return Err(format!("{CAB_CORPUS_PATH}: malformed expectation {member}").into());
            };
            let path: String = serde_json::from_str(path)?;
            let file = Member::File {
                size: size.parse()?,
                sha256: (*digest).to_owned(),
            };
            if tree.insert(path.clone(), file).is_some() {
                return Err(format!("{CAB_CORPUS_PATH}: {path} occurs twice in {stem}").into());
            }
        }
        if tree.is_empty() {
            return Err(format!("{CAB_CORPUS_PATH}: no expected files for {stem}").into());
        }
        Ok(Reference {
            source: format!("{CAB_CORPUS_PATH}#{name}"),
            name,
            label: label.to_owned(),
            bytes,
            sidecars: parts,
            password: None,
            names_encrypted: false,
            provider: "cab-rs",
            format: "cab".to_owned(),
            creator: format!("Windows MakeCab {version}"),
            tree,
            unextracted: BTreeMap::new(),
            check: Check::Verified,
            sizes_listed: true,
            explicit: false,
        })
    })
    .collect()
}

pub(crate) fn references() -> Result<Vec<Reference>> {
    let mut references = tar_references()?;
    references.extend(stream_references()?);
    references.extend(rar_references()?);
    let manifest: Value = serde_json::from_str(MANIFEST)?;
    let fixtures = manifest["fixtures"]
        .as_array()
        .ok_or_else(|| format!("{MANIFEST_PATH} has no fixtures"))?;
    let negative = manifest["negative"]
        .as_array()
        .ok_or_else(|| format!("{MANIFEST_PATH} has no negative cases"))?;
    references.extend(corpus_references(
        fixtures,
        PACKAGE_CORPUS_PATH,
        PACKAGE_CORPUS,
    )?);
    references.extend(corpus_references(fixtures, CAB_CORPUS_PATH, CAB_CORPUS)?);
    for fixture in fixtures.iter().filter(|row| {
        matches!(
            row["provider"].as_str(),
            Some(
                "wim-rs"
                    | "compound-rs"
                    | "object-views-rs"
                    | "disk-images-rs"
                    | "mail-rs"
                    | "mac-files-rs"
                    | "stuffit-rs"
                    | "lha-rs"
                    | "arj-rs"
                    | "chm-rs"
                    | "installshield-rs"
                    | "installers-rs"
                    | "game-archives-rs"
                    | "engines-rs"
                    | "asar-rs"
                    | "arc-rs"
                    | "ace-rs"
            )
        ) || matches!(row["format"].as_str(), Some("nsis" | "inno" | "aar"))
    }) {
        let source = fixture["source"]
            .as_str()
            .ok_or("missing file-backed source")?;
        let input = file_backed(source)?;
        let mut reference = manifest_reference(fixture, source, input)?;
        reference.sidecars = sidecars(fixture, source)?;
        reference.password = fixture["password"].as_str().map(Into::into);
        // An installer refuses a wrong password too, but lists its files
        // without one.
        reference.names_encrypted = reference.password.is_some()
            && reference.format != "inno"
            && negative.iter().any(|case| {
                case["from"] == fixture["id"]
                    && case["category"] == "wrong_password"
                    && case["expect"]["operation"] == "detect"
            });
        if reference.format == "pdf" && reference.password.is_some() {
            reference.sizes_listed = false;
        }
        references.push(reference);
    }
    // Each packaged read uses the same bytes and creator as the manifest.
    for reference in &mut references {
        let id = format!("{}/{}", reference.format, reference.label);
        let entry = fixtures
            .iter()
            .find(|entry| entry["id"] == id.as_str())
            .ok_or_else(|| format!("{MANIFEST_PATH} has no fixture {id}"))?;
        if entry["input_sha256"] != sha256(&reference.bytes).as_str() {
            return Err(format!(
                "{id}: the bytes from {} differ from {MANIFEST_PATH}",
                reference.source
            )
            .into());
        }
        let (Some(name), Some(version)) = (
            entry["creator"]["name"].as_str(),
            entry["creator"]["version"].as_str(),
        ) else {
            return Err(format!("{MANIFEST_PATH}: {id} names no creator").into());
        };
        reference.creator = format!("{name} {version}");
        reference.explicit = entry["entry_point"] == "explicit";
    }
    references.extend(cabinet_set_references()?);
    Ok(references)
}

/// The operations each reference fixture goes through, by the format
/// records' operation names.
const READ_OPERATIONS: [&str; 3] = ["list", "test", "raw_extract"];

/// A case as the evidence must record it: id, provider, format,
/// operation, fixture, input digest and exit code. The run and the
/// release check both derive their cases from here.
#[derive(Debug)]
pub(crate) struct Planned {
    pub id: String,
    pub provider: &'static str,
    pub format: String,
    pub operation: &'static str,
    pub fixture: Option<String>,
    pub input_sha256: String,
    pub exit_code: i32,
    pub write: Option<&'static Write>,
}

impl Planned {
    /// The digest of the case's definition, as the manifest's harness
    /// records the digest of its entry.
    pub(crate) fn case_sha256(&self) -> String {
        sha256(
            json!({
                "id": self.id,
                "provider": self.provider,
                "format": self.format,
                "operation": self.operation,
                "fixture": self.fixture,
                "input_sha256": self.input_sha256,
                "exit_code": self.exit_code,
            })
            .to_string()
            .as_bytes(),
        )
    }
}

/// Every input to the plan is compiled into xtask. Keep only the cases
/// and their digests after computing them once, so validating multiple
/// targets does not repeatedly inflate entire file system images.
fn plan() -> Result<&'static [Planned]> {
    static PLAN: std::sync::OnceLock<std::result::Result<Vec<Planned>, String>> =
        std::sync::OnceLock::new();
    match PLAN.get_or_init(|| build_plan().map_err(|error| error.to_string())) {
        Ok(cases) => Ok(cases),
        Err(message) => Err(message.clone().into()),
    }
}

fn build_plan() -> Result<Vec<Planned>> {
    let mut cases = Vec::new();
    for reference in references()? {
        let input = reference.input_sha256();
        for operation in READ_OPERATIONS {
            cases.push(Planned {
                id: format!("{}/{}/{operation}", reference.format, reference.label),
                provider: reference.provider,
                format: reference.format.clone(),
                operation,
                fixture: Some(reference.source.clone()),
                input_sha256: input.clone(),
                exit_code: if operation == "test" {
                    reference.check.exit_code()
                } else {
                    0
                },
                write: None,
            });
        }
    }
    let archive_input = tree_digest(&tree_of(&write_inputs()));
    let stream_digest = sha256(&stream_input());
    for write in &WRITES {
        cases.push(Planned {
            id: write.id(),
            provider: write.provider,
            format: write.format.to_owned(),
            operation: "create",
            fixture: None,
            input_sha256: if write.single_input() {
                stream_digest.clone()
            } else {
                archive_input.clone()
            },
            exit_code: 0,
            write: Some(write),
        });
    }
    Ok(cases)
}

/// One digest for a tree: each member's path, kind and content digest in
/// path order.
pub(crate) fn tree_digest(tree: &Tree) -> String {
    let mut hash = Sha256::new();
    for (path, member) in tree {
        match member {
            Member::Directory => hash.update(format!("{path}\0directory\n")),
            Member::File { size, sha256 } => hash.update(format!("{path}\0{size}\0{sha256}\n")),
        }
    }
    format!("{:x}", hash.finalize())
}

/// A created archive, for the independent readers.
pub(crate) struct Created {
    pub case: usize,
    pub write: &'static Write,
    pub bytes: Vec<u8>,
}

pub(crate) struct Run {
    pub cases: Vec<Value>,
    pub created: Vec<Created>,
}

struct Cli<'a> {
    program: PathBuf,
    work: &'a Path,
    sequence: usize,
}

struct Output {
    code: i32,
    stdout: Vec<u8>,
    milliseconds: u128,
}

impl Cli<'_> {
    /// Run the packaged CLI with an empty `PATH`, so no helper program can
    /// stand in for a bundled backend.
    fn run(&mut self, arguments: &[&str], expected: i32) -> Result<Output> {
        self.run_with(arguments, None, expected)
    }

    /// `password` goes to the standard input.
    fn run_with(
        &mut self,
        arguments: &[&str],
        password: Option<&str>,
        expected: i32,
    ) -> Result<Output> {
        self.sequence += 1;
        let name = format!("case-{:03}", self.sequence);
        let input = match password {
            Some(password) => {
                let path = self.work.join(format!("{name}.stdin"));
                fs::write(&path, format!("{password}\n"))?;
                Stdio::from(fs::File::open(path)?)
            }
            None => Stdio::null(),
        };
        let mut command = Command::new(&self.program);
        command.env("PATH", "").args(arguments);
        let started = Instant::now();
        let (status, stdout, stderr) =
            super::run_bounded_with(self.work, &name, &mut command, input)?;
        let milliseconds = started.elapsed().as_millis();
        let code = status.code().unwrap_or(-1);
        if code != expected || !stderr.is_empty() {
            return Err(format!(
                "packaged CLI {arguments:?} exited {status}, expected {expected}; {}",
                String::from_utf8_lossy(&stderr)
            )
            .into());
        }
        Ok(Output {
            code,
            stdout,
            milliseconds,
        })
    }
}

/// Run every case from the unpacked bundle at `bundle`.
pub(crate) fn run(bundle: &Path, cli: &str) -> Result<Run> {
    let work = bundle.join(WORK);
    fs::create_dir(&work)?;
    let mut runner = Cli {
        program: bundle.join(cli),
        work: &work,
        sequence: 0,
    };
    let mut cases = Vec::new();
    let planned = plan()?;
    let mut plan = planned.iter();
    for reference in references()? {
        for (name, bytes) in reference.inputs() {
            fs::write(work.join(name), bytes)?;
        }
        let context = |operation: &str| {
            format!(
                "{} ({}, made by {}): packaged {operation}",
                reference.label, reference.source, reference.creator
            )
        };
        let mut listed = BTreeMap::new();
        let mut file_ids: Vec<String> = Vec::new();
        for operation in READ_OPERATIONS {
            let case = plan.next().ok_or("conformance plan ended early")?;
            let destination = format!("x-{}", case_slug(&case.id));
            let mut arguments = match operation {
                "list" => vec!["list", &reference.name, "--json"],
                "test" => vec!["test", &reference.name, "--json"],
                _ => vec![
                    "extract",
                    &reference.name,
                    "--output",
                    &destination,
                    "--apple-double",
                    "keep",
                    "--json",
                ],
            };
            if reference.explicit {
                arguments.extend(["--open-as", reference.format.as_str()]);
            }
            if operation == "raw_extract" && !reference.unextracted.is_empty() {
                if file_ids.is_empty() {
                    return Err(
                        format!("{}: no regular files to extract", context(operation)).into(),
                    );
                }
                // Compare regular file bytes without a symlink privilege
                // requirement or any attempt to create a device or FIFO.
                for id in &file_ids {
                    arguments.extend(["--entry", id.as_str()]);
                }
            }
            // Without it, a list shows that the names are readable.
            let password = reference
                .password
                .as_deref()
                .filter(|_| operation != "list" || reference.names_encrypted);
            if password.is_some() {
                arguments.push("--password-stdin");
            }
            let output = runner
                .run_with(&arguments, password, case.exit_code)
                .map_err(|error| format!("{}: {error}", context(operation)))?;
            let record = case_record(case, &arguments, &output, &reference.creator);
            let value: Value = serde_json::from_slice(&output.stdout)?;
            match operation {
                "list" => check_listing(
                    &value,
                    &reference.tree,
                    &reference.unextracted,
                    reference.sizes_listed,
                )
                .map(|entries| {
                    listed = entries;
                    if !reference.unextracted.is_empty() {
                        file_ids = selected_without_links(
                            &listed,
                            &reference.tree,
                            &reference.unextracted,
                        );
                    }
                }),
                "test" => check_test(&value, &listed, reference.check),
                _ => check_extraction(
                    &value,
                    &work.join(&destination),
                    &with_parent_directories(&without_link_folders(
                        &reference.tree,
                        &reference.unextracted,
                    )),
                ),
            }
            .map_err(|error| format!("{}: {error}", context(operation)))?;
            for (name, bytes) in reference.inputs() {
                if super::read_small(&work.join(name), bytes.len() as u64)?.as_slice() != bytes {
                    return Err(format!("{}: fixture {name} changed", context(operation)).into());
                }
            }
            cases.push(record);
        }
    }
    let mut created = Vec::new();
    write_disk_inputs(&work)?;
    for case in plan {
        let write = case.write.ok_or("a read case after the writes")?;
        let input = if write.single_input() {
            STREAM_INPUT
        } else {
            WRITE_ROOT
        };
        let arguments = [
            "create",
            "--format",
            write.argument,
            "--json",
            "--",
            write.output,
            input,
        ];
        let context = format!("packaged create --format {}", write.argument);
        let output = runner
            .run(&arguments, 0)
            .map_err(|error| format!("{context}: {error}"))?;
        let tree = expected_tree(write);
        check_creation(&serde_json::from_slice(&output.stdout)?, write, &tree)
            .map_err(|error| format!("{context}: {error}"))?;
        let path = work.join(write.output);
        let bytes = super::read_small(&path, 16 * 1024 * 1024)?;
        // The CLI reads its own archive back. This is not independent
        // evidence; the readers of --conformance-evidence are.
        let destination = format!("x-{}", case_slug(&case.id));
        let mut listed = BTreeMap::new();
        for (operation, arguments, expected) in [
            ("list", vec!["list", write.output, "--json"], 0),
            (
                "test",
                vec!["test", write.output, "--json"],
                write.check.exit_code(),
            ),
            (
                "raw_extract",
                vec!["extract", write.output, "--output", &destination, "--json"],
                0,
            ),
        ] {
            let read = runner
                .run(&arguments, expected)
                .map_err(|error| format!("{context}, then {operation}: {error}"))?;
            let value: Value = serde_json::from_slice(&read.stdout)?;
            match operation {
                "list" => check_listing(&value, &tree, &BTreeMap::new(), !write.stream())
                    .map(|entries| listed = entries),
                "test" => check_test(&value, &listed, write.check),
                _ => check_extraction(&value, &work.join(&destination), &tree),
            }
            .map_err(|error| format!("{context}, then {operation}: {error}"))?;
        }
        let mut record = case_record(
            case,
            &arguments,
            &output,
            &format!("packaged afc {}", super::VERSION),
        );
        record["created_sha256"] = json!(sha256(&bytes));
        record["created_bytes"] = json!(bytes.len());
        record["round_trip"] = json!(READ_OPERATIONS);
        record["independent_reader"] = json!({"outcome": "not_run"});
        created.push(Created {
            case: cases.len(),
            write,
            bytes,
        });
        cases.push(record);
    }
    Ok(Run { cases, created })
}

fn case_slug(id: &str) -> String {
    let digest = sha256(id.as_bytes());
    digest[..12].to_owned()
}

fn case_record(case: &Planned, arguments: &[&str], output: &Output, creator: &str) -> Value {
    json!({
        "id": case.id,
        "provider": case.provider,
        "format": case.format,
        "operation": case.operation,
        "fixture": case.fixture,
        "input_sha256": case.input_sha256,
        "case_sha256": case.case_sha256(),
        "creator": creator,
        "arguments": arguments,
        "empty_path": true,
        "exit_code": output.code,
        "stdout_sha256": sha256(&output.stdout),
        "elapsed_ms": output.milliseconds,
        "outcome": "passed",
    })
}

fn write_disk_inputs(work: &Path) -> Result<()> {
    for (path, bytes) in write_inputs() {
        let path = work.join(path);
        match bytes {
            Some(bytes) => fs::write(path, bytes)?,
            None => fs::create_dir_all(path)?,
        }
    }
    fs::write(work.join(STREAM_INPUT), stream_input())?;
    Ok(())
}

fn normalized(name: &str) -> &str {
    name.strip_suffix('/').unwrap_or(name)
}

/// The entries to extract from an archive that has links or special files:
/// its regular files, and the folders that hold nothing, which the expected
/// tree has too and no file brings along. A folder with a link in it would
/// bring the link, so it is left to its files.
fn selected_without_links(
    listed: &BTreeMap<u64, String>,
    tree: &Tree,
    unextracted: &BTreeMap<String, &'static str>,
) -> Vec<String> {
    listed
        .iter()
        .filter(|(_, name)| match tree.get(*name) {
            Some(Member::File { .. }) => true,
            Some(Member::Directory) => {
                let inside = format!("{name}/");
                !tree
                    .keys()
                    .chain(unextracted.keys())
                    .any(|other| other.starts_with(&inside))
            }
            None => false,
        })
        .map(|(id, _)| id.to_string())
        .collect()
}

/// `tree` without the folders that hold only entries the extraction leaves
/// out: [`selected_without_links`] does not select them.
fn without_link_folders(tree: &Tree, unextracted: &BTreeMap<String, &'static str>) -> Tree {
    tree.iter()
        .filter(|(name, member)| {
            let inside = format!("{name}/");
            !matches!(member, Member::Directory)
                || !unextracted.keys().any(|other| other.starts_with(&inside))
                || tree.iter().any(|(other, member)| {
                    other.starts_with(&inside) && !matches!(member, Member::Directory)
                })
        })
        .map(|(name, member)| (name.clone(), member.clone()))
        .collect()
}

fn check_listing(
    value: &Value,
    tree: &Tree,
    unextracted: &BTreeMap<String, &'static str>,
    sizes: bool,
) -> Result<BTreeMap<u64, String>> {
    let entries = value["data"]["entries"]
        .as_array()
        .filter(|_| value["kind"] == "list")
        .ok_or("the listing has no entries")?;
    if entries.len() != tree.len() + unextracted.len() {
        return Err(format!(
            "listed {} entries, expected {}",
            entries.len(),
            tree.len() + unextracted.len()
        )
        .into());
    }
    let mut by_id = BTreeMap::new();
    let mut seen_names = BTreeSet::new();
    let mut listed = BTreeMap::new();
    for entry in entries {
        let id = entry["id"].as_u64().ok_or("an entry has no id")?;
        if by_id.insert(id, entry).is_some() {
            return Err(format!("entry id {id} is listed twice").into());
        }
    }
    for (id, entry) in by_id.iter() {
        let name = normalized(
            entry["name"]["display"]
                .as_str()
                .ok_or("an entry has no name")?,
        );
        if !seen_names.insert(name) {
            return Err(format!("{name} is listed twice").into());
        }
        let (kind, expected_size) = match tree.get(name) {
            Some(Member::Directory) => ("directory", None),
            Some(Member::File { size, .. }) => ("file", Some(*size)),
            None => (
                *unextracted
                    .get(name)
                    .ok_or_else(|| format!("unexpected entry {name}"))?,
                None,
            ),
        };
        if entry["kind"] != kind {
            return Err(format!("{name}: listed kind {}, expected {kind}", entry["kind"]).into());
        }
        let known = sizes || !entry["container"]["size"].is_null();
        if let Some(expected_size) = expected_size.filter(|_| known) {
            let listed_size = if entry["link"]["type"] == "hard_link" {
                // A hard-link header records no payload of its own.
                entry["link"]["source"]
                    .as_u64()
                    .and_then(|source| by_id.get(&source))
                    .filter(|source| source["kind"] == "file")
                    .and_then(|source| source["size"].as_u64())
            } else {
                entry["size"].as_u64()
            };
            if listed_size != Some(expected_size) {
                return Err(format!(
                    "{name}: listed size {listed_size:?}, expected {expected_size}"
                )
                .into());
            }
        }
        listed.insert(*id, name.to_owned());
    }
    Ok(listed)
}

fn check_test(value: &Value, listed: &BTreeMap<u64, String>, check: Check) -> Result<()> {
    let report = &value["data"]["report"];
    let entries = report["entries"]
        .as_array()
        .ok_or("the test report has no entries")?;
    let (outcome, results): (&str, &[&str]) = match check {
        Check::Verified => ("verified", &["verified"]),
        Check::Unverified => ("unverified", &["verified", "unsupported"]),
    };
    if value["kind"] != "test"
        || report["whole_archive"] != true
        || report["outcome"] != outcome
        || report["damaged"] != 0
        || entries.len() != listed.len()
    {
        return Err(format!(
            "test did not report {outcome} for all {} entries",
            listed.len()
        )
        .into());
    }
    let mut seen = BTreeSet::new();
    for entry in entries {
        let id = entry["entry_id"]
            .as_u64()
            .ok_or("a tested entry has no id")?;
        let name = entry["name"].as_str().ok_or("a tested entry has no name")?;
        if !seen.insert(id)
            || listed.get(&id).map(String::as_str) != Some(normalized(name))
            || !results.iter().any(|result| entry["result"] == *result)
        {
            return Err(format!("unexpected test result for entry {id} ({name})").into());
        }
    }
    Ok(())
}

fn with_parent_directories(tree: &Tree) -> Tree {
    let mut result = tree.clone();
    for path in tree.keys() {
        let mut remaining = path.as_str();
        while let Some((parent, _)) = remaining.rsplit_once('/') {
            result.entry(parent.to_owned()).or_insert(Member::Directory);
            remaining = parent;
        }
    }
    result
}

fn check_extraction(value: &Value, destination: &Path, tree: &Tree) -> Result<()> {
    let report = &value["data"]["report"];
    let written = report["files_written"]
        .as_u64()
        .ok_or("missing files written")?;
    let links = report["links_created"]
        .as_u64()
        .ok_or("missing links created")?;
    let files: Vec<_> = tree
        .values()
        .filter_map(|member| match member {
            Member::File { size, .. } => Some(*size),
            Member::Directory => None,
        })
        .collect();
    if value["kind"] != "extract"
        || report["status"] != "completed"
        || written.checked_add(links) != Some(files.len() as u64)
        // The filesystem may make a hard link or copy its bytes. The
        // tree check below compares the bytes at both paths either way.
        || (links == 0 && report["bytes_written"] != files.iter().sum::<u64>())
        || !report["error"].is_null()
        || !report["incomplete"].is_null()
    {
        return Err("extraction did not complete with every file".into());
    }
    let written = walk(destination)?;
    if &written != tree {
        return Err(format!("extracted {written:?}, expected {tree:?}").into());
    }
    Ok(())
}

/// Every member below `root`, with the digest of each file; links and
/// special files are refused.
pub(crate) fn walk(root: &Path) -> Result<Tree> {
    fn visit(root: &Path, directory: &Path, tree: &mut Tree) -> Result<()> {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            let relative = path
                .strip_prefix(root)?
                .iter()
                .map(|part| part.to_str().ok_or("a non-UTF-8 extracted name"))
                .collect::<std::result::Result<Vec<_>, _>>()?
                .join("/");
            let metadata = fs::symlink_metadata(&path)?;
            if metadata.is_dir() {
                tree.insert(relative, Member::Directory);
                visit(root, &path, tree)?;
            } else if metadata.is_file() {
                tree.insert(
                    relative,
                    Member::File {
                        size: metadata.len(),
                        sha256: crate::package::hash_file(&path)?,
                    },
                );
            } else {
                return Err(format!("{} is a link or special file", path.display()).into());
            }
        }
        Ok(())
    }
    let mut tree = Tree::new();
    visit(root, root, &mut tree)?;
    Ok(tree)
}

fn check_creation(value: &Value, write: &Write, tree: &Tree) -> Result<()> {
    let report = &value["data"]["report"];
    let files = tree
        .values()
        .filter(|member| matches!(member, Member::File { .. }))
        .count();
    let folders = tree.len() - files;
    if value["kind"] != "create"
        || report["format"] != write.created
        || report["files"] != files
        || report["folders"] != folders
        || report["skipped"] != 0
        || report["bytes_written"]
            .as_u64()
            .is_none_or(|bytes| bytes == 0)
    {
        return Err(format!(
            "the create report differs: expected {} with {files} files and {folders} folders",
            write.created
        )
        .into());
    }
    Ok(())
}

/// Read the created archives with independent readers through
/// `scripts/verify_packaged_writes.py`, record each reader in its case,
/// and keep the archives and the readers' report in `output`.
pub(crate) fn read_independently(
    root: &Path,
    run: &mut Run,
    output: &Path,
    package: &Value,
    target: &str,
) -> Result<()> {
    let exceptions = ReaderExceptions::parse(&serde_json::from_str(MANIFEST)?)?;
    fs::create_dir(output)?;
    let archives: Vec<Value> = run
        .created
        .iter()
        .map(|created| {
            fs::write(output.join(created.write.output), &created.bytes)?;
            Ok(json!({
                "file": created.write.output,
                "container": created.write.container,
                "compression": created.write.compression,
                "member": created.write.stream().then_some(STREAM_INPUT),
            }))
        })
        .collect::<Result<_>>()?;
    let request = output.join("readers-request.json");
    fs::write(
        &request,
        serde_json::to_vec_pretty(&json!({ "archives": archives }))?,
    )?;
    let report = output.join("readers.json");
    let python = if cfg!(windows) { "python" } else { "python3" };
    crate::run(
        Command::new(python)
            .current_dir(root)
            .args(["-I", "-B"])
            .arg(root.join("scripts/verify_packaged_writes.py"))
            .arg("--directory")
            .arg(output)
            .arg("--request")
            .arg(&request)
            .arg("--report")
            .arg(&report),
    )?;
    let readers: Value = serde_json::from_slice(&super::read_small(&report, 4 * 1024 * 1024)?)?;
    let results = readers["archives"]
        .as_array()
        .ok_or("the independent readers' report has no archives")?;
    if results.len() != run.created.len() {
        return Err("the independent readers skipped an archive".into());
    }
    for (created, result) in run.created.iter().zip(results) {
        let record = independent_result(created.write, result)?;
        if let Some(problem) = exceptions.problem(&record, created.write.format, target) {
            return Err(format!("{}: {problem}", created.write.output).into());
        }
        run.cases[created.case]["independent_reader"] = record;
        // A reader must not change what it read.
        if super::read_small(
            &output.join(created.write.output),
            created.bytes.len() as u64,
        )? != created.bytes
        {
            return Err(format!("the independent reader changed {}", created.write.output).into());
        }
    }
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output.join("bundle-evidence.json"))?;
    serde_json::to_writer_pretty(
        file,
        &json!({
            "schema_version": 1,
            "evidence_class": WRITE_EVIDENCE_CLASS,
            "package": package,
            "python": readers["python"],
            "cases": run.created.iter().map(|created| &run.cases[created.case]).collect::<Vec<_>>(),
        }),
    )?;
    Ok(())
}

/// The targets that have no independent reader for a written format, from
/// the manifest's `reader_exceptions`. Core and packaged evidence share it.
pub(crate) struct ReaderExceptions(BTreeSet<(String, String)>);

impl ReaderExceptions {
    fn parse(manifest: &Value) -> Result<Self> {
        let mut pairs = BTreeSet::new();
        for item in manifest["reader_exceptions"]
            .as_array()
            .ok_or("the conformance manifest has no reader_exceptions")?
        {
            let field = |name: &str| {
                item[name]
                    .as_str()
                    .filter(|text| !text.is_empty())
                    .map(str::to_owned)
                    .ok_or_else(|| format!("a reader exception without its {name}"))
            };
            field("reason")?;
            pairs.insert((field("format")?, field("target")?));
        }
        Ok(Self(pairs))
    }

    /// Why `reader`, the independent reader of a write of `format`, does
    /// not count on `target`. It must have passed, unless the manifest says
    /// the target has none; then it must be missing, so that the exception
    /// goes when a reader comes.
    fn problem(&self, reader: &Value, format: &str, target: &str) -> Option<String> {
        let excepted = self.0.contains(&(format.to_owned(), target.to_owned()));
        let text = |name: &str| reader[name].as_str().unwrap_or("");
        match text("outcome") {
            "passed" if excepted => Some(format!(
                "an independent reader passed for {format} on {target}: remove the exception from {MANIFEST_PATH}"
            )),
            "passed" if text("name").is_empty() || text("version").is_empty() => {
                Some("the independent reader that passed has no name or version".into())
            }
            "passed" => None,
            "unavailable" if excepted && !text("reason").is_empty() => None,
            "" => Some("no independent reader read it".into()),
            outcome => Some(format!(
                "its independent reader is {outcome}: {}",
                text("reason")
            )),
        }
    }
}

/// Compare one reader result with what the CLI was asked to write.
pub(crate) fn independent_result(write: &Write, result: &Value) -> Result<Value> {
    let reader = result["reader"].as_str().unwrap_or("");
    let version = result["version"].as_str().unwrap_or("");
    if result["file"] != write.output {
        return Err(format!("the readers' report is out of order at {}", write.output).into());
    }
    match result["outcome"].as_str() {
        Some("read") => {
            let mut tree = Tree::new();
            for member in result["members"]
                .as_array()
                .ok_or("a read without members")?
            {
                let path = member["path"].as_str().ok_or("a member without a path")?;
                let value = match member["kind"].as_str() {
                    Some("directory") => Member::Directory,
                    Some("file") => Member::File {
                        size: member["size"].as_u64().ok_or("a file without a size")?,
                        sha256: member["sha256"]
                            .as_str()
                            .ok_or("a file without a digest")?
                            .to_owned(),
                    },
                    _ => {
                        return Err(
                            format!("{reader} reported a link or special member {path}").into()
                        );
                    }
                };
                if tree.insert(normalized(path).to_owned(), value).is_some() {
                    return Err(format!("{reader} read {path} twice from {}", write.output).into());
                }
            }
            let expected = expected_tree(write);
            if tree != expected {
                return Err(format!(
                    "{reader} {version} read {} differently: {tree:?}, expected {expected:?}",
                    write.output
                )
                .into());
            }
            Ok(json!({"name": reader, "version": version, "outcome": "passed"}))
        }
        Some("unavailable") => Ok(json!({
            "outcome": "unavailable",
            "reason": result["reason"].as_str().unwrap_or("no reader on this machine"),
        })),
        _ => Err(format!(
            "{reader} {version} could not read {} that the packaged CLI wrote: {}",
            write.output,
            result["reason"].as_str().unwrap_or("")
        )
        .into()),
    }
}

/// The conformance section of native evidence.
pub(crate) fn section(cases: Vec<Value>) -> Value {
    json!({"schema": SCHEMA, "version": SCHEMA_VERSION, "cases": cases})
}

/// Check the conformance section of a target's evidence against the plan:
/// every case present, in order, passed, for the committed fixture bytes,
/// and every write read independently, unless the manifest says that
/// `target` has no reader for it.
pub(crate) fn validate(section: &Value, target: &str) -> Result<()> {
    if section["schema"] != SCHEMA || section["version"] != SCHEMA_VERSION {
        return Err(
            "native evidence lacks packaged conformance; run verify-package from this revision"
                .into(),
        );
    }
    let cases = section["cases"]
        .as_array()
        .ok_or("packaged conformance has no cases")?;
    let planned = plan()?;
    let exceptions = ReaderExceptions::parse(&serde_json::from_str(MANIFEST)?)?;
    if cases.len() != planned.len() {
        return Err(format!(
            "packaged conformance has {} cases; this revision plans {}",
            cases.len(),
            planned.len()
        )
        .into());
    }
    for (case, plan) in cases.iter().zip(planned) {
        let hash = case["stdout_sha256"].as_str().unwrap_or("");
        if case["id"] != plan.id
            || case["case_sha256"] != plan.case_sha256()
            || case["provider"] != plan.provider
            || case["format"] != plan.format
            || case["operation"] != plan.operation
            || case["fixture"] != json!(plan.fixture)
            || case["input_sha256"] != plan.input_sha256
            || case["exit_code"] != plan.exit_code
            || case["empty_path"] != true
            || case["outcome"] != "passed"
            || hash.len() != 64
            || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(format!("invalid packaged conformance case {}", plan.id).into());
        }
        if plan.write.is_some() {
            if let Some(problem) =
                exceptions.problem(&case["independent_reader"], &plan.format, target)
            {
                return Err(format!(
                    "packaged write {}: {problem}; run verify-package with --conformance-evidence",
                    plan.id
                )
                .into());
            }
            if case["round_trip"] != json!(READ_OPERATIONS) {
                return Err(format!("packaged write {} was not read back", plan.id).into());
            }
        }
    }
    Ok(())
}

/// A conformance section that passes [`validate`], for release tests.
#[cfg(test)]
pub(crate) fn passing_section(target: &str) -> Result<Value> {
    let exceptions = ReaderExceptions::parse(&serde_json::from_str(MANIFEST)?)?;
    let cases = plan()?
        .iter()
        .map(|case| {
            let mut record = json!({
                "id": case.id,
                "provider": case.provider,
                "format": case.format,
                "operation": case.operation,
                "fixture": case.fixture,
                "input_sha256": case.input_sha256,
                "case_sha256": case.case_sha256(),
                "empty_path": true,
                "exit_code": case.exit_code,
                "stdout_sha256": "0".repeat(64),
                "outcome": "passed",
            });
            if case.write.is_some() {
                record["round_trip"] = json!(READ_OPERATIONS);
                record["independent_reader"] = exceptions.passing_reader(&case.format, target);
            }
            record
        })
        .collect();
    Ok(section(cases))
}

/// The report of the provider conformance harness in arcforge-core
/// (`ARCFORGE_CONFORMANCE_REPORT`, docs/conformance.md).
const CORE_REPORT: &str = "arcforge.conformance-report";

/// A case the harness must report, as the manifest alone says.
struct CoreCase {
    provider: String,
    format: String,
    operation: String,
    category: Option<String>,
    assertion: Option<&'static str>,
    /// What the report names as its input; `None` for a write from the
    /// manifest's own inputs.
    fixture: Option<String>,
    /// The input's digest where the manifest has it: not for the changed
    /// bytes of a negative case.
    input_sha256: Option<String>,
    case_sha256: String,
}

impl CoreCase {
    fn is_write(&self) -> bool {
        ["create", "rewrite"].contains(&self.operation.as_str())
    }
}

/// What the harness of this checkout must report for every target. It is
/// derived from the manifest here, without the harness's own code, so a
/// report cannot leave a case out unnoticed.
pub(crate) struct CoreManifest {
    /// The digest the harness records for the manifest: SHA-256 of its text
    /// with LF line ends.
    sha256: String,
    cases: BTreeMap<String, CoreCase>,
    exceptions: ReaderExceptions,
}

impl CoreManifest {
    pub(crate) fn read(root: &Path) -> Result<Self> {
        Self::parse(&fs::read_to_string(root.join(MANIFEST_PATH))?)
    }

    fn parse(text: &str) -> Result<Self> {
        let manifest: Value = serde_json::from_str(text)?;
        let field = |entry: &Value, name: &str| -> Result<String> {
            entry[name]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{MANIFEST_PATH}: {} has no {name}", entry["id"]).into())
        };
        let section = |name: &str| -> Result<&Vec<Value>> {
            manifest[name]
                .as_array()
                .ok_or_else(|| format!("{MANIFEST_PATH} has no {name}").into())
        };
        let fixtures: BTreeMap<&str, &Value> = section("fixtures")?
            .iter()
            .map(|fixture| (fixture["id"].as_str().unwrap_or(""), fixture))
            .collect();
        let fixture_of = |entry: &Value, name: &str| -> Result<&Value> {
            let id = field(entry, name)?;
            let fixture = fixtures.get(id.as_str()).copied();
            fixture.ok_or_else(|| format!("{MANIFEST_PATH} has no fixture {id}").into())
        };
        // `case_definition` in crates/core/src/archive/support/inputs.rs: a
        // write that creates an archive is also its shared inputs.
        let digest = |entry: &Value| {
            let mut definition = entry.to_string();
            if entry["operation"] == "create" {
                definition.push('\n');
                definition += &manifest["inputs"].to_string();
            }
            sha256(definition.as_bytes())
        };
        let mut cases = BTreeMap::new();
        let mut add = |id: String, case: CoreCase| -> Result<()> {
            match cases.insert(id.clone(), case) {
                None => Ok(()),
                Some(_) => Err(format!("{MANIFEST_PATH}: {id} twice").into()),
            }
        };
        for fixture in section("fixtures")? {
            let id = field(fixture, "id")?;
            // A fixture that only Scan for Entries reads is not detected.
            let detected = fixture["entry_point"].is_null() || fixture["entry_point"] == "open";
            let operations = [
                ("detect", None, detected),
                ("list", None, true),
                ("metadata", None, true),
                ("read_stream", None, true),
                ("raw_extract", Some("raw"), true),
                (
                    "raw_extract",
                    Some("transformed"),
                    !fixture["transformed"].is_null(),
                ),
                ("test", None, fixture["test"] != "not_offered"),
            ];
            for (operation, assertion, runs) in operations {
                if !runs {
                    continue;
                }
                let suffix = match assertion {
                    Some("transformed") => "/transformed",
                    _ => "",
                };
                add(
                    format!("{id}/{operation}{suffix}"),
                    CoreCase {
                        provider: field(fixture, "provider")?,
                        format: field(fixture, "format")?,
                        operation: operation.to_owned(),
                        category: None,
                        assertion,
                        fixture: Some(field(fixture, "source")?),
                        input_sha256: Some(field(fixture, "input_sha256")?),
                        case_sha256: digest(fixture),
                    },
                )?;
            }
        }
        for case in section("negative")? {
            let fixture = fixture_of(case, "from")?;
            let source = if case["source"].is_null() {
                fixture
            } else {
                case
            };
            add(
                field(case, "id")?,
                CoreCase {
                    provider: field(fixture, "provider")?,
                    format: field(fixture, "format")?,
                    operation: field(&case["expect"], "operation")?,
                    category: Some(field(case, "category")?),
                    assertion: None,
                    fixture: Some(field(source, "source")?),
                    input_sha256: None,
                    case_sha256: digest(case),
                },
            )?;
        }
        for write in section("writes")? {
            let fixture = if write["fixture"].is_null() {
                None
            } else {
                Some(fixture_of(write, "fixture")?)
            };
            let of_fixture = |name| fixture.map(|fixture| field(fixture, name)).transpose();
            add(
                field(write, "id")?,
                CoreCase {
                    provider: field(write, "provider")?,
                    format: field(write, "format")?,
                    operation: field(write, "operation")?,
                    category: None,
                    assertion: None,
                    fixture: of_fixture("source")?,
                    input_sha256: of_fixture("input_sha256")?,
                    case_sha256: digest(write),
                },
            )?;
        }
        Ok(Self {
            sha256: sha256(text.replace("\r\n", "\n").as_bytes()),
            cases,
            exceptions: ReaderExceptions::parse(&manifest)?,
        })
    }
}

/// Check one target's harness report: this revision from a clean
/// checkout, this manifest, built for `target`, and exactly the manifest's
/// cases, each passed and each write read by an independent reader that
/// passed, except where the manifest's `reader_exceptions` says the target
/// has none. Returns the number of cases.
pub(crate) fn validate_core_report(
    report: &Value,
    target: &str,
    commit: &str,
    manifest: &CoreManifest,
) -> Result<usize> {
    let rerun = format!(
        "rerun `cargo test -p arcforge-core --lib conformance` with ARCFORGE_CONFORMANCE_REPORT on {target} at {commit}"
    );
    if report["schema"] != CORE_REPORT || report["version"] != 1 {
        return Err(format!("{target}: not a {CORE_REPORT} version 1; {rerun}").into());
    }
    if report["target"] != target {
        return Err(format!(
            "{target}: the conformance report was made for {}; {rerun}",
            report["target"]
        )
        .into());
    }
    let rosetta =
        target == "x86_64-apple-darwin" && report["translation"] == crate::package::ROSETTA;
    if !report["translation"].is_null() && !rosetta {
        return Err(format!(
            "{target}: the conformance report ran under {}; {rerun}",
            report["translation"]
        )
        .into());
    }
    if report["source"]["revision"] != commit || report["source"]["dirty"] != false {
        return Err(format!(
            "{target}: the conformance report comes from {} (modified: {}); {rerun}",
            report["source"]["revision"], report["source"]["dirty"]
        )
        .into());
    }
    if report["manifest_sha256"] != manifest.sha256.as_str() {
        return Err(format!(
            "{target}: the conformance report ran another {MANIFEST_PATH}; {rerun}"
        )
        .into());
    }
    let cases = report["cases"]
        .as_array()
        .ok_or_else(|| format!("{target}: the conformance report has no cases"))?;
    let mut missing: BTreeSet<&str> = manifest.cases.keys().map(String::as_str).collect();
    for case in cases {
        let id = case["id"].as_str().unwrap_or("");
        let Some(expected) = manifest.cases.get(id).filter(|_| missing.remove(id)) else {
            return Err(format!(
                "{target}: the conformance report has the case {id:?} twice, or the manifest does not have it; {rerun}"
            )
            .into());
        };
        core_case_problem(case, expected)
            .or_else(|| {
                expected
                    .is_write()
                    .then(|| {
                        let reader = &case["independent_reader"];
                        manifest
                            .exceptions
                            .problem(reader, &expected.format, target)
                    })
                    .flatten()
            })
            .map_or(Ok(()), |problem| {
                Err(format!("{target}: conformance case {id}: {problem}"))
            })?;
    }
    if !missing.is_empty() {
        return Err(format!(
            "{target}: the conformance report lacks {} of the manifest's {} cases: {}; {rerun}",
            missing.len(),
            manifest.cases.len(),
            missing.into_iter().collect::<Vec<_>>().join(", ")
        )
        .into());
    }
    if report["failed"] != 0 || report["passed"] != cases.len() {
        return Err(format!(
            "{target}: the conformance report counts {} passed and {} failed cases, for {}",
            report["passed"],
            report["failed"],
            cases.len()
        )
        .into());
    }
    Ok(cases.len())
}

/// Why a reported case is not the passed case the manifest describes.
fn core_case_problem(case: &Value, expected: &CoreCase) -> Option<String> {
    if case["outcome"] != "passed" {
        return Some(format!("its outcome is {}", case["outcome"]));
    }
    let input = case["input_sha256"].as_str();
    let inputs_match = match (&expected.input_sha256, &expected.fixture) {
        (Some(digest), _) => input == Some(digest),
        // A negative case's bytes are the fixture's after a change.
        (None, Some(_)) => input.is_some_and(|digest| {
            digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
        }),
        (None, None) => input.is_none(),
    };
    if !inputs_match {
        return Some(format!("it ran on other input, {}", case["input_sha256"]));
    }
    [
        ("provider", json!(expected.provider)),
        ("format", json!(expected.format)),
        ("operation", json!(expected.operation)),
        ("category", json!(expected.category)),
        ("assertion", json!(expected.assertion)),
        ("fixture", json!(expected.fixture)),
        ("case_sha256", json!(expected.case_sha256)),
    ]
    .into_iter()
    .find(|(name, value)| case[*name] != *value)
    .map(|(name, value)| format!("its {name} is {}, not {value}", case[name]))
}

#[cfg(test)]
impl ReaderExceptions {
    /// The reader record of a write that counts on `target`.
    fn passing_reader(&self, format: &str, target: &str) -> Value {
        if self.0.contains(&(format.to_owned(), target.to_owned())) {
            json!({"name": "", "version": "", "outcome": "unavailable", "reason": "no reader for this target"})
        } else {
            json!({"name": "reference", "version": "1.0", "outcome": "passed"})
        }
    }
}

/// A report of every case of the committed manifest that passes
/// [`validate_core_report`], for release tests.
#[cfg(test)]
pub(crate) fn passing_core_report(target: &str, commit: &str) -> Result<(Value, CoreManifest)> {
    let manifest = CoreManifest::parse(MANIFEST)?;
    let cases: Vec<Value> = manifest
        .cases
        .iter()
        .map(|(id, case)| {
            let mut record = json!({
                "id": id,
                "provider": case.provider,
                "format": case.format,
                "operation": case.operation,
                "fixture": case.fixture,
                "input_sha256": case.input_sha256,
                "case_sha256": case.case_sha256,
                "outcome": "passed",
            });
            if let Some(category) = &case.category {
                record["category"] = json!(category);
                record["input_sha256"] = json!("0".repeat(64));
            }
            if let Some(assertion) = case.assertion {
                record["assertion"] = json!(assertion);
            }
            if case.is_write() {
                record["independent_reader"] =
                    manifest.exceptions.passing_reader(&case.format, target);
            }
            record
        })
        .collect();
    let report = json!({
        "schema": CORE_REPORT,
        "version": 1,
        "manifest": MANIFEST_PATH,
        "manifest_sha256": manifest.sha256,
        "source": {"revision": commit, "dirty": false},
        "target": target,
        "passed": cases.len(),
        "failed": 0,
        "cases": cases,
    });
    Ok((report, manifest))
}

#[cfg(test)]
mod selection_tests {
    use super::*;

    /// The ISO 9660 fixture with Rock Ridge has a link and an empty folder:
    /// the empty folder is extracted too, and a folder with the link in it
    /// is left to its files.
    #[test]
    fn an_archive_with_links_extracts_its_files_and_its_empty_folders() {
        let file = || Member::File {
            size: 1,
            sha256: String::new(),
        };
        let tree: Tree = [
            ("Docs".to_owned(), Member::Directory),
            ("Docs/Guide.txt".to_owned(), file()),
            ("Empty".to_owned(), Member::Directory),
            ("Links".to_owned(), Member::Directory),
            ("README.txt".to_owned(), file()),
        ]
        .into();
        let unextracted = BTreeMap::from([("Links/to-readme".to_owned(), "symlink")]);
        let listed: BTreeMap<u64, String> = [
            "Docs",
            "Docs/Guide.txt",
            "Empty",
            "Links",
            "Links/to-readme",
            "README.txt",
        ]
        .into_iter()
        .enumerate()
        .map(|(id, name)| (id as u64, name.to_owned()))
        .collect();
        assert_eq!(
            selected_without_links(&listed, &tree, &unextracted),
            ["1", "2", "5"]
        );
        // The folder of the link is not selected, so it is not expected.
        let mut expected = tree.clone();
        expected.remove("Links");
        assert_eq!(without_link_folders(&tree, &unextracted), expected);
    }

    /// Only a format that does not record sizes can list a file without one,
    /// and a size that it lists has to be right.
    #[test]
    fn a_listed_size_is_right_or_not_recorded() {
        let tree = Tree::from([("a.txt".to_owned(), Member::file(b"twelve bytes"))]);
        let check = |size: Option<u64>, sizes_listed| {
            let listing = serde_json::json!({"kind": "list", "data": {"entries": [{
                "id": 0,
                "kind": "file",
                "name": {"display": "a.txt"},
                "size": size.unwrap_or(0),
                "container": {"size": size},
            }]}});
            check_listing(&listing, &tree, &BTreeMap::new(), sizes_listed).is_ok()
        };
        for sizes_listed in [true, false] {
            assert!(check(Some(12), sizes_listed));
            assert!(!check(Some(11), sizes_listed));
            assert_eq!(check(None, sizes_listed), !sizes_listed);
        }
    }
}
