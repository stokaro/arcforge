//! Lossless filename evidence and explicit ZIP decoding policy.
//!
//! Filename decoding never changes source bytes or interprets file contents.

use std::collections::BTreeMap;

use serde::Serialize;

use super::EntryId;

/// Explicit filename codecs. Serialization uses each registry entry's canonical name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FilenameEncoding {
    Utf8,
    Cp437,
    Cp850,
    Cp866,
    Windows1251,
    Windows1252,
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
        Self::Cp850,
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
            Self::Cp850 => (
                "cp850",
                "CP850 (DOS Latin-1)",
                &["ibm850", "850", "csPC850Multilingual"],
                "Unicode cp850_DOSLatin1 table 2.00 (1996-04-24); all 256 bytes defined",
            ),
            Self::Cp866 => (
                "cp866",
                "CP866 (DOS Cyrillic)",
                &["ibm866"],
                "encoding_rs 0.8.44 IBM866 (WHATWG)",
            ),
            Self::Windows1251 => (
                "windows-1251",
                "Windows-1251 (WHATWG)",
                &["cp1251"],
                "encoding_rs 0.8.44 windows-1251 (WHATWG), including 0x98 -> U+0098",
            ),
            Self::Windows1252 => (
                "windows-1252",
                "Windows-1252 (WHATWG)",
                &["cp1252"],
                "encoding_rs 0.8.44 windows-1252 (WHATWG), including C1 mappings for historical holes",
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

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct FilenameChoice {
    /// None means automatic metadata resolution with provisional CP437 fallback.
    pub encoding: Option<FilenameEncoding>,
    /// Explicit recovery ignores filename declarations and decodes original bytes.
    pub recovery: bool,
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

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct NameResolution {
    /// Exact interpreted Unicode, or an explicitly escaped byte view if invalid.
    pub display: String,
    pub encoding: Option<FilenameEncoding>,
    pub provenance: NameProvenance,
    pub state: NameState,
    pub diagnostics: Vec<String>,
}

pub fn resolve_name(
    raw: &[u8],
    flags: u16,
    extra: &[u8],
    choice: FilenameChoice,
) -> NameResolution {
    let mut diagnostics = Vec::new();
    let unicode_names = unicode_paths(raw, extra, &mut diagnostics);
    let declared = flags & (1 << 11) != 0;
    if choice.recovery {
        diagnostics.push(
            "Explicit recovery overrides filename declarations using original header bytes.".into(),
        );
        return decode_choice(raw, choice.encoding, NameProvenance::Recovery, diagnostics);
    }
    if declared {
        return match std::str::from_utf8(raw) {
            Ok(name) => {
                let conflict = unicode_names.iter().any(|other| other != name);
                if conflict {
                    diagnostics.push("Declared UTF-8 and validated Unicode Path metadata disagree; explicit recovery is required to resolve the conflict.".into());
                }
                NameResolution {
                    display: name.into(),
                    encoding: Some(FilenameEncoding::Utf8),
                    provenance: NameProvenance::DeclaredUtf8,
                    state: if conflict {
                        NameState::Conflict
                    } else {
                        NameState::Resolved
                    },
                    diagnostics,
                }
            }
            Err(_) => {
                diagnostics.push("EFS declares UTF-8, but the original filename bytes are invalid UTF-8; choose an explicit recovery encoding.".into());
                invalid(raw, None, diagnostics)
            }
        };
    }
    if let Some(first) = unicode_names.first() {
        let conflict = unicode_names.iter().any(|other| other != first);
        if conflict {
            diagnostics
                .push("Validated Unicode Path fields disagree; choose explicit recovery.".into());
        }
        return NameResolution {
            display: first.clone(),
            encoding: Some(FilenameEncoding::Utf8),
            provenance: NameProvenance::UnicodePath,
            state: if conflict {
                NameState::Conflict
            } else {
                NameState::Resolved
            },
            diagnostics,
        };
    }
    if choice.encoding.is_some() {
        return decode_choice(
            raw,
            choice.encoding,
            NameProvenance::UserFallback,
            diagnostics,
        );
    }
    if raw.is_ascii() {
        return NameResolution {
            display: raw.iter().map(|byte| char::from(*byte)).collect(),
            encoding: None,
            provenance: NameProvenance::Ascii,
            state: NameState::Resolved,
            diagnostics,
        };
    }
    diagnostics.push("Unmarked non-ASCII filename: CP437 is provisional, not detected. Select a filename encoding if needed.".into());
    NameResolution {
        display: decode_cp437(raw),
        encoding: Some(FilenameEncoding::Cp437),
        provenance: NameProvenance::ProvisionalCp437,
        state: NameState::Provisional,
        diagnostics,
    }
}

fn decode_choice(
    raw: &[u8],
    encoding: Option<FilenameEncoding>,
    provenance: NameProvenance,
    mut diagnostics: Vec<String>,
) -> NameResolution {
    let Some(encoding) = encoding else {
        diagnostics.push("Explicit recovery requires an encoding.".into());
        return invalid(raw, None, diagnostics);
    };
    if let Some(display) = decode(raw, encoding) {
        NameResolution {
            display,
            encoding: Some(encoding),
            provenance,
            state: NameState::Resolved,
            diagnostics,
        }
    } else {
        diagnostics.push(format!(
            "Original filename bytes cannot be decoded strictly as {}.",
            encoding.as_str()
        ));
        invalid(raw, Some(encoding), diagnostics)
    }
}

fn invalid(
    raw: &[u8],
    encoding: Option<FilenameEncoding>,
    diagnostics: Vec<String>,
) -> NameResolution {
    NameResolution {
        display: raw.iter().map(|byte| format!("\\x{byte:02x}")).collect(),
        encoding,
        provenance: NameProvenance::EscapedBytes,
        state: NameState::Invalid,
        diagnostics,
    }
}

fn decode(raw: &[u8], encoding: FilenameEncoding) -> Option<String> {
    let decoder = match encoding {
        FilenameEncoding::Utf8 => return std::str::from_utf8(raw).ok().map(str::to_owned),
        FilenameEncoding::Cp437 => return Some(decode_cp437(raw)),
        FilenameEncoding::Cp850 => return Some(decode_single_byte(raw, &CP850_HIGH)),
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

fn unicode_paths(raw: &[u8], mut extra: &[u8], diagnostics: &mut Vec<String>) -> Vec<String> {
    let mut names = Vec::new();
    let original_crc = crc32fast::hash(raw);
    let mut omitted_diagnostics = false;
    // Retain the first diagnostics without allocating one String per hostile
    // repeated field. The final public diagnostics are the same bounded view.
    let mut diagnostic = |message: &str| {
        if diagnostics.len() < 32 {
            diagnostics.push(message.into());
        } else {
            omitted_diagnostics = true;
        }
    };
    while !extra.is_empty() {
        if extra.len() < 4 {
            diagnostic("Truncated ZIP extra-field header.");
            break;
        }
        let tag = u16::from_le_bytes([extra[0], extra[1]]);
        let length = usize::from(u16::from_le_bytes([extra[2], extra[3]]));
        extra = &extra[4..];
        if length > extra.len() {
            diagnostic("ZIP extra-field payload exceeds its containing header.");
            break;
        }
        let (payload, rest) = extra.split_at(length);
        extra = rest;
        if tag != 0x7075 {
            continue;
        }
        if payload.len() < 5 {
            diagnostic("Unicode Path field is shorter than its version/CRC header.");
            continue;
        }
        if payload[0] != 1 {
            diagnostic(&format!(
                "Unsupported Unicode Path version {}; field ignored.",
                payload[0]
            ));
            continue;
        }
        let expected_crc = u32::from_le_bytes([payload[1], payload[2], payload[3], payload[4]]);
        if original_crc != expected_crc {
            diagnostic("Unicode Path CRC does not match original filename bytes; field ignored.");
            continue;
        }
        match std::str::from_utf8(&payload[5..]) {
            Ok(name) if names.len() < 2 && !names.iter().any(|existing| existing == name) => {
                names.push(name.to_owned())
            }
            Ok(_) => {}
            Err(_) => diagnostic("Unicode Path contains invalid UTF-8; field ignored."),
        }
    }
    if omitted_diagnostics {
        diagnostics.push("Additional metadata diagnostics omitted; the complete raw extra fields remain available.".into());
    }
    names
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
    decode_single_byte(raw, &CP437_HIGH)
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
