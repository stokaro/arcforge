//! RPM packages: the lead, the signature header, the header and the CPIO
//! payload, in the package formats 3, 4 and 6.
//!
//! From the format descriptions and tag list of the RPM documentation
//! (docs/packages.md). The header is the list of files: their names, modes,
//! links and digests. The payload holds the data, in CPIO members that the
//! header describes.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use super::super::stream::StreamFormat;
use super::super::tar::part;
use super::super::{ArchiveError, FormatDetail};
use super::cpio::{self, finish_part, note_end};
use super::digest::{Algorithm, Check, Hasher, Recorded, labels};
use super::input::{Layer, Part, PartDigest, Window};
use super::model::{Body, Contents, Item, Kind, Owner, PACKAGE_DATA, Section};
use super::opening::Opening;

pub(super) const LEAD_MAGIC: [u8; 4] = [0xed, 0xab, 0xee, 0xdb];
const LEAD: u64 = 96;
const HEADER_MAGIC: [u8; 4] = [0x8e, 0xad, 0xe8, 0x01];

/// RPM's own limits for a header: 65,535 tags and 256 MiB of data.
const MAX_TAGS: u32 = 0xffff;
const MAX_STORE: u32 = 256 * 1024 * 1024;

/// A file the package owns and does not hold, such as a log.
const GHOST: u32 = 1 << 6;

mod tag {
    /// The region every header of format 4 and later starts with.
    pub const IMMUTABLE: u32 = 63;
    // The signature header.
    pub const SIG_DSA: u32 = 267;
    pub const SIG_RSA: u32 = 268;
    pub const SIG_SHA1: u32 = 269;
    pub const SIG_LONG_SIZE: u32 = 270;
    pub const SIG_SHA256: u32 = 273;
    pub const SIG_OPENPGP: u32 = 278;
    pub const SIG_SHA3_256: u32 = 279;
    pub const SIG_SIZE: u32 = 1000;
    pub const SIG_PGP: u32 = 1002;
    pub const SIG_MD5: u32 = 1004;
    pub const SIG_GPG: u32 = 1005;
    pub const SIG_PGP5: u32 = 1006;
    // The header.
    pub const NAME: u32 = 1000;
    pub const VERSION: u32 = 1001;
    pub const RELEASE: u32 = 1002;
    pub const EPOCH: u32 = 1003;
    pub const SUMMARY: u32 = 1004;
    pub const DESCRIPTION: u32 = 1005;
    pub const BUILD_TIME: u32 = 1006;
    pub const BUILD_HOST: u32 = 1007;
    pub const SIZE: u32 = 1009;
    pub const VENDOR: u32 = 1011;
    pub const LICENSE: u32 = 1014;
    pub const PACKAGER: u32 = 1015;
    pub const GROUP: u32 = 1016;
    pub const URL: u32 = 1020;
    pub const OS: u32 = 1021;
    pub const ARCH: u32 = 1022;
    pub const OLD_FILE_NAMES: u32 = 1027;
    pub const FILE_SIZES: u32 = 1028;
    pub const FILE_MODES: u32 = 1030;
    pub const FILE_RDEVS: u32 = 1033;
    pub const FILE_MTIMES: u32 = 1034;
    pub const FILE_DIGESTS: u32 = 1035;
    pub const FILE_LINK_TOS: u32 = 1036;
    pub const FILE_FLAGS: u32 = 1037;
    pub const FILE_USERS: u32 = 1039;
    pub const FILE_GROUPS: u32 = 1040;
    pub const SOURCE_RPM: u32 = 1044;
    pub const RPM_VERSION: u32 = 1064;
    pub const FILE_DEVICES: u32 = 1095;
    pub const FILE_INODES: u32 = 1096;
    pub const SOURCE_PACKAGE: u32 = 1106;
    pub const DIR_INDEXES: u32 = 1116;
    pub const BASE_NAMES: u32 = 1117;
    pub const DIR_NAMES: u32 = 1118;
    pub const PAYLOAD_FORMAT: u32 = 1124;
    pub const PAYLOAD_COMPRESSOR: u32 = 1125;
    pub const LONG_FILE_SIZES: u32 = 5008;
    pub const LONG_SIZE: u32 = 5009;
    pub const FILE_DIGEST_ALGO: u32 = 5011;
    pub const ENCODING: u32 = 5062;
    pub const PAYLOAD_SHA256: u32 = 5092;
    pub const PAYLOAD_DIGEST_ALGO: u32 = 5093;
    pub const PAYLOAD_SHA256_ALT: u32 = 5097;
    pub const PAYLOAD_SIZE: u32 = 5112;
    pub const RPM_FORMAT: u32 = 5114;
    pub const PAYLOAD_SHA512: u32 = 5121;
    pub const PAYLOAD_SHA512_ALT: u32 = 5122;
    pub const PAYLOAD_SHA3_256: u32 = 5123;
    pub const PAYLOAD_SHA3_256_ALT: u32 = 5124;
}

/// The scripts a package can carry: the tag, the tag of the interpreter and
/// the name ArcForge gives the text, after the section of a spec file.
const SCRIPTS: [(u32, u32, &str); 12] = [
    (1151, 1153, "pretrans"),
    (1023, 1085, "pre"),
    (1024, 1086, "post"),
    (1025, 1087, "preun"),
    (1026, 1088, "postun"),
    (1152, 1154, "posttrans"),
    (5103, 5105, "preuntrans"),
    (5104, 5106, "postuntrans"),
    (1079, 1091, "verifyscript"),
    (1065, 1092, "trigger"),
    (5066, 5067, "filetrigger"),
    (5076, 5077, "transfiletrigger"),
];

fn invalid(message: impl Into<String>) -> ArchiveError {
    ArchiveError::InvalidArchive(message.into())
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes(bytes.try_into().expect("four bytes")))
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    kind: u32,
    offset: u32,
    count: u32,
}

/// A header structure: an index of tags and the data they point into.
struct Header {
    /// The whole structure in the file, its magic included.
    window: Window,
    tags: BTreeMap<u32, Entry>,
    /// The magic, the index and the data, as the header digests cover them.
    bytes: Vec<u8>,
    store: usize,
}

impl Header {
    /// Read the header structure at `start`. `what` names it in errors.
    fn read(opening: &Opening<'_>, start: u64, what: &str) -> Result<Self, ArchiveError> {
        let cut = || invalid(format!("the file ends inside its {what}"));
        let intro = Window::new(start, 16, opening.length).ok_or_else(cut)?;
        let intro = opening.read(intro)?;
        if !intro.starts_with(&HEADER_MAGIC) {
            return Err(invalid(format!("the {what} has no header magic")));
        }
        let tags = u32_at(&intro, 8).expect("sixteen bytes");
        let store = u32_at(&intro, 12).expect("sixteen bytes");
        if tags > MAX_TAGS || store > MAX_STORE {
            return Err(invalid(format!(
                "the {what} declares {tags} tags and {store} bytes of data, more than RPM allows"
            )));
        }
        let index = u64::from(tags) * 16;
        let window =
            Window::new(start, 16 + index + u64::from(store), opening.length).ok_or_else(cut)?;
        let bytes = opening.read(window)?;
        let store = 16 + index as usize;
        let mut header = Self {
            window,
            tags: BTreeMap::new(),
            bytes,
            store,
        };
        for at in (16..store).step_by(16) {
            let field = |field: usize| u32_at(&header.bytes, at + field * 4).expect("in the index");
            let (tag, entry) = (
                field(0),
                Entry {
                    kind: field(1),
                    offset: field(2),
                    count: field(3),
                },
            );
            // A value is checked against the data when it is read; the
            // first of two entries for one tag is the one that counts.
            header.tags.entry(tag).or_insert(entry);
        }
        Ok(header)
    }

    fn has(&self, tag: u32) -> bool {
        self.tags.contains_key(&tag)
    }

    /// The data of `tag` from its start, when it is of one of `kinds`.
    fn data(&self, tag: u32, kinds: &[u32]) -> Result<Option<(Entry, &[u8])>, ArchiveError> {
        let Some(&entry) = self.tags.get(&tag) else {
            return Ok(None);
        };
        if !kinds.contains(&entry.kind) {
            return Err(invalid(format!(
                "tag {tag} of the package header has type {}, which it cannot have",
                entry.kind
            )));
        }
        let data = &self.bytes[self.store..];
        let data = data
            .get(entry.offset as usize..)
            .ok_or_else(|| invalid(format!("tag {tag} points outside the package header")))?;
        Ok(Some((entry, data)))
    }

    /// Numbers of 8, 16, 32 or 64 bits.
    fn numbers(&self, tag: u32) -> Result<Option<Vec<u64>>, ArchiveError> {
        let Some((entry, data)) = self.data(tag, &[2, 3, 4, 5])? else {
            return Ok(None);
        };
        let width = 1_usize << (entry.kind - 2);
        let length = (entry.count as usize)
            .checked_mul(width)
            .filter(|&length| length <= data.len())
            .ok_or_else(|| invalid(format!("tag {tag} has more data than the package header")))?;
        Ok(Some(
            data[..length]
                .chunks_exact(width)
                .map(|bytes| {
                    bytes
                        .iter()
                        .fold(0, |value, &byte| value << 8 | u64::from(byte))
                })
                .collect(),
        ))
    }

    fn number(&self, tag: u32) -> Result<Option<u64>, ArchiveError> {
        Ok(self
            .numbers(tag)?
            .and_then(|values| values.first().copied()))
    }

    fn binary(&self, tag: u32) -> Result<Option<&[u8]>, ArchiveError> {
        let Some((entry, data)) = self.data(tag, &[7])? else {
            return Ok(None);
        };
        data.get(..entry.count as usize)
            .map(Some)
            .ok_or_else(|| invalid(format!("tag {tag} has more data than the package header")))
    }

    /// The strings of a tag, and where each one is in the header.
    fn strings(&self, tag: u32) -> Result<Vec<(usize, &[u8])>, ArchiveError> {
        let Some((entry, data)) = self.data(tag, &[6, 8, 9])? else {
            return Ok(Vec::new());
        };
        // A string takes a byte at least, which bounds the list.
        let count = entry.count as usize;
        if count > data.len() {
            return Err(invalid(format!(
                "tag {tag} has more data than the package header"
            )));
        }
        let mut strings = Vec::with_capacity(count);
        let mut at = 0;
        for _ in 0..count {
            let length = data[at..]
                .iter()
                .position(|&byte| byte == 0)
                .ok_or_else(|| invalid(format!("a string of tag {tag} has no end")))?;
            strings.push((
                self.store + entry.offset as usize + at,
                &data[at..at + length],
            ));
            at += length + 1;
        }
        Ok(strings)
    }

    /// RPM 4 and 6 use both a string and a single-element string array.
    /// A tag with no value is malformed, not an absent check.
    fn digest(
        &self,
        tag: u32,
        algorithm: Algorithm,
        what: &str,
    ) -> Result<Option<Recorded>, ArchiveError> {
        let Some((entry, data)) = self.data(tag, &[6, 8])? else {
            return Ok(None);
        };
        let malformed = || {
            invalid(format!(
                "the {} digest of the {what} is malformed",
                algorithm.label()
            ))
        };
        if entry.count != 1 {
            return Err(malformed());
        }
        let end = data.iter().position(|&b| b == 0).ok_or_else(malformed)?;
        std::str::from_utf8(&data[..end])
            .ok()
            .and_then(|hex| Recorded::from_hex(algorithm, hex))
            .map(Some)
            .ok_or_else(malformed)
    }

    /// The first string of a tag, which for a translated one is the text in
    /// the C locale.
    fn text(&self, tag: u32) -> Result<Option<String>, ArchiveError> {
        Ok(self
            .strings(tag)?
            .first()
            .map(|(_, text)| String::from_utf8_lossy(text).into_owned())
            .filter(|text| !text.is_empty()))
    }
}

/// A file as the header describes it.
struct Listed {
    /// The path without its first slash.
    path: Vec<u8>,
    size: u64,
    mode: u32,
    modified: Option<u64>,
    device: u32,
    target: Vec<u8>,
    flags: u32,
    owner: Owner,
    group: Owner,
    digest: Vec<u8>,
    /// What makes two files one: the same device and inode.
    node: Option<(u64, u64)>,
}

/// The files of the header, in its order.
fn files<'h>(opening: &Opening<'_>, header: &'h Header) -> Result<Vec<Listed>, ArchiveError> {
    let mut paths: Vec<Vec<u8>> = Vec::new();
    let names = header.strings(tag::BASE_NAMES)?;
    if names.is_empty() {
        for (_, name) in header.strings(tag::OLD_FILE_NAMES)? {
            opening.charge(name.len() as u64)?;
            paths.push(name.to_vec());
        }
    } else {
        let folders = header.strings(tag::DIR_NAMES)?;
        let indexes = header.numbers(tag::DIR_INDEXES)?.unwrap_or_default();
        if indexes.len() != names.len() {
            return Err(invalid("the package header has no folder for every file"));
        }
        for ((_, name), folder) in names.iter().zip(indexes) {
            let (_, folder) = usize::try_from(folder)
                .ok()
                .and_then(|folder| folders.get(folder))
                .ok_or_else(|| invalid("a file of the package header names a folder it lacks"))?;
            opening.charge((folder.len() + name.len()) as u64)?;
            paths.push([*folder, *name].concat());
        }
    }
    let count = paths.len();
    let same = |tag: u32, length: usize| {
        if length == count {
            Ok(())
        } else {
            Err(invalid(format!(
                "tag {tag} of the package header describes {length} files of {count}"
            )))
        }
    };
    let numbers = |tag: u32| -> Result<Option<Vec<u64>>, ArchiveError> {
        let values = header.numbers(tag)?;
        if let Some(values) = &values {
            same(tag, values.len())?;
        }
        Ok(values)
    };
    let strings = |tag: u32| -> Result<Vec<(usize, &'h [u8])>, ArchiveError> {
        let values = header.strings(tag)?;
        if !values.is_empty() {
            same(tag, values.len())?;
        }
        Ok(values)
    };
    let sizes = match numbers(tag::LONG_FILE_SIZES)? {
        Some(sizes) => Some(sizes),
        None => numbers(tag::FILE_SIZES)?,
    };
    let modes = numbers(tag::FILE_MODES)?;
    if count > 0 && (sizes.is_none() || modes.is_none()) {
        return Err(invalid(
            "the package header has no sizes or modes of its files",
        ));
    }
    let times = numbers(tag::FILE_MTIMES)?;
    let devices = numbers(tag::FILE_RDEVS)?;
    let flags = numbers(tag::FILE_FLAGS)?;
    let inodes = numbers(tag::FILE_INODES)?;
    let volumes = numbers(tag::FILE_DEVICES)?;
    let targets = strings(tag::FILE_LINK_TOS)?;
    let users = strings(tag::FILE_USERS)?;
    let groups = strings(tag::FILE_GROUPS)?;
    let digests = strings(tag::FILE_DIGESTS)?;
    // Most files belong to one user: keep its name once.
    let mut names: HashMap<&'h [u8], Arc<str>> = HashMap::new();
    let mut owner = |values: &[(usize, &'h [u8])], at: usize| Owner {
        id: None,
        name: values.get(at).map(|&(_, name)| {
            Arc::clone(
                names
                    .entry(name)
                    .or_insert_with(|| String::from_utf8_lossy(name).into()),
            )
        }),
    };
    let at = |values: &Option<Vec<u64>>, index: usize| values.as_ref().map(|values| values[index]);
    Ok(paths
        .into_iter()
        .enumerate()
        .map(|(index, path)| Listed {
            path: path.strip_prefix(b"/").map(<[u8]>::to_vec).unwrap_or(path),
            size: at(&sizes, index).unwrap_or(0),
            mode: at(&modes, index).unwrap_or(0) as u32 & 0xffff,
            modified: at(&times, index),
            device: at(&devices, index).unwrap_or(0) as u32,
            target: targets
                .get(index)
                .map(|(_, target)| target.to_vec())
                .unwrap_or_default(),
            flags: at(&flags, index).unwrap_or(0) as u32,
            owner: owner(&users, index),
            group: owner(&groups, index),
            digest: digests
                .get(index)
                .map(|(_, digest)| digest.to_vec())
                .unwrap_or_default(),
            node: at(&inodes, index).map(|inode| (at(&volumes, index).unwrap_or(0), inode)),
        })
        .collect())
}

/// RPM numbers digest algorithms as OpenPGP does.
fn algorithm(number: u64) -> Option<Algorithm> {
    Some(match number {
        1 => Algorithm::Md5,
        2 => Algorithm::Sha1,
        8 => Algorithm::Sha256,
        9 => Algorithm::Sha384,
        10 => Algorithm::Sha512,
        11 => Algorithm::Sha224,
        12 => Algorithm::Sha3_256,
        _ => return None,
    })
}

/// Compare the digests the signature header records for the header, and
/// return the labels of those that matched.
fn check_header(signature: &Header, header: &Header) -> Result<Vec<&'static str>, ArchiveError> {
    let mut matched = Vec::new();
    for (tag, algorithm) in [
        (tag::SIG_SHA256, Algorithm::Sha256),
        (tag::SIG_SHA3_256, Algorithm::Sha3_256),
        (tag::SIG_SHA1, Algorithm::Sha1),
    ] {
        let Some(recorded) = signature.digest(tag, algorithm, "header")? else {
            continue;
        };
        let label = algorithm.label();
        let mut hasher = Hasher::new(algorithm);
        hasher.update(&header.bytes);
        if !hasher.matches(&recorded) {
            return Err(invalid(format!(
                "the package header does not match its {label} digest"
            )));
        }
        matched.push(label);
    }
    Ok(matched)
}

/// How the payload is stored.
enum Payload {
    Cpio(Vec<Layer>),
    /// A form ArcForge does not read, and its name.
    Unknown(String),
}

fn payload(header: &Header, head: &[u8]) -> Result<Payload, ArchiveError> {
    let format = header.text(tag::PAYLOAD_FORMAT)?;
    let compressor = header.text(tag::PAYLOAD_COMPRESSOR)?;
    if let Some(format) = format.filter(|format| format != "cpio") {
        return Ok(Payload::Unknown(match format.as_str() {
            "drpm" => "a delta to an earlier version (drpm)".to_owned(),
            other => format!("the payload format “{other}”"),
        }));
    }
    // The data says how it is compressed, and the tag names what has no
    // signature. An old package has no tag at all.
    Ok(
        if cpio::looks_like_header(head) || head.starts_with(b"07070X") {
            Payload::Cpio(Vec::new())
        } else if let Some(format) = StreamFormat::from_signature(head) {
            Payload::Cpio(vec![Layer::Stream(format)])
        } else if compressor.as_deref() == Some("lzma") {
            Payload::Cpio(vec![Layer::Stream(StreamFormat::LzmaAlone)])
        } else {
            Payload::Unknown(format!(
                "the compression “{}”",
                compressor.as_deref().unwrap_or("unknown")
            ))
        },
    )
}

pub(super) fn open(opening: &Opening<'_>) -> Result<Contents, ArchiveError> {
    let lead = opening.read(
        Window::new(0, LEAD, opening.length).ok_or_else(|| invalid("the RPM lead is cut off"))?,
    )?;
    if !lead.starts_with(&LEAD_MAGIC) {
        return Err(invalid("not an RPM package"));
    }
    let signature_type = u16::from_be_bytes([lead[78], lead[79]]);
    if signature_type != 5 {
        return Err(ArchiveError::Unsupported(format!(
            "the RPM package is of format {}.{} with signature type {signature_type}, from before RPM 3",
            lead[4], lead[5]
        )));
    }
    let signature = Header::read(opening, LEAD, "signature header")?;
    // The signature header alone is padded, to eight bytes.
    let start = signature.window.end().next_multiple_of(8);
    let header = Header::read(opening, start, "package header")?;
    let matched = check_header(&signature, &header)?;
    let rest = opening.length - header.window.end();
    let mut contents = Contents::default();
    contents.parts.push(Part::stored(Window {
        start: 0,
        length: opening.length,
    }));
    describe(&mut contents, &lead, &signature, &header, &matched)?;
    // What the package says it has after the signature header.
    let recorded = match signature.number(tag::SIG_LONG_SIZE)? {
        Some(size) => Some(size),
        None => signature.number(tag::SIG_SIZE)?,
    }
    .map(|size| size.saturating_sub(header.window.length));
    let recorded = match header.number(tag::PAYLOAD_SIZE)? {
        Some(size) => Some(size),
        None => recorded,
    };
    let length = match recorded {
        Some(recorded) if recorded < rest => {
            contents
                .warnings
                .push("Data that is not part of the package follows its payload.".into());
            contents.unlisted = Some("data that is no part of the package follows it".into());
            recorded
        }
        Some(recorded) if recorded > rest => {
            contents.damaged(format!(
                "the package is cut off: its payload has {rest} bytes of {recorded}"
            ));
            rest
        }
        _ => rest,
    };
    let window = Window {
        start: header.window.end(),
        length,
    };
    let head = opening.read(Window {
        length: length.min(512),
        ..window
    })?;
    let listed = files(opening, &header)?;
    let utf8 = header.text(tag::ENCODING)?.as_deref() == Some("utf-8");
    let mut compared = !matched.is_empty();
    let mut items = match payload(&header, &head)? {
        Payload::Cpio(layers) => {
            let mut part = Part::encoded(window, layers);
            part.name = "the payload".into();
            part.digest = payload_digest(&signature, &header)?;
            let compression = part.layers.first().map_or("none", |layer| layer.label());
            contents.fact("Payload", format!("CPIO, compression: {compression}"));
            let (items, covered) = read_payload(opening, &mut contents, part, &listed, &header)?;
            compared |= covered;
            items
        }
        Payload::Unknown(form) => {
            opening.count_members(listed.len() as u64)?;
            contents.fact("Payload", format!("{form}, not read"));
            contents.warnings.push(format!(
                "The payload uses {form}, which ArcForge does not read: the files are listed from the package header and cannot be extracted."
            ));
            let reason: Box<str> =
                format!("the RPM payload uses {form}, which ArcForge does not read").into();
            listed
                .iter()
                .filter(|file| file.flags & GHOST == 0)
                .map(|file| {
                    let mut item = file.item(&header)?;
                    if item.kind == Kind::File {
                        item.body = Body::Unsupported(reason.clone());
                    }
                    Ok(item)
                })
                .collect::<Result<_, ArchiveError>>()?
        }
    };
    for item in &mut items {
        item.utf8 |= utf8;
        item.attested |= !matched.is_empty();
    }
    let digests = items
        .iter()
        .filter(|item| matches!(item.check, Some(Check::Digest(_))))
        .count();
    if digests > 0 {
        contents.checks.push(format!(
            "Each of {digests} files is compared with the digest the package header lists for it."
        ));
    }
    contents.checks.push(if !matched.is_empty() {
        format!(
            "The package header matched its {} digest when the package was opened.",
            labels(&matched)
        )
    } else {
        "The package records no digest of its header alone.".into()
    });
    contents
        .checks
        .push("Signatures are reported, never checked.".into());
    contents.sections.push(Section::Items(items));
    contents.sections.push(Section::Items(own_data(
        opening, &signature, &header, compared,
    )?));
    Ok(contents)
}

/// Check all recorded algorithms, including the uncompressed payload.
/// Older packages may have only the combined MD5. RPM 4 can carry both.
fn payload_digest(signature: &Header, header: &Header) -> Result<Option<PartDigest>, ArchiveError> {
    let sha256 = match header.number(tag::PAYLOAD_DIGEST_ALGO)? {
        None => Some(Algorithm::Sha256),
        Some(number) => algorithm(number),
    };
    let mut stored = Vec::new();
    let mut unpacked = Vec::new();
    for (tag, alt, algorithm) in [
        (tag::PAYLOAD_SHA256, tag::PAYLOAD_SHA256_ALT, sha256),
        (
            tag::PAYLOAD_SHA512,
            tag::PAYLOAD_SHA512_ALT,
            Some(Algorithm::Sha512),
        ),
        (
            tag::PAYLOAD_SHA3_256,
            tag::PAYLOAD_SHA3_256_ALT,
            Some(Algorithm::Sha3_256),
        ),
    ] {
        let Some(algorithm) = algorithm else { continue };
        if let Some(recorded) = header.digest(tag, algorithm, "payload")? {
            stored.push(recorded);
        }
        if let Some(recorded) = header.digest(alt, algorithm, "uncompressed payload")? {
            unpacked.push(recorded);
        }
    }
    let combined = if let Some(bytes) = signature.binary(tag::SIG_MD5)? {
        use md5::Digest as _;
        let recorded = Recorded::from_bytes(Algorithm::Md5, bytes)
            .ok_or_else(|| invalid("the MD5 digest of the package is malformed"))?;
        // Seed only this checksum with the exact bytes already charged to
        // the opening budget. The other checks start at the payload.
        let mut hash = md5::Md5::new();
        hash.update(&header.bytes);
        Some(Box::new((hash, recorded)))
    } else {
        None
    };
    if stored.is_empty() && unpacked.is_empty() && combined.is_none() {
        return Ok(None);
    }
    Ok(Some(PartDigest {
        stored,
        unpacked,
        inside: 0,
        combined,
    }))
}

impl Listed {
    /// The file as an entry without its data.
    fn item(&self, header: &Header) -> Result<Item, ArchiveError> {
        let kind = Kind::of_mode(self.mode);
        let mut item = Item::new(self.path.clone(), kind.clone());
        item.mode = Some(self.mode & 0o7777);
        item.modified = self.modified.map(|time| time as i64);
        item.owner = self.owner.clone();
        item.group = self.group.clone();
        item.offset = header.window.start;
        match kind {
            Kind::File => item.size = self.size,
            Kind::Symlink => item.target.clone_from(&self.target),
            Kind::CharDevice | Kind::BlockDevice => {
                item.device = Some((self.device >> 8, self.device & 0xff));
            }
            _ => {}
        }
        Ok(item)
    }

    /// The set of hard links the file may belong to.
    fn links(&self) -> Option<(u64, u64)> {
        self.node
            .filter(|_| self.flags & GHOST == 0 && Kind::of_mode(self.mode) == Kind::File)
    }
}

/// List the payload, and join its members with the files of the header. The
/// answer also says whether a digest that covers the header matched.
fn read_payload(
    opening: &Opening<'_>,
    contents: &mut Contents,
    mut part: Part,
    files: &[Listed],
    header: &Header,
) -> Result<(Vec<Item>, bool), ArchiveError> {
    // The last file of a set of hard links has its data.
    let mut sets: HashMap<(u64, u64), (usize, u32)> = HashMap::new();
    for (index, file) in files.iter().enumerate() {
        if let Some(node) = file.links() {
            let set = sets.entry(node).or_default();
            *set = (index, set.1 + 1);
        }
    }
    let sizes = |index: u32| {
        let index = usize::try_from(index).ok()?;
        let file = files.get(index)?;
        Some(match Kind::of_mode(file.mode) {
            Kind::File if file.links().is_some_and(|node| sets[&node].0 != index) => 0,
            Kind::File | Kind::Symlink => file.size,
            _ => 0,
        })
    };
    let decoded = !part.is_stored();
    let mut input = opening.open(&part)?;
    let listing = cpio::list(opening, input.input(), decoded, Some(&sizes), false)?;
    contents.fact("CPIO layout", cpio::layouts(&listing.members));
    note_end(contents, &listing, "payload");
    part.end = listing.end;
    let any = !listing.members.is_empty();
    let what = "payload";
    finish_part(opening, contents, &mut part, &mut input, what, any)?;
    let unknown = header.number(tag::PAYLOAD_DIGEST_ALGO)?.filter(|&n| {
        algorithm(n).is_none()
            && (header.has(tag::PAYLOAD_SHA256) || header.has(tag::PAYLOAD_SHA256_ALT))
    });
    if let Some(number) = unknown {
        let message = format!(
            "ArcForge did not check the payload digest that uses unknown algorithm {number}."
        );
        contents.warnings.push(message.clone());
        contents.checks.push(message);
    }
    // Only the combined check includes the header bytes.
    let attested = part.covered
        && part
            .digest
            .as_ref()
            .is_some_and(|digest| digest.combined.is_some());
    match &part.digest {
        Some(digest) => {
            for (what, names) in digest.descriptions() {
                contents.checks.push(format!(
                    "ArcForge checked the {what} against {names} when the package was opened."
                ));
            }
        }
        None if unknown.is_none() => contents
            .checks
            .push("The package records no digest of its payload.".into()),
        None => {}
    }
    let part_index = contents.parts.len();
    contents.parts.push(part);

    let by_path: HashMap<&[u8], usize> = files
        .iter()
        .enumerate()
        .map(|(index, file)| (file.path.as_slice(), index))
        .collect();
    let digest_algorithm = match header.number(tag::FILE_DIGEST_ALGO)? {
        None => Some(Algorithm::Md5),
        Some(number) => algorithm(number),
    };
    if digest_algorithm.is_none() && files.iter().any(|file| !file.digest.is_empty()) {
        contents
            .warnings
            .push("The digests of the files use an algorithm ArcForge does not compute.".into());
    }
    // Items in the order of the payload, so that an extraction decodes it
    // once, whatever order the header has.
    let mut items: Vec<Item> = Vec::new();
    let mut places: HashMap<usize, usize> = HashMap::new();
    let mut extra = Vec::new();
    for member in listing.members {
        let file = if member.layout == cpio::Layout::Stripped {
            Some(member.index as usize)
        } else {
            let name = part::trim_current(&member.name);
            by_path
                .get(name.strip_prefix(b"/").unwrap_or(name))
                .copied()
        };
        let Some(index) = file.filter(|index| !places.contains_key(index)) else {
            extra.push(member);
            continue;
        };
        let file = &files[index];
        let mut item = file.item(header)?;
        item.offset = member.header_offset;
        if item.kind == Kind::File {
            item.size = member.size;
            item.body = Body::Range {
                part: part_index,
                offset: member.data_offset,
            };
            if let (Some(algorithm), false) = (digest_algorithm, file.digest.is_empty()) {
                let digest = std::str::from_utf8(&file.digest).ok();
                match digest.and_then(|digest| Recorded::from_hex(algorithm, digest)) {
                    Some(digest) => item.check = Some(Check::Digest(digest)),
                    None => item
                        .warnings
                        .push("The digest the package header lists is malformed.".into()),
                }
            }
        }
        places.insert(index, items.len());
        items.push(item);
    }
    let mut missing = 0_u64;
    for (index, file) in files.iter().enumerate() {
        if file.flags & GHOST != 0 {
            continue;
        }
        let place = places.get(&index).copied();
        let source = file
            .links()
            .filter(|node| sets[node].1 > 1 && sets[node].0 != index)
            .and_then(|node| places.get(&sets[&node].0).copied());
        match (place, source) {
            // A link stored without the data its set has at the end.
            (Some(place), Some(source)) if items[place].size == 0 && items[source].size > 0 => {
                items[place].shares = Some(source);
                items[place].body = Body::None;
                items[place].check = None;
            }
            (Some(place), _) => {
                if items[place].kind == Kind::File && items[place].size != file.size {
                    let size = file.size;
                    items[place].warnings.push(format!(
                        "The package header gives this file {size} bytes, not what the payload has."
                    ));
                }
            }
            (None, _) => {
                missing += 1;
                let mut item = file.item(header)?;
                if item.kind == Kind::File {
                    item.body = Body::Missing("the payload does not have this file".into());
                }
                item.warnings
                    .push("The payload does not have this entry of the package header.".into());
                items.push(item);
            }
        }
    }
    if missing > 0 {
        opening.count_members(missing)?;
        if contents.damage.is_none() {
            contents.damaged(format!(
                "the payload lacks {missing} entries the package header lists"
            ));
        }
    }
    for item in &mut items {
        item.attested = attested;
    }
    if !extra.is_empty() {
        contents.warnings.push(format!(
            "The payload has {} entries the package header does not list.",
            extra.len()
        ));
        // A header without a name says nothing but the number of a file
        // that is listed already.
        extra.retain(|member| member.layout != cpio::Layout::Stripped);
        items.extend(
            cpio::items(&extra, part_index, &"".into(), false)
                .into_iter()
                .map(|mut item| {
                    item.shares = item.shares.map(|shared| shared + items.len());
                    item.warnings
                        .push("The package header does not list this entry.".into());
                    item
                })
                .collect::<Vec<_>>(),
        );
    }
    Ok((items, attested))
}

/// The package's own data: the two headers as they are, and each script as
/// a file of text. The text is data of the header; nothing runs it.
/// `compared` says that a digest of the header matched.
fn own_data(
    opening: &Opening<'_>,
    signature: &Header,
    header: &Header,
    compared: bool,
) -> Result<Vec<Item>, ArchiveError> {
    let folder: Arc<str> = PACKAGE_DATA.into();
    let range = |name: String, offset: u64, size: u64| {
        let mut item = Item::new(name.into_bytes(), Kind::File).inside(&folder);
        item.utf8 = true;
        item.size = size;
        item.offset = offset;
        item.body = Body::Range { part: 0, offset };
        item
    };
    let mut items = vec![
        range(
            "Signature Header".into(),
            signature.window.start,
            signature.window.length,
        ),
        range("Header".into(), header.window.start, header.window.length),
    ];
    items[1].compared = compared;
    for (text, program, name) in SCRIPTS {
        let texts = header.strings(text)?;
        let programs = header.strings(program)?;
        opening.count_members(texts.len() as u64)?;
        for (index, (at, script)) in texts.iter().enumerate() {
            let name = if texts.len() > 1 {
                format!("Scripts/{name}-{}", index + 1)
            } else {
                format!("Scripts/{name}")
            };
            let mut item = range(name, header.window.start + *at as u64, script.len() as u64);
            item.compared = compared;
            if let Some((_, program)) = programs.get(index) {
                item.facts
                    .push(("Interpreter", String::from_utf8_lossy(program).into_owned()));
            }
            items.push(item);
        }
    }
    opening.count_members(2)?;
    Ok(items)
}

/// What Info shows for the package.
fn describe(
    contents: &mut Contents,
    lead: &[u8],
    signature: &Header,
    header: &Header,
    matched: &[&str],
) -> Result<(), ArchiveError> {
    let mut fact = |label, value: Option<String>| {
        if let Some(value) = value {
            contents.facts.push(FormatDetail::new(label, value));
        }
    };
    fact("Name", header.text(tag::NAME)?);
    let version = header.text(tag::VERSION)?.map(|version| {
        let release = header.text(tag::RELEASE).ok().flatten();
        release.map_or(version.clone(), |release| format!("{version}-{release}"))
    });
    let version = match (header.number(tag::EPOCH)?, version) {
        (Some(epoch), Some(version)) => Some(format!("{epoch}:{version}")),
        (_, version) => version,
    };
    fact("Version", version);
    let source = header.has(tag::SOURCE_PACKAGE) || u16::from_be_bytes([lead[6], lead[7]]) == 1;
    fact(
        "Architecture",
        header.text(tag::ARCH)?.map(|arch| {
            if source {
                format!("{arch} (source package)")
            } else {
                arch
            }
        }),
    );
    fact("Operating system", header.text(tag::OS)?);
    let size = match header.number(tag::LONG_SIZE)? {
        Some(size) => Some(size),
        None => header.number(tag::SIZE)?,
    };
    fact("Installed size", size.map(|size| format!("{size} bytes")));
    for (label, tag) in [
        ("Summary", tag::SUMMARY),
        ("Description", tag::DESCRIPTION),
        ("License", tag::LICENSE),
        ("Vendor", tag::VENDOR),
        ("Packager", tag::PACKAGER),
        ("Group", tag::GROUP),
        ("Homepage", tag::URL),
        ("Source package", tag::SOURCE_RPM),
        ("Build host", tag::BUILD_HOST),
    ] {
        fact(label, header.text(tag)?);
    }
    let built = header.number(tag::BUILD_TIME)?;
    fact("Built", built.and_then(|time| part::utc_text(time as i64)));
    fact("Built with RPM", header.text(tag::RPM_VERSION)?);
    let mut scripts = Vec::new();
    for (text, program, name) in SCRIPTS {
        let programs = header.strings(program)?;
        if header.has(text) {
            scripts.push(name.to_owned());
        } else if let Some((_, program)) = programs.first() {
            let program = String::from_utf8_lossy(program);
            scripts.push(format!("{name} (runs {program}, no text)"));
        }
    }
    if !scripts.is_empty() {
        let scripts = format!("{} (shown, never run)", scripts.join(", "));
        fact("Scripts", Some(scripts));
    }
    let ghosts = header
        .numbers(tag::FILE_FLAGS)?
        .unwrap_or_default()
        .into_iter()
        .filter(|flags| *flags as u32 & GHOST != 0)
        .count();
    if ghosts > 0 {
        fact(
            "Files without data",
            Some(format!(
                "{ghosts} the package owns and does not hold (ghost)"
            )),
        );
    }
    let format = match header.number(tag::RPM_FORMAT)? {
        Some(format) => format.to_string(),
        None if header.has(tag::IMMUTABLE) => "4".to_owned(),
        None => "3".to_owned(),
    };
    fact("Package format", Some(format!("RPM {format}")));
    fact(
        "Header digest",
        Some(if matched.is_empty() {
            "None".to_owned()
        } else {
            format!("{}, matches", labels(matched))
        }),
    );
    let signatures: Vec<&str> = [
        (tag::SIG_OPENPGP, "OpenPGP"),
        (tag::SIG_RSA, "RSA, of the header"),
        (tag::SIG_DSA, "DSA, of the header"),
        (tag::SIG_PGP, "PGP"),
        (tag::SIG_PGP5, "PGP 5"),
        (tag::SIG_GPG, "GPG"),
    ]
    .into_iter()
    .filter(|(tag, _)| signature.has(*tag))
    .map(|(_, name)| name)
    .collect();
    fact(
        "Signature",
        Some(if signatures.is_empty() {
            "None in the file".to_owned()
        } else {
            format!("Present, not checked ({})", signatures.join("; "))
        }),
    );
    Ok(())
}
