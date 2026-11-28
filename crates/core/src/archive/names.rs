//! Lossless filename evidence and explicit ZIP decoding policy.
//!
//! Filename decoding never changes source bytes or interprets file contents.

use std::collections::BTreeMap;
use std::fmt;

use serde::Serialize;

use super::EntryId;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum FilenameEncoding {
    #[serde(rename = "utf-8")]
    Utf8,
    #[serde(rename = "cp437")]
    Cp437,
    #[serde(rename = "cp866")]
    Cp866,
    #[serde(rename = "windows-1251")]
    Windows1251,
    #[serde(rename = "windows-1252")]
    Windows1252,
    #[serde(rename = "koi8-r")]
    Koi8R,
    #[serde(rename = "koi8-u")]
    Koi8U,
    #[serde(rename = "shift-jis")]
    ShiftJis,
    #[serde(rename = "gbk")]
    Gbk,
    #[serde(rename = "big5")]
    Big5,
    #[serde(rename = "euc-kr")]
    EucKr,
}

impl FilenameEncoding {
    pub const ALL: &[Self] = &[
        Self::Utf8,
        Self::Cp437,
        Self::Cp866,
        Self::Windows1251,
        Self::Windows1252,
        Self::Koi8R,
        Self::Koi8U,
        Self::ShiftJis,
        Self::Gbk,
        Self::Big5,
        Self::EucKr,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Cp437 => "cp437",
            Self::Cp866 => "cp866",
            Self::Windows1251 => "windows-1251",
            Self::Windows1252 => "windows-1252",
            Self::Koi8R => "koi8-r",
            Self::Koi8U => "koi8-u",
            Self::ShiftJis => "shift-jis",
            Self::Gbk => "gbk",
            Self::Big5 => "big5",
            Self::EucKr => "euc-kr",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Cp437 => "CP437 (DOS)",
            Self::Cp866 => "CP866 (DOS Cyrillic)",
            Self::Windows1251 => "Windows-1251",
            Self::Windows1252 => "Windows-1252",
            Self::Koi8R => "KOI8-R",
            Self::Koi8U => "KOI8-U",
            Self::ShiftJis => "Shift JIS (WHATWG)",
            Self::Gbk => "GBK (WHATWG)",
            Self::Big5 => "Big5 (WHATWG)",
            Self::EucKr => "EUC-KR (WHATWG)",
        }
    }

    pub fn parse(label: &str) -> Option<Self> {
        match label.to_ascii_lowercase().as_str() {
            "utf-8" | "utf8" => Some(Self::Utf8),
            "cp437" | "ibm437" => Some(Self::Cp437),
            "cp866" | "ibm866" => Some(Self::Cp866),
            "windows-1251" | "cp1251" => Some(Self::Windows1251),
            "windows-1252" | "cp1252" => Some(Self::Windows1252),
            "koi8-r" => Some(Self::Koi8R),
            "koi8-u" => Some(Self::Koi8U),
            "shift-jis" | "shift_jis" => Some(Self::ShiftJis),
            "gbk" => Some(Self::Gbk),
            "big5" => Some(Self::Big5),
            "euc-kr" => Some(Self::EucKr),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct FilenameChoice {
    /// None means automatic metadata resolution with provisional CP437 fallback.
    pub encoding: Option<FilenameEncoding>,
    /// Explicit recovery ignores filename declarations and decodes original bytes.
    pub recovery: bool,
    /// Select a validated, header-qualified representation for one entry.
    pub representation: Option<NameCandidateId>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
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
    EscapedBytes,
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
        let mut result = automatic_display(central.raw, &evidence, choice.encoding);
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
        let mut result = automatic_display(central.raw, &evidence, choice.encoding);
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
    let result = undeclared_display(central.raw);
    if result.state == NameState::Provisional {
        evidence.diagnostics.decision("Unmarked non-ASCII filename: CP437 is provisional, not detected. Select a filename encoding if needed.");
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
            names
                .diagnostics
                .metadata(origin, "Truncated ZIP extra-field header.");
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
    undeclared_display(raw)
}

fn undeclared_display(raw: &[u8]) -> NameResolution {
    if raw.is_ascii() {
        plain_resolution(
            raw.iter().map(|byte| char::from(*byte)).collect(),
            None,
            NameProvenance::Ascii,
            NameState::Resolved,
        )
    } else {
        plain_resolution(
            decode_cp437(raw),
            Some(FilenameEncoding::Cp437),
            NameProvenance::ProvisionalCp437,
            NameState::Provisional,
        )
    }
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

fn decode(raw: &[u8], encoding: FilenameEncoding) -> Option<String> {
    let decoder = match encoding {
        FilenameEncoding::Utf8 => return std::str::from_utf8(raw).ok().map(str::to_owned),
        FilenameEncoding::Cp437 => return Some(decode_cp437(raw)),
        FilenameEncoding::Cp866 => encoding_rs::IBM866,
        FilenameEncoding::Windows1251 => encoding_rs::WINDOWS_1251,
        FilenameEncoding::Windows1252 => encoding_rs::WINDOWS_1252,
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
    let mut result = String::new();
    for character in value.chars() {
        match character {
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            '\\' => result.push_str("\\\\"),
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
    raw.iter()
        .map(|byte| {
            if *byte < 128 {
                char::from(*byte)
            } else {
                CP437_HIGH[usize::from(*byte - 128)]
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

#[cfg(test)]
#[path = "names_tests.rs"]
mod tests;
