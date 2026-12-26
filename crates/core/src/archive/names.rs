//! Lossless filename evidence and explicit ZIP decoding policy.
//!
//! Filename decoding never changes source bytes or interprets file contents.

use std::collections::BTreeMap;
use std::fmt;

use serde::Serialize;

use super::EntryId;
use super::zip_metadata::policy::is_alignment_tail;

mod dos_pages;

/// Explicit filename codecs. Serialization uses each registry entry's canonical name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FilenameEncoding {
    Utf8,
    Cp437,
    Cp737,
    Cp775,
    Cp850,
    Cp852,
    Cp857,
    Cp862,
    Cp866,
    Windows874,
    Windows1250,
    Windows1251,
    Windows1252,
    Windows1253,
    Windows1254,
    Windows1255,
    Windows1256,
    Windows1257,
    Windows1258,
    Koi8R,
    Koi8U,
    ShiftJis,
    Gbk,
    Big5,
    EucKr,
}

/// One mapping contract used by selectors, option parsing and diagnostics.
///
/// Aliases are explicit ArcForge spellings for the same mapping, not requests to
/// the operating system or the broad WHATWG web-label resolver.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct FilenameCodec {
    pub canonical_name: &'static str,
    pub label: &'static str,
    pub aliases: &'static [&'static str],
    pub mapping: &'static str,
}

impl FilenameEncoding {
    /// The order in which codecs appear in the desktop selector and CLI help.
    pub const ALL: &[Self] = &[
        Self::Utf8,
        Self::Cp437,
        Self::Cp737,
        Self::Cp775,
        Self::Cp850,
        Self::Cp852,
        Self::Cp857,
        Self::Cp862,
        Self::Cp866,
        Self::Windows874,
        Self::Windows1250,
        Self::Windows1251,
        Self::Windows1252,
        Self::Windows1253,
        Self::Windows1254,
        Self::Windows1255,
        Self::Windows1256,
        Self::Windows1257,
        Self::Windows1258,
        Self::Koi8R,
        Self::Koi8U,
        Self::ShiftJis,
        Self::Gbk,
        Self::Big5,
        Self::EucKr,
    ];

    pub const fn codec(self) -> FilenameCodec {
        let (canonical_name, label, aliases, mapping): (_, _, &[_], _) = match self {
            Self::Utf8 => (
                "utf-8",
                "UTF-8",
                &["utf8"],
                "Strict UTF-8; no BOM stripping or normalization",
            ),
            Self::Cp437 => (
                "cp437",
                "CP437 (DOS)",
                &["ibm437"],
                "zip-rs 9.8.2 CP437 table; bytes 0x00..0x7f retain their code points",
            ),
            Self::Cp737 => (
                "cp737",
                "CP737 (DOS Greek)",
                &["ibm737"],
                "Unicode's Microsoft CP737.TXT table, from CPython's cp737 codec; all 256 bytes defined",
            ),
            Self::Cp775 => (
                "cp775",
                "CP775 (DOS Baltic)",
                &["ibm775"],
                "Unicode's Microsoft CP775.TXT table, from CPython's cp775 codec; all 256 bytes defined",
            ),
            Self::Cp850 => (
                "cp850",
                "CP850 (DOS Latin-1)",
                &["ibm850", "850", "csPC850Multilingual"],
                "Unicode cp850_DOSLatin1 table 2.00 (1996-04-24); all 256 bytes defined",
            ),
            Self::Cp852 => (
                "cp852",
                "CP852 (DOS Central European)",
                &["ibm852"],
                "Unicode's Microsoft CP852.TXT table, from CPython's cp852 codec; all 256 bytes defined",
            ),
            Self::Cp857 => (
                "cp857",
                "CP857 (DOS Turkish)",
                &["ibm857"],
                "Unicode's Microsoft CP857.TXT table, from CPython's cp857 codec; 0xD5, 0xE7 and 0xF2 are undefined",
            ),
            Self::Cp862 => (
                "cp862",
                "CP862 (DOS Hebrew)",
                &["ibm862"],
                "Unicode's Microsoft CP862.TXT table, from CPython's cp862 codec; all 256 bytes defined",
            ),
            Self::Cp866 => (
                "cp866",
                "CP866 (DOS Cyrillic)",
                &["ibm866"],
                "encoding_rs 0.8.44 IBM866 (WHATWG)",
            ),
            Self::Windows874 => (
                "windows-874",
                "Windows-874 (Thai)",
                &["cp874"],
                "encoding_rs 0.8.44 windows-874 (WHATWG), including C1 mappings for historical holes; 0xDB..0xDE and 0xFC..0xFF are undefined",
            ),
            Self::Windows1250 => (
                "windows-1250",
                "Windows-1250 (Central European)",
                &["cp1250"],
                "encoding_rs 0.8.44 windows-1250 (WHATWG), including C1 mappings for historical holes",
            ),
            Self::Windows1251 => (
                "windows-1251",
                "Windows-1251 (Cyrillic)",
                &["cp1251"],
                "encoding_rs 0.8.44 windows-1251 (WHATWG), including 0x98 -> U+0098",
            ),
            Self::Windows1252 => (
                "windows-1252",
                "Windows-1252 (Western European)",
                &["cp1252"],
                "encoding_rs 0.8.44 windows-1252 (WHATWG), including C1 mappings for historical holes",
            ),
            Self::Windows1253 => (
                "windows-1253",
                "Windows-1253 (Greek)",
                &["cp1253"],
                "encoding_rs 0.8.44 windows-1253 (WHATWG), including C1 mappings for historical holes; 0xAA, 0xD2 and 0xFF are undefined",
            ),
            Self::Windows1254 => (
                "windows-1254",
                "Windows-1254 (Turkish)",
                &["cp1254"],
                "encoding_rs 0.8.44 windows-1254 (WHATWG), including C1 mappings for historical holes",
            ),
            Self::Windows1255 => (
                "windows-1255",
                "Windows-1255 (Hebrew)",
                &["cp1255"],
                "encoding_rs 0.8.44 windows-1255 (WHATWG), including C1 mappings for historical holes and 0xCA -> U+05BA; 0xD9..0xDF, 0xFB, 0xFC and 0xFF are undefined",
            ),
            Self::Windows1256 => (
                "windows-1256",
                "Windows-1256 (Arabic)",
                &["cp1256"],
                "encoding_rs 0.8.44 windows-1256 (WHATWG), all 256 bytes defined",
            ),
            Self::Windows1257 => (
                "windows-1257",
                "Windows-1257 (Baltic)",
                &["cp1257"],
                "encoding_rs 0.8.44 windows-1257 (WHATWG), including C1 mappings for historical holes; 0xA1 and 0xA5 are undefined",
            ),
            Self::Windows1258 => (
                "windows-1258",
                "Windows-1258 (Vietnamese)",
                &["cp1258"],
                "encoding_rs 0.8.44 windows-1258 (WHATWG), including C1 mappings for historical holes",
            ),
            Self::Koi8R => (
                "koi8-r",
                "KOI8-R",
                &[],
                "encoding_rs 0.8.44 KOI8-R (WHATWG)",
            ),
            Self::Koi8U => (
                "koi8-u",
                "KOI8-U (WHATWG)",
                &[],
                "encoding_rs 0.8.44 KOI8-U (WHATWG), including Belarusian letters",
            ),
            Self::ShiftJis => (
                "shift-jis",
                "Shift JIS (WHATWG)",
                &["shift_jis"],
                "encoding_rs 0.8.44 Shift_JIS (WHATWG); not a Windows-932 alias",
            ),
            Self::Gbk => (
                "gbk",
                "GBK (WHATWG)",
                &[],
                "encoding_rs 0.8.44 GBK (WHATWG); not a Windows-936 alias",
            ),
            Self::Big5 => (
                "big5",
                "Big5 (WHATWG)",
                &[],
                "encoding_rs 0.8.44 Big5 (WHATWG); not a Windows-950 alias",
            ),
            Self::EucKr => (
                "euc-kr",
                "EUC-KR (WHATWG)",
                &[],
                "encoding_rs 0.8.44 EUC-KR (WHATWG); not a Windows-949 alias",
            ),
        };
        FilenameCodec {
            canonical_name,
            label,
            aliases,
            mapping,
        }
    }

    pub const fn as_str(self) -> &'static str {
        self.codec().canonical_name
    }

    pub const fn label(self) -> &'static str {
        self.codec().label
    }

    pub fn parse(label: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|encoding| {
            let codec = encoding.codec();
            codec.canonical_name.eq_ignore_ascii_case(label)
                || codec
                    .aliases
                    .iter()
                    .any(|alias| alias.eq_ignore_ascii_case(label))
        })
    }
}

impl Serialize for FilenameEncoding {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for FilenameEncoding {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::parse(&value).ok_or_else(|| serde::de::Error::custom("invalid filename encoding"))
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilenameChoice {
    /// None means that the metadata decides, then the bytes when they are
    /// UTF-8, and else CP437 provisionally.
    pub encoding: Option<FilenameEncoding>,
    /// Explicit recovery ignores filename declarations and decodes original bytes.
    pub recovery: bool,
    /// Select a validated, header-qualified representation for one entry.
    pub representation: Option<NameCandidateId>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilenamePolicy {
    pub archive: FilenameChoice,
    pub entries: BTreeMap<EntryId, FilenameChoice>,
}

impl FilenamePolicy {
    pub fn choice_for(&self, entry_id: EntryId) -> FilenameChoice {
        self.entries.get(&entry_id).copied().unwrap_or(self.archive)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.archive.representation.is_some() {
            return Err(
                "a filename representation must be selected for an individual entry".into(),
            );
        }
        if std::iter::once(&self.archive)
            .chain(self.entries.values())
            .any(|choice| {
                choice.representation.is_some() && (choice.encoding.is_some() || choice.recovery)
            })
        {
            return Err(
                "a filename representation cannot be combined with a fallback or recovery encoding"
                    .into(),
            );
        }
        if std::iter::once(&self.archive)
            .chain(self.entries.values())
            .any(|choice| choice.recovery && choice.encoding.is_none())
        {
            return Err("filename recovery requires an explicit encoding".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NameProvenance {
    DeclaredUtf8,
    UnicodePath,
    UserFallback,
    Ascii,
    ProvisionalCp437,
    Recovery,
    StagedRename,
    StagedDiskInput,
    StagedUtf8Conversion,
    EscapedBytes,
    /// Derived from the compressed file's own name, for a single-file
    /// stream whose format stores no name, or whose stored name is not used.
    SourceName,
    /// Valid UTF-8 that nothing declares, such as in a TAR header without a
    /// PAX `hdrcharset`, or in a ZIP of `zip` on Linux. The bytes say so.
    UndeclaredUtf8,
    /// Legacy bytes decoded with the encoding detected from all names in the
    /// archive. Provisional until the user confirms or chooses another.
    DetectedEncoding,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NameState {
    Resolved,
    Provisional,
    Conflict,
    Invalid,
}

/// Original evidence borrowed from one ZIP header. A header field is bounded by
/// its on-disk u16 length; the provider owns and retains the source bytes.
#[derive(Clone, Copy, Debug)]
pub struct HeaderNameEvidence<'a> {
    pub raw: &'a [u8],
    pub flags: u16,
    pub extra: &'a [u8],
}

/// Stable provenance within an entry's immutable metadata revision.
/// Unicode offsets identify the extra-field header, not its UTF-8 payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NameCandidateId {
    CentralEfs,
    LocalEfs,
    CentralUnicode(u16),
    LocalUnicode(u16),
    CentralRaw(FilenameEncoding),
    LocalRaw(FilenameEncoding),
}

impl NameCandidateId {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "central-efs" => Some(Self::CentralEfs),
            "local-efs" => Some(Self::LocalEfs),
            _ => {
                let (kind, argument) = value.split_once(':')?;
                match kind {
                    "central-unicode" | "local-unicode" => {
                        if argument.is_empty()
                            || !argument.bytes().all(|byte| byte.is_ascii_digit())
                        {
                            return None;
                        }
                        let offset = argument.parse().ok()?;
                        Some(if kind == "central-unicode" {
                            Self::CentralUnicode(offset)
                        } else {
                            Self::LocalUnicode(offset)
                        })
                    }
                    "central-raw" => FilenameEncoding::parse(argument).map(Self::CentralRaw),
                    "local-raw" => FilenameEncoding::parse(argument).map(Self::LocalRaw),
                    _ => None,
                }
            }
        }
    }
}

impl fmt::Display for NameCandidateId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CentralEfs => formatter.write_str("central-efs"),
            Self::LocalEfs => formatter.write_str("local-efs"),
            Self::CentralUnicode(offset) => write!(formatter, "central-unicode:{offset}"),
            Self::LocalUnicode(offset) => write!(formatter, "local-unicode:{offset}"),
            Self::CentralRaw(encoding) => write!(formatter, "central-raw:{}", encoding.as_str()),
            Self::LocalRaw(encoding) => write!(formatter, "local-raw:{}", encoding.as_str()),
        }
    }
}

impl Serialize for NameCandidateId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for NameCandidateId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::parse(&value)
            .ok_or_else(|| serde::de::Error::custom("invalid filename representation"))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct NameCandidate {
    pub id: NameCandidateId,
    pub display: String,
    pub encoding: Option<FilenameEncoding>,
    pub provenance: NameProvenance,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct NameResolution {
    /// Exact interpreted Unicode, or an explicitly escaped byte view if invalid.
    pub display: String,
    pub encoding: Option<FilenameEncoding>,
    pub provenance: NameProvenance,
    pub state: NameState,
    pub diagnostics: Vec<String>,
    /// Bounded validated alternatives, preserving each declaration's origin.
    pub candidates: Vec<NameCandidate>,
    /// Set only by an explicit representation choice, never by raw recovery.
    pub selected_candidate: Option<NameCandidateId>,
}

impl NameResolution {
    /// The name as text to show, with what [`escape_display`] escapes
    /// escaped once: bytes that do not decode are already spelled `\xNN`.
    pub fn shown(&self) -> String {
        if self.provenance == NameProvenance::EscapedBytes {
            self.display.clone()
        } else {
            escape_display(&self.display)
        }
    }
}

const MAX_HEADER_BYTES: usize = u16::MAX as usize;
const MAX_NAME_CANDIDATES: usize = 64;
const MAX_METADATA_DIAGNOSTICS: usize = 24;
const MAX_DIAGNOSTICS: usize = 32;

/// Resolve central-only evidence for callers that do not have a local header.
/// Archive operations use `resolve_names` with the retained local evidence.
pub fn resolve_name(
    raw: &[u8],
    flags: u16,
    extra: &[u8],
    choice: FilenameChoice,
) -> NameResolution {
    resolve_names(HeaderNameEvidence { raw, flags, extra }, None, choice)
}

/// Reconcile all bounded name declarations before selecting an interpreted path.
/// This does not validate a name for filesystem placement or alter source bytes.
pub fn resolve_names(
    central: HeaderNameEvidence<'_>,
    local: Option<HeaderNameEvidence<'_>>,
    choice: FilenameChoice,
) -> NameResolution {
    resolve_names_from(central, local, choice, NameOrigin::default())
}

/// The fewest characters outside ASCII with which a name from DOS or Windows
/// is UTF-8 for sure. In the words of seven languages, at most 0.03% in one of
/// their code pages are valid UTF-8 with so many by accident, and up to 2.2%
/// with fewer (docs/filename-codecs.md).
const SURE_UTF8_CHARACTERS: usize = 4;

/// What is known about a name that declares no encoding, besides its bytes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct NameOrigin {
    /// The entry says that it comes from DOS or Windows, whose programs write
    /// names in a code page.
    pub code_page_system: bool,
    /// Another name of the archive declares no encoding and is not UTF-8.
    pub other_encoding: bool,
}

/// Whether `raw` is a name that is not UTF-8 and that `flags` and `extra` say
/// nothing about.
pub(super) fn in_code_page(header: HeaderNameEvidence<'_>) -> bool {
    !header.raw.is_ascii()
        && header.flags & (1 << 11) == 0
        && std::str::from_utf8(header.raw).is_err()
        && !has_field(header.extra, 0x7075)
}

/// Whether `extra` has the field `wanted`.
fn has_field(mut extra: &[u8], wanted: u16) -> bool {
    while let [a, b, c, d, rest @ ..] = extra {
        if u16::from_le_bytes([*a, *b]) == wanted {
            return true;
        }
        extra = rest
            .get(usize::from(u16::from_le_bytes([*c, *d]))..)
            .unwrap_or_default();
    }
    false
}

/// [`resolve_names`] for a name whose `origin` is known.
pub(super) fn resolve_names_from(
    central: HeaderNameEvidence<'_>,
    local: Option<HeaderNameEvidence<'_>>,
    choice: FilenameChoice,
    origin: NameOrigin,
) -> NameResolution {
    let mut evidence = CollectedNames::new(choice.representation);
    if std::iter::once(central)
        .chain(local)
        .any(|header| header.raw.len() > MAX_HEADER_BYTES || header.extra.len() > MAX_HEADER_BYTES)
    {
        evidence.diagnostics.decision("ZIP filename or extra-field evidence exceeds its 65535-byte header bound; no interpretation was selected.");
        return evidence.finish(invalid(central.raw, None));
    }
    collect_header(central, HeaderOrigin::Central, &mut evidence);
    if let Some(local) = local {
        collect_header(local, HeaderOrigin::Local, &mut evidence);
    }
    let raw_encoding = match choice.representation {
        Some(NameCandidateId::CentralRaw(encoding) | NameCandidateId::LocalRaw(encoding)) => {
            Some(encoding)
        }
        _ => choice.encoding,
    };
    if let Some(encoding) = raw_encoding {
        evidence.add_raw(central.raw, HeaderOrigin::Central, encoding);
        if let Some(local) = local {
            evidence.add_raw(local.raw, HeaderOrigin::Local, encoding);
        }
    }
    let raw_mismatch = local.is_some_and(|local| local.raw != central.raw);
    if raw_mismatch {
        evidence.diagnostics.decision("Original local and central filename bytes differ; choose an explicit header-qualified representation. Fallback and raw recovery cannot resolve this disagreement.");
    }
    if evidence.conflicting_declarations {
        evidence.diagnostics.decision("Validated filename declarations disagree; choose an explicit representation or a deliberate raw-byte recovery encoding.");
    }
    if evidence.overflow {
        evidence.diagnostics.decision("The filename candidate limit (64) was exceeded. Automatic resolution is disabled; choose a validated representation by its stable ID. The complete raw evidence remains available.");
    }
    if choice.representation.is_some() && (choice.encoding.is_some() || choice.recovery) {
        evidence.diagnostics.decision(
            "An explicit representation cannot be combined with a fallback or recovery encoding.",
        );
        return evidence.finish(invalid(central.raw, None));
    }
    if let Some(id) = choice.representation {
        if let Some(candidate) = evidence
            .candidates
            .iter()
            .find(|candidate| candidate.id == id)
        {
            let mut result = from_candidate(candidate, NameState::Resolved);
            result.selected_candidate = Some(id);
            evidence.diagnostics.decision("An explicit validated representation was selected; original header bytes and alternative evidence are retained.");
            return evidence.finish(result);
        }
        evidence.diagnostics.decision("The requested filename representation is absent or invalid in this metadata revision; no fallback was applied.");
        return evidence.finish(invalid(central.raw, None));
    }
    if raw_mismatch {
        let mut result = automatic_display(central.raw, &evidence, choice.encoding, origin);
        result.state = NameState::Conflict;
        return evidence.finish(result);
    }
    if choice.recovery {
        evidence.diagnostics.decision("Explicit recovery overrides filename declarations using original header bytes; it does not select a metadata representation.");
        let result = decode_choice(
            central.raw,
            choice.encoding,
            NameProvenance::Recovery,
            &mut evidence.diagnostics,
        );
        return evidence.finish(result);
    }
    if evidence.invalid_efs {
        evidence.diagnostics.decision("At least one header declares UTF-8 with invalid filename bytes; choose a valid representation or an explicit raw-byte recovery encoding.");
        return evidence.finish(invalid(central.raw, None));
    }
    if evidence.conflicting_declarations || evidence.overflow {
        let mut result = automatic_display(central.raw, &evidence, choice.encoding, origin);
        result.state = NameState::Conflict;
        return evidence.finish(result);
    }
    if evidence.has_declaration {
        let result = from_candidate(&evidence.candidates[0], NameState::Resolved);
        return evidence.finish(result);
    }
    if choice.encoding.is_some() {
        let result = decode_choice(
            central.raw,
            choice.encoding,
            NameProvenance::UserFallback,
            &mut evidence.diagnostics,
        );
        return evidence.finish(result);
    }
    let result = undeclared_display(central.raw, origin);
    if result.state == NameState::Provisional {
        evidence.diagnostics.decision(if result.provenance == NameProvenance::UndeclaredUtf8 {
            "The bytes of this name are valid UTF-8, but it is short and comes from DOS or Windows, where a name in another encoding can look like that. UTF-8 is provisional. Select a filename encoding if needed."
        } else {
            "Unmarked non-ASCII filename: CP437 is provisional, not detected. Select a filename encoding if needed."
        });
    }
    evidence.finish(result)
}

#[derive(Clone, Copy)]
enum HeaderOrigin {
    Central,
    Local,
}

impl HeaderOrigin {
    const fn label(self) -> &'static str {
        match self {
            Self::Central => "Central header",
            Self::Local => "Local header",
        }
    }

    const fn efs(self) -> NameCandidateId {
        match self {
            Self::Central => NameCandidateId::CentralEfs,
            Self::Local => NameCandidateId::LocalEfs,
        }
    }

    const fn unicode(self, offset: u16) -> NameCandidateId {
        match self {
            Self::Central => NameCandidateId::CentralUnicode(offset),
            Self::Local => NameCandidateId::LocalUnicode(offset),
        }
    }

    const fn raw(self, encoding: FilenameEncoding) -> NameCandidateId {
        match self {
            Self::Central => NameCandidateId::CentralRaw(encoding),
            Self::Local => NameCandidateId::LocalRaw(encoding),
        }
    }
}

#[derive(Default)]
struct Diagnostics {
    messages: Vec<String>,
    omitted: bool,
}

impl Diagnostics {
    fn metadata(&mut self, origin: HeaderOrigin, message: &str) {
        // Keep space for decisions even when thousands of malformed fields precede them.
        if self.messages.len() < MAX_METADATA_DIAGNOSTICS {
            self.messages.push(format!("{}: {message}", origin.label()));
        } else {
            self.omitted = true;
        }
    }

    fn decision(&mut self, message: &str) {
        if self.messages.len() < MAX_DIAGNOSTICS {
            self.messages.push(message.into());
        } else {
            self.omitted = true;
        }
    }

    fn finish(mut self) -> Vec<String> {
        if self.omitted {
            self.messages.push("Additional metadata diagnostics omitted; the complete raw extra fields remain available.".into());
        }
        self.messages
    }
}

impl NameResolution {
    /// Read each backslash as the separator of folders, as Windows does.
    /// This follows the decoding, because 0x5c can also be the second byte
    /// of a character in Shift JIS, GBK or Big5. A backslash and a slash are
    /// one separator: install4j ends the folders of a ZIP with both.
    pub(super) fn separate_backslashes(&mut self) {
        if self.provenance != NameProvenance::EscapedBytes && self.display.contains('\\') {
            self.display = self.display.replace("\\/", "/").replace('\\', "/");
        }
    }

    /// Leave out `./` at the start, which bsdtar and others write before each
    /// name when they pack the folder they are in. That folder itself, `./`,
    /// keeps its name.
    pub(super) fn leave_out_current_folder(&mut self) {
        if self.provenance == NameProvenance::EscapedBytes {
            return;
        }
        let mut name = &*self.display;
        while let Some(rest) = name.strip_prefix("./") {
            name = rest.trim_start_matches('/');
        }
        if !name.is_empty() && name.len() < self.display.len() {
            self.display = name.to_owned();
        }
    }
}

struct CollectedNames {
    candidates: Vec<NameCandidate>,
    requested: Option<NameCandidateId>,
    has_declaration: bool,
    conflicting_declarations: bool,
    invalid_efs: bool,
    overflow: bool,
    diagnostics: Diagnostics,
}

impl CollectedNames {
    fn new(requested: Option<NameCandidateId>) -> Self {
        Self {
            candidates: Vec::new(),
            requested,
            has_declaration: false,
            conflicting_declarations: false,
            invalid_efs: false,
            overflow: false,
            diagnostics: Diagnostics::default(),
        }
    }

    fn declaration(&mut self, id: NameCandidateId, display: &str, provenance: NameProvenance) {
        if self.has_declaration && self.candidates[0].display != display {
            self.conflicting_declarations = true;
        }
        self.add(id, display, FilenameEncoding::Utf8, provenance);
        self.has_declaration = true;
    }

    fn add(
        &mut self,
        id: NameCandidateId,
        display: &str,
        encoding: FilenameEncoding,
        provenance: NameProvenance,
    ) {
        if self.candidates.len() < MAX_NAME_CANDIDATES {
            self.candidates.push(NameCandidate {
                id,
                display: display.into(),
                encoding: Some(encoding),
                provenance,
            });
        } else {
            self.overflow = true;
            // A caller may select a valid later field by its original byte offset.
            // Retain it in the bounded visible set, without hiding overflow.
            if self.requested == Some(id) {
                self.candidates[MAX_NAME_CANDIDATES - 1] = NameCandidate {
                    id,
                    display: display.into(),
                    encoding: Some(encoding),
                    provenance,
                };
            }
        }
    }

    fn add_raw(&mut self, raw: &[u8], origin: HeaderOrigin, encoding: FilenameEncoding) {
        if let Some(display) = decode(raw, encoding) {
            self.add(
                origin.raw(encoding),
                &display,
                encoding,
                NameProvenance::UserFallback,
            );
        } else {
            self.diagnostics.metadata(origin, "Original filename bytes cannot be decoded strictly with the requested raw-name codec; that candidate is unavailable.");
        }
    }

    fn finish(self, mut result: NameResolution) -> NameResolution {
        result.candidates = self.candidates;
        result.diagnostics = self.diagnostics.finish();
        result
    }
}

fn collect_header(
    header: HeaderNameEvidence<'_>,
    origin: HeaderOrigin,
    names: &mut CollectedNames,
) {
    if header.flags & (1 << 11) != 0 {
        match std::str::from_utf8(header.raw) {
            Ok(display) => names.declaration(origin.efs(), display, NameProvenance::DeclaredUtf8),
            Err(_) => {
                names.invalid_efs = true;
                names.diagnostics.metadata(
                    origin,
                    "EFS declares UTF-8, but the original filename bytes are invalid UTF-8.",
                );
            }
        }
    }
    let original_crc = crc32fast::hash(header.raw);
    let mut offset = 0;
    let mut first_unicode = None;
    while offset < header.extra.len() {
        let remaining = &header.extra[offset..];
        if remaining.len() < 4 {
            if !is_alignment_tail(remaining) {
                names
                    .diagnostics
                    .metadata(origin, "Truncated ZIP extra-field header.");
            }
            break;
        }
        let tag = u16::from_le_bytes([remaining[0], remaining[1]]);
        let length = usize::from(u16::from_le_bytes([remaining[2], remaining[3]]));
        if length > remaining.len() - 4 {
            names.diagnostics.metadata(
                origin,
                "ZIP extra-field payload exceeds its containing header.",
            );
            break;
        }
        let payload = &remaining[4..4 + length];
        let field_offset = u16::try_from(offset);
        offset += 4 + length;
        if tag == 0x0008 {
            names.diagnostics.metadata(origin, "Extended Language Encoding field 0x0008 has no defined interoperable filename layout; retained as raw evidence, not name authority.");
            continue;
        }
        if tag != 0x7075 {
            continue;
        }
        if payload.len() < 5 {
            names.diagnostics.metadata(
                origin,
                "Unicode Path field is shorter than its version/CRC header; field ignored.",
            );
            continue;
        }
        if payload[0] != 1 {
            names
                .diagnostics
                .metadata(origin, "Unsupported Unicode Path version; field ignored.");
            continue;
        }
        let expected_crc = u32::from_le_bytes([payload[1], payload[2], payload[3], payload[4]]);
        if original_crc != expected_crc {
            names.diagnostics.metadata(origin, "Unicode Path CRC does not match this header's original filename bytes; field ignored.");
            continue;
        }
        let Ok(display) = std::str::from_utf8(&payload[5..]) else {
            names.diagnostics.metadata(
                origin,
                "Unicode Path contains invalid UTF-8; field ignored.",
            );
            continue;
        };
        if let Some(first) = first_unicode {
            names.diagnostics.metadata(origin, if first == display {
                "Repeated agreeing Unicode Path declaration; each field retains its own candidate ID."
            } else {
                "Repeated Unicode Path declarations disagree; each validated field remains visible."
            });
        } else {
            first_unicode = Some(display);
        }
        // The public bound above ensures every field offset is representable.
        if let Ok(field_offset) = field_offset {
            names.declaration(
                origin.unicode(field_offset),
                display,
                NameProvenance::UnicodePath,
            );
        }
    }
}

fn from_candidate(candidate: &NameCandidate, state: NameState) -> NameResolution {
    NameResolution {
        display: candidate.display.clone(),
        encoding: candidate.encoding,
        provenance: candidate.provenance,
        state,
        diagnostics: Vec::new(),
        candidates: Vec::new(),
        selected_candidate: None,
    }
}

fn automatic_display(
    raw: &[u8],
    names: &CollectedNames,
    encoding: Option<FilenameEncoding>,
    origin: NameOrigin,
) -> NameResolution {
    if names.has_declaration {
        return from_candidate(&names.candidates[0], NameState::Resolved);
    }
    if let Some(encoding) = encoding {
        return match decode(raw, encoding) {
            Some(display) => plain_resolution(
                display,
                Some(encoding),
                NameProvenance::UserFallback,
                NameState::Resolved,
            ),
            None => invalid(raw, Some(encoding)),
        };
    }
    undeclared_display(raw, origin)
}

/// A name outside ASCII that is UTF-8 by its bytes, and whether that is sure.
pub(super) fn utf8_by_bytes(raw: &[u8], origin: NameOrigin) -> Option<(&str, NameState)> {
    let text = std::str::from_utf8(raw).ok()?;
    if !origin.code_page_system
        || text.chars().filter(|c| !c.is_ascii()).count() >= SURE_UTF8_CHARACTERS
    {
        Some((text, NameState::Resolved))
    } else {
        (!origin.other_encoding).then_some((text, NameState::Provisional))
    }
}

fn undeclared_display(raw: &[u8], origin: NameOrigin) -> NameResolution {
    if raw.is_ascii() {
        return plain_resolution(
            raw.iter().map(|byte| char::from(*byte)).collect(),
            None,
            NameProvenance::Ascii,
            NameState::Resolved,
        );
    }
    if let Some((text, state)) = utf8_by_bytes(raw, origin) {
        return plain_resolution(
            text.to_owned(),
            Some(FilenameEncoding::Utf8),
            NameProvenance::UndeclaredUtf8,
            state,
        );
    }
    plain_resolution(
        decode_cp437(raw),
        Some(FilenameEncoding::Cp437),
        NameProvenance::ProvisionalCp437,
        NameState::Provisional,
    )
}

fn plain_resolution(
    display: String,
    encoding: Option<FilenameEncoding>,
    provenance: NameProvenance,
    state: NameState,
) -> NameResolution {
    NameResolution {
        display,
        encoding,
        provenance,
        state,
        diagnostics: Vec::new(),
        candidates: Vec::new(),
        selected_candidate: None,
    }
}

fn decode_choice(
    raw: &[u8],
    encoding: Option<FilenameEncoding>,
    provenance: NameProvenance,
    diagnostics: &mut Diagnostics,
) -> NameResolution {
    let Some(encoding) = encoding else {
        diagnostics.decision("Explicit recovery requires an encoding.");
        return invalid(raw, None);
    };
    if let Some(display) = decode(raw, encoding) {
        plain_resolution(display, Some(encoding), provenance, NameState::Resolved)
    } else {
        diagnostics.decision(
            "Original filename bytes cannot be decoded strictly with the selected encoding.",
        );
        invalid(raw, Some(encoding))
    }
}

fn invalid(raw: &[u8], encoding: Option<FilenameEncoding>) -> NameResolution {
    use std::fmt::Write;
    let mut display = String::new();
    for byte in raw.iter().take(MAX_HEADER_BYTES) {
        let _ = write!(display, "\\x{byte:02x}");
    }
    if raw.len() > MAX_HEADER_BYTES {
        let _ = write!(
            display,
            "… ({} additional bytes omitted)",
            raw.len() - MAX_HEADER_BYTES
        );
    }
    plain_resolution(
        display,
        encoding,
        NameProvenance::EscapedBytes,
        NameState::Invalid,
    )
}

pub(super) fn decode(raw: &[u8], encoding: FilenameEncoding) -> Option<String> {
    let decoder = match encoding {
        FilenameEncoding::Utf8 => return std::str::from_utf8(raw).ok().map(str::to_owned),
        FilenameEncoding::Cp437 => return Some(decode_cp437(raw)),
        FilenameEncoding::Cp737 => return decode_dos(raw, &dos_pages::CP737_HIGH),
        FilenameEncoding::Cp775 => return decode_dos(raw, &dos_pages::CP775_HIGH),
        FilenameEncoding::Cp850 => return Some(decode_single_byte(raw, &CP850_HIGH)),
        FilenameEncoding::Cp852 => return decode_dos(raw, &dos_pages::CP852_HIGH),
        FilenameEncoding::Cp857 => return decode_dos(raw, &dos_pages::CP857_HIGH),
        FilenameEncoding::Cp862 => return decode_dos(raw, &dos_pages::CP862_HIGH),
        FilenameEncoding::Cp866 => encoding_rs::IBM866,
        FilenameEncoding::Windows874 => encoding_rs::WINDOWS_874,
        FilenameEncoding::Windows1250 => encoding_rs::WINDOWS_1250,
        FilenameEncoding::Windows1251 => encoding_rs::WINDOWS_1251,
        FilenameEncoding::Windows1252 => encoding_rs::WINDOWS_1252,
        FilenameEncoding::Windows1253 => encoding_rs::WINDOWS_1253,
        FilenameEncoding::Windows1254 => encoding_rs::WINDOWS_1254,
        FilenameEncoding::Windows1255 => encoding_rs::WINDOWS_1255,
        FilenameEncoding::Windows1256 => encoding_rs::WINDOWS_1256,
        FilenameEncoding::Windows1257 => encoding_rs::WINDOWS_1257,
        FilenameEncoding::Windows1258 => encoding_rs::WINDOWS_1258,
        FilenameEncoding::Koi8R => encoding_rs::KOI8_R,
        FilenameEncoding::Koi8U => encoding_rs::KOI8_U,
        FilenameEncoding::ShiftJis => encoding_rs::SHIFT_JIS,
        FilenameEncoding::Gbk => encoding_rs::GBK,
        FilenameEncoding::Big5 => encoding_rs::BIG5,
        FilenameEncoding::EucKr => encoding_rs::EUC_KR,
    };
    decoder
        .decode_without_bom_handling_and_without_replacement(raw)
        .map(|value| value.into_owned())
}

/// Render names/control bytes safely without changing the interpreted path.
pub fn escape_display(value: &str) -> String {
    escaped(value, "\\\\")
}

/// Escape a whole message, such as the text of an `ArchiveError`, for
/// display. Its paths are already quoted, so a backslash stays as it is.
pub fn escape_message(value: &str) -> String {
    escaped(value, "\\")
}

/// A path in a message, in quotes and escaped once. On Windows a backslash
/// separates folders and stays single.
pub(super) struct Quoted<'a>(pub &'a str);

impl std::fmt::Display for Quoted<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = if cfg!(windows) {
            escape_message(self.0)
        } else {
            escape_display(self.0)
        };
        write!(f, "\"{text}\"")
    }
}

fn escaped(value: &str, backslash: &str) -> String {
    let mut result = String::new();
    for character in value.chars() {
        match character {
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            '\\' => result.push_str(backslash),
            c if c.is_control()
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') =>
            {
                use std::fmt::Write;
                let _ = write!(result, "\\u{{{:x}}}", u32::from(c));
            }
            c => result.push(c),
        }
    }
    result
}

// CP437 mapping adapted from zip-rs/zip2 37a9a8156893c7bce8ac3bf5c3c7cf264f7242ba,
// src/cp437.rs (MIT). Copyright (c) 2014 Mathijs van de Nes.
// Full upstream license and source mapping: licenses/zip-rs-MIT.txt, docs/zip-browser.md.
fn decode_cp437(raw: &[u8]) -> String {
    decode_single_byte(raw, &CP437_HIGH)
}

fn decode_dos(raw: &[u8], high: &[char; 128]) -> Option<String> {
    let text = decode_single_byte(raw, high);
    (!text.contains(dos_pages::UNDEFINED)).then_some(text)
}

fn decode_single_byte(raw: &[u8], high: &[char; 128]) -> String {
    raw.iter()
        .map(|byte| {
            if *byte < 128 {
                char::from(*byte)
            } else {
                high[usize::from(*byte - 128)]
            }
        })
        .collect()
}

const CP437_HIGH: [char; 128] = [
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å', 'É', 'æ', 'Æ',
    'ô', 'ö', 'ò', 'û', 'ù', 'ÿ', 'Ö', 'Ü', '¢', '£', '¥', '₧', 'ƒ', 'á', 'í', 'ó', 'ú', 'ñ', 'Ñ',
    'ª', 'º', '¿', '⌐', '¬', '½', '¼', '¡', '«', '»', '░', '▒', '▓', '│', '┤', '╡', '╢', '╖', '╕',
    '╣', '║', '╗', '╝', '╜', '╛', '┐', '└', '┴', '┬', '├', '─', '┼', '╞', '╟', '╚', '╔', '╩', '╦',
    '╠', '═', '╬', '╧', '╨', '╤', '╥', '╙', '╘', '╒', '╓', '╫', '╪', '┘', '┌', '█', '▄', '▌', '▐',
    '▀', 'α', 'ß', 'Γ', 'π', 'Σ', 'σ', 'µ', 'τ', 'Φ', 'Θ', 'Ω', 'δ', '∞', 'φ', 'ε', '∩', '≡', '±',
    '≥', '≤', '⌠', '⌡', '÷', '≈', '°', '∙', '·', '√', 'ⁿ', '²', '■', '\u{00a0}',
];

// Derived from Unicode CP850.TXT, table 2.00 (1996-04-24).
// The unchanged table, hash, exact mapping and full Unicode-3.0 notice are
// recorded in tests/fixtures/unicode-cp850.txt and docs/filename-codecs.md.
const CP850_HIGH: [char; 128] = [
    '\u{00c7}', '\u{00fc}', '\u{00e9}', '\u{00e2}', '\u{00e4}', '\u{00e0}', '\u{00e5}', '\u{00e7}',
    '\u{00ea}', '\u{00eb}', '\u{00e8}', '\u{00ef}', '\u{00ee}', '\u{00ec}', '\u{00c4}', '\u{00c5}',
    '\u{00c9}', '\u{00e6}', '\u{00c6}', '\u{00f4}', '\u{00f6}', '\u{00f2}', '\u{00fb}', '\u{00f9}',
    '\u{00ff}', '\u{00d6}', '\u{00dc}', '\u{00f8}', '\u{00a3}', '\u{00d8}', '\u{00d7}', '\u{0192}',
    '\u{00e1}', '\u{00ed}', '\u{00f3}', '\u{00fa}', '\u{00f1}', '\u{00d1}', '\u{00aa}', '\u{00ba}',
    '\u{00bf}', '\u{00ae}', '\u{00ac}', '\u{00bd}', '\u{00bc}', '\u{00a1}', '\u{00ab}', '\u{00bb}',
    '\u{2591}', '\u{2592}', '\u{2593}', '\u{2502}', '\u{2524}', '\u{00c1}', '\u{00c2}', '\u{00c0}',
    '\u{00a9}', '\u{2563}', '\u{2551}', '\u{2557}', '\u{255d}', '\u{00a2}', '\u{00a5}', '\u{2510}',
    '\u{2514}', '\u{2534}', '\u{252c}', '\u{251c}', '\u{2500}', '\u{253c}', '\u{00e3}', '\u{00c3}',
    '\u{255a}', '\u{2554}', '\u{2569}', '\u{2566}', '\u{2560}', '\u{2550}', '\u{256c}', '\u{00a4}',
    '\u{00f0}', '\u{00d0}', '\u{00ca}', '\u{00cb}', '\u{00c8}', '\u{0131}', '\u{00cd}', '\u{00ce}',
    '\u{00cf}', '\u{2518}', '\u{250c}', '\u{2588}', '\u{2584}', '\u{00a6}', '\u{00cc}', '\u{2580}',
    '\u{00d3}', '\u{00df}', '\u{00d4}', '\u{00d2}', '\u{00f5}', '\u{00d5}', '\u{00b5}', '\u{00fe}',
    '\u{00de}', '\u{00da}', '\u{00db}', '\u{00d9}', '\u{00fd}', '\u{00dd}', '\u{00af}', '\u{00b4}',
    '\u{00ad}', '\u{00b1}', '\u{2017}', '\u{00be}', '\u{00b6}', '\u{00a7}', '\u{00f7}', '\u{00b8}',
    '\u{00b0}', '\u{00a8}', '\u{00b7}', '\u{00b9}', '\u{00b3}', '\u{00b2}', '\u{25a0}', '\u{00a0}',
];

#[cfg(test)]
#[path = "names_tests.rs"]
mod tests;
