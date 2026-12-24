//! What an AppleDouble file holds, for people to read (#554): every record,
//! the Finder info field by field, each extended attribute with its value
//! decoded where its form is known, and the resource fork, each with the
//! byte range it came from.
//!
//! Inspection is lenient where extraction is strict. It reads what it can
//! from a damaged or unusual member and lists what it could not read, so
//! nothing is hidden; whether extraction treats the member as metadata
//! stays the strict test of [`super::apple_double::parse`], reported apart
//! as [`AppleDoubleInspection::not_metadata`]. No value is invented: bytes
//! that are not text are shown as bytes.
//!
//! What an inspection holds stays proportional to the member: text and
//! data are byte ranges into it, not copies; bytes that two attributes
//! share are decoded once; and what decoding produces (property list
//! objects, their strings, meanings) counts against one budget for the
//! whole member, so a small crafted file cannot expand without bound.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

use serde::Serialize;

use super::apple_double::{self as format, HEADER};
use super::destination::DestinationParent;
use super::folder::ReplacementFolder;
use super::source_files::SourceFiles;
use super::{ArchiveError, ArchiveSnapshot};

/// A part of the member, by offset and length in its bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ByteSpan {
    pub offset: u64,
    pub length: u64,
}

impl ByteSpan {
    fn new(start: usize, end: usize) -> Self {
        Self {
            offset: start as u64,
            length: (end - start) as u64,
        }
    }

    /// The bytes of this part within `member`, which it was read from.
    pub fn of<'a>(&self, member: &'a [u8]) -> &'a [u8] {
        let start = usize::try_from(self.offset).unwrap_or(usize::MAX);
        let end = start.saturating_add(usize::try_from(self.length).unwrap_or(usize::MAX));
        member.get(start..end).unwrap_or_default()
    }
}

/// One entry of the member's record table.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RecordView {
    pub id: u32,
    /// What RFC 1740 calls it, such as "resource fork".
    pub label: &'static str,
    /// Where it is; `None` when the table puts it outside the member.
    pub span: Option<ByteSpan>,
}

/// Finder info as the Finder reads it for a file or a folder.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FinderInfoView {
    /// The 32 bytes.
    pub span: ByteSpan,
    /// The layout it was read with: a folder's differs from a file's.
    pub folder: bool,
    /// Every byte is zero: nothing is set.
    pub empty: bool,
    pub fields: Vec<FinderField>,
}

/// One field of the Finder info: a readable value and its exact bytes.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FinderField {
    pub name: &'static str,
    pub value: String,
    /// The field's bytes in hex, as stored.
    pub raw: String,
}

/// One extended attribute stored in the member.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AttributeView {
    pub name: String,
    /// Its value's bytes in the member.
    pub span: ByteSpan,
    pub value: ValueView,
    /// What a name ArcForge knows means, read from the value: tags, where
    /// a file came from, the quarantine record.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meaning: Option<String>,
    /// Why Apply to Files does not set it, when it does not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_applied: Option<&'static str>,
}

/// An attribute value, decoded where its form is known.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ValueView {
    Empty,
    /// UTF-8 text without control characters other than tabs and line
    /// breaks, at `text` in the member. `nul_terminated` says it ends with
    /// one NUL byte, which `text` leaves out.
    Text {
        text: ByteSpan,
        nul_terminated: bool,
    },
    /// A binary property list (`bplist00`).
    Plist {
        root: PlistValue,
    },
    /// An XML property list, shown as its text at `text` in the member.
    XmlPlist {
        text: ByteSpan,
    },
    /// Bytes that are also part of an earlier attribute's value, which no
    /// tool writes: they are shown once, with that attribute.
    Shared,
    /// Any other bytes; `problem` says why a property list was not read.
    Binary {
        #[serde(skip_serializing_if = "Option::is_none")]
        problem: Option<String>,
    },
}

impl ValueView {
    /// The value's form in a few words.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Empty => "Empty",
            Self::Text { .. } => "Text",
            Self::Plist { .. } => "Property list",
            Self::XmlPlist { .. } => "XML property list",
            Self::Shared => "Bytes of another value",
            Self::Binary { .. } => "Binary",
        }
    }
}

/// The text at `span` in `member`, which [`ValueView::Text`] and
/// [`ValueView::XmlPlist`] found to be UTF-8.
pub fn text_of(member: &[u8], span: ByteSpan) -> &str {
    std::str::from_utf8(span.of(member)).unwrap_or_default()
}

/// A value of a binary property list.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum PlistValue {
    Null,
    Bool(bool),
    Integer(i128),
    Real(f64),
    /// Seconds since 2001-01-01 00:00:00 UTC, as the format stores it.
    Date(f64),
    /// Bytes, by their place in the member (or, from [`read_plist`], in
    /// the property list).
    Data(ByteSpan),
    String(String),
    Uid(u64),
    Array(Vec<PlistValue>),
    Dictionary(Vec<(String, PlistValue)>),
}

/// Everything readable in an AppleDouble member.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AppleDoubleInspection {
    pub size: u64,
    /// The member starts with the AppleDouble version 2 header.
    pub apple_double: bool,
    pub records: Vec<RecordView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finder_info: Option<FinderInfoView>,
    pub attributes: Vec<AttributeView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_fork: Option<ByteSpan>,
    /// What could not be read, in the order it was found.
    pub problems: Vec<String>,
    /// Why extraction treats the member as an ordinary file, or `None`
    /// when it holds only metadata.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_metadata: Option<String>,
    /// Problems found past the ones listed, which only a crafted member
    /// has.
    #[serde(skip)]
    more_problems: usize,
}

impl AppleDoubleInspection {
    /// Note what could not be read; past [`MAX_PROBLEMS`], only count it.
    fn problem(&mut self, problem: impl Into<String>) {
        if self.problems.len() < MAX_PROBLEMS {
            self.problems.push(problem.into());
        } else {
            self.more_problems += 1;
        }
    }
}

/// The largest record table read: far more than RFC 1740's 15 kinds, so a
/// damaged count does not hide the records. A longer table says how many
/// records were not shown.
const MAX_TABLE: usize = 4096;
const TABLE_START: usize = 26;
const RECORD_BYTES: usize = 12;
const ATTR_PAD: usize = 2;
const ATTR_HEADER_BYTES: usize = 36;
const ATTR_ENTRY_BYTES: usize = 11;
/// The most property list objects decoded for one value; shared objects
/// count each time they are shown, so a small list cannot expand without
/// bound.
const MAX_PLIST_VALUES: usize = 20_000;
const MAX_PLIST_DEPTH: usize = 64;
/// What decoding one member may produce, in bytes: property list objects
/// and their strings, each time a shared one is shown, and the meanings
/// read from values. Charges are not given back, so the work is bounded
/// too. Values past it stay bytes, which Copy Value and Export Value…
/// still give whole.
pub const MAX_DECODED_BYTES: usize = 16 * 1024 * 1024;
/// The most problems listed one by one; the rest are counted.
const MAX_PROBLEMS: usize = 100;

/// What decoding may still produce for one member.
struct Budget(Cell<usize>);

impl Budget {
    fn new(bytes: usize) -> Self {
        Self(Cell::new(bytes))
    }

    /// Take `bytes`, or nothing when fewer are left.
    fn take(&self, bytes: usize) -> bool {
        let left = self.0.get();
        if bytes > left {
            self.0.set(0);
            false
        } else {
            self.0.set(left - bytes);
            true
        }
    }
}

fn over_budget() -> String {
    format!(
        "its values take more than {} to show",
        super::free_space::size_label(MAX_DECODED_BYTES as u64)
    )
}

fn be16(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        data.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        data.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

/// Read `member`, the complete bytes of an AppleDouble file. `folder` says
/// whether the item it describes is a folder, whose Finder info has another
/// layout; `None` reads it as a file's.
pub fn inspect_apple_double(member: &[u8], folder: Option<bool>) -> AppleDoubleInspection {
    let mut inspection = AppleDoubleInspection {
        size: member.len() as u64,
        apple_double: format::has_header(member),
        records: Vec::new(),
        finder_info: None,
        attributes: Vec::new(),
        resource_fork: None,
        problems: Vec::new(),
        not_metadata: format::parse(member).err().map(str::to_owned),
        more_problems: 0,
    };
    if member.get(..4) != Some(&HEADER[..4]) {
        inspection.problem("It does not start with the AppleDouble header.");
        return inspection;
    }
    if member.get(4..8) != Some(&HEADER[4..]) {
        inspection.problem("It is not AppleDouble version 2, so its records are not read.");
        return inspection;
    }
    let Some(count) = be16(member, 24) else {
        inspection.problem("The record table is missing.");
        return inspection;
    };
    let count = usize::from(count);
    let readable = member.len().saturating_sub(TABLE_START) / RECORD_BYTES;
    if count > readable {
        inspection.problem(format!(
            "The record table names {count} records but the member has room for {readable}."
        ));
    }
    if count.min(readable) > MAX_TABLE {
        inspection.problem(format!(
            "Only the first {} of its {} records are shown.",
            super::source::group_digits(MAX_TABLE as u64),
            super::source::group_digits(count.min(readable) as u64)
        ));
    }
    for index in 0..count.min(readable).min(MAX_TABLE) {
        let at = TABLE_START + index * RECORD_BYTES;
        let (Some(id), Some(offset), Some(length)) =
            (be32(member, at), be32(member, at + 4), be32(member, at + 8))
        else {
            break;
        };
        let span = usize::try_from(offset)
            .ok()
            .zip(usize::try_from(length).ok())
            .and_then(|(start, length)| Some((start, start.checked_add(length)?)))
            .filter(|&(_, end)| end <= member.len())
            .map(|(start, end)| ByteSpan::new(start, end));
        if span.is_none() {
            inspection.problem(format!(
                "The {} record lies outside the member.",
                format::record_label(id)
            ));
        }
        inspection.records.push(RecordView {
            id,
            label: format::record_label(id),
            span,
        });
    }
    let records = inspection.records.clone();
    let budget = Budget::new(MAX_DECODED_BYTES);
    for record in &records {
        let Some(span) = record.span else { continue };
        match record.id {
            2 if span.length > 0 => inspection.resource_fork = Some(span),
            9 => read_finder_record(
                member,
                span,
                folder.unwrap_or(false),
                &budget,
                &mut inspection,
            ),
            _ => {}
        }
    }
    if inspection.more_problems > 0 {
        let more = inspection.more_problems;
        inspection
            .problems
            .push(format!("{more} more problems are not listed."));
    }
    inspection
}

/// Whether `start..end` overlaps a value in `taken`, whose values do not
/// overlap each other.
fn overlaps(taken: &BTreeMap<usize, usize>, start: usize, end: usize) -> bool {
    taken
        .range(..end)
        .next_back()
        .is_some_and(|(_, &taken_end)| taken_end > start)
}

/// The Finder info and the extended attributes copyfile stores after it.
fn read_finder_record(
    member: &[u8],
    span: ByteSpan,
    folder: bool,
    budget: &Budget,
    inspection: &mut AppleDoubleInspection,
) {
    let bytes = span.of(member);
    let start = span.offset as usize;
    if bytes.len() < 32 {
        inspection.problem("The Finder info is shorter than 32 bytes.");
        return;
    }
    let info = &bytes[..32];
    inspection.finder_info = Some(FinderInfoView {
        span: ByteSpan::new(start, start + 32),
        folder,
        empty: info.iter().all(|&byte| byte == 0),
        fields: finder_fields(info, folder),
    });
    let header = start + 32 + ATTR_PAD;
    let end = start + bytes.len();
    if member.get(header..header + 4) != Some(b"ATTR") {
        return;
    }
    if header + ATTR_HEADER_BYTES > end {
        inspection.problem("The extended attribute header is cut short.");
        return;
    }
    let count = be16(member, header + ATTR_HEADER_BYTES - 2).unwrap_or(0);
    let mut cursor = header + ATTR_HEADER_BYTES;
    // The values decoded so far, by start: bytes are decoded once.
    let mut taken = BTreeMap::new();
    for _ in 0..count {
        let Some(fixed) = member
            .get(cursor..cursor + ATTR_ENTRY_BYTES)
            .filter(|_| cursor + ATTR_ENTRY_BYTES <= end)
        else {
            inspection.problem("An extended attribute entry runs past its header.");
            return;
        };
        let offset = be32(fixed, 0).unwrap_or(u32::MAX) as usize;
        let length = be32(fixed, 4).unwrap_or(u32::MAX) as usize;
        let name_start = cursor + ATTR_ENTRY_BYTES;
        let name_end = name_start + usize::from(fixed[10]);
        let Some(raw_name) = member.get(name_start..name_end).filter(|_| name_end <= end) else {
            inspection.problem("An extended attribute name runs past its header.");
            return;
        };
        let name = match raw_name {
            [name @ .., 0] => name,
            name => name,
        };
        let name = match std::str::from_utf8(name) {
            Ok(name) if !name.is_empty() => name.to_owned(),
            _ => {
                inspection.problem(format!(
                    "An extended attribute name is not UTF-8 text: {}.",
                    hex(name)
                ));
                format!("(name {})", hex(name))
            }
        };
        match offset
            .checked_add(length)
            .filter(|&value_end| value_end <= member.len())
        {
            Some(value_end) => {
                let span = ByteSpan::new(offset, value_end);
                let (value, meaning) = if offset < value_end && overlaps(&taken, offset, value_end)
                {
                    (ValueView::Shared, None)
                } else {
                    if offset < value_end {
                        taken.insert(offset, value_end);
                    }
                    let value = decode_value(member, span, budget);
                    let meaning = meaning(&name, span.of(member), &value)
                        .filter(|meaning| budget.take(meaning.len()));
                    (value, meaning)
                };
                inspection.attributes.push(AttributeView {
                    meaning,
                    not_applied: format::not_applied_reason(&name),
                    value,
                    span,
                    name,
                });
            }
            None => inspection.problem(format!("The value of {name} lies outside the member.")),
        }
        cursor = (name_end + 3) & !3;
    }
}

fn code(bytes: &[u8]) -> String {
    if bytes.iter().all(|&byte| byte == 0) {
        return "None".into();
    }
    if bytes.iter().all(|byte| (0x20..=0x7e).contains(byte)) {
        format!("“{}”", String::from_utf8_lossy(bytes))
    } else {
        format!("0x{}", hex(bytes))
    }
}

/// The Finder's label colors, by the index in its flags or a tag.
pub fn label_color(index: u8) -> &'static str {
    match index & 7 {
        0 => "None",
        1 => "Gray",
        2 => "Green",
        3 => "Purple",
        4 => "Blue",
        5 => "Yellow",
        6 => "Red",
        _ => "Orange",
    }
}

const FINDER_FLAGS: [(u16, &str); 10] = [
    (0x0001, "on the desktop"),
    (0x0040, "shared"),
    (0x0080, "no INIT resources"),
    (0x0100, "inited"),
    (0x0400, "custom icon"),
    (0x0800, "stationery"),
    (0x1000, "name locked"),
    (0x2000, "has bundle"),
    (0x4000, "hidden"),
    (0x8000, "alias"),
];

const EXTENDED_FLAGS: [(u16, &str); 4] = [
    (0x8000, "extended flags not valid"),
    (0x0100, "custom badge"),
    (0x0080, "busy"),
    (0x0004, "routing info"),
];

fn flags_text(value: u16, known: &[(u16, &str)], ignored: u16) -> String {
    let mut names: Vec<String> = known
        .iter()
        .filter(|(bit, _)| value & bit != 0)
        .map(|(_, name)| (*name).to_owned())
        .collect();
    let unknown = value & !ignored & !known.iter().fold(0, |all, (bit, _)| all | bit);
    if unknown != 0 {
        names.push(format!("other bits 0x{unknown:04x}"));
    }
    if names.is_empty() {
        "None".into()
    } else {
        names.join(", ")
    }
}

fn finder_fields(info: &[u8], folder: bool) -> Vec<FinderField> {
    let field = |name, value: String, range: std::ops::Range<usize>| FinderField {
        name,
        value,
        raw: hex(&info[range]),
    };
    let i16_at = |at: usize| i16::from_be_bytes([info[at], info[at + 1]]);
    let flags = u16::from_be_bytes([info[8], info[9]]);
    let extended = u16::from_be_bytes([info[24], info[25]]);
    let mut fields = Vec::new();
    if folder {
        fields.push(field(
            "Window",
            format!(
                "top {}, left {}, bottom {}, right {}",
                i16_at(0),
                i16_at(2),
                i16_at(4),
                i16_at(6)
            ),
            0..8,
        ));
    } else {
        fields.push(field("Type", code(&info[0..4]), 0..4));
        fields.push(field("Creator", code(&info[4..8]), 4..8));
    }
    fields.push(field(
        "Label",
        label_color(((flags >> 1) & 7) as u8).into(),
        8..10,
    ));
    fields.push(field(
        "Flags",
        format!(
            "0x{flags:04x}: {}",
            flags_text(flags, &FINDER_FLAGS, 0x000e)
        ),
        8..10,
    ));
    fields.push(field(
        "Location",
        format!("v {}, h {}", i16_at(10), i16_at(12)),
        10..14,
    ));
    if folder {
        fields.push(field(
            "Scroll position",
            format!("v {}, h {}", i16_at(16), i16_at(18)),
            16..20,
        ));
    }
    fields.push(field(
        "Extended flags",
        format!(
            "0x{extended:04x}: {}",
            flags_text(extended, &EXTENDED_FLAGS, 0)
        ),
        24..26,
    ));
    let put_away = u32::from_be_bytes([info[28], info[29], info[30], info[31]]);
    fields.push(field(
        "Put-away folder",
        if put_away == 0 {
            "None".into()
        } else {
            put_away.to_string()
        },
        28..32,
    ));
    let reserved: Vec<std::ops::Range<usize>> = if folder {
        vec![14..16, 20..24, 26..28]
    } else {
        vec![14..16, 16..24, 26..28]
    };
    let set: Vec<String> = reserved
        .into_iter()
        .filter(|range| info[range.clone()].iter().any(|&byte| byte != 0))
        .map(|range| {
            format!(
                "bytes {}–{}: {}",
                range.start,
                range.end - 1,
                hex(&info[range.clone()])
            )
        })
        .collect();
    if !set.is_empty() {
        fields.push(FinderField {
            name: "Reserved",
            value: set.join("; "),
            raw: String::new(),
        });
    }
    fields
}

/// The value at `span` in `member`, decoded where its form is known.
fn decode_value(member: &[u8], span: ByteSpan, budget: &Budget) -> ValueView {
    let value = span.of(member);
    if value.is_empty() {
        return ValueView::Empty;
    }
    if value.starts_with(b"bplist00") {
        return match plist_at(value, span.offset as usize, budget) {
            Ok(root) => ValueView::Plist { root },
            Err(problem) => ValueView::Binary {
                problem: Some(format!(
                    "The binary property list could not be read: {problem}."
                )),
            },
        };
    }
    let (body, nul_terminated) = match value {
        [body @ .., 0] => (body, true),
        body => (body, false),
    };
    if let Ok(text) = std::str::from_utf8(body)
        && !text.is_empty()
        && text
            .chars()
            .all(|c| !c.is_control() || matches!(c, '\t' | '\n' | '\r'))
    {
        let text = ByteSpan {
            offset: span.offset,
            length: body.len() as u64,
        };
        let trimmed = std::str::from_utf8(body).unwrap_or_default().trim_start();
        if !nul_terminated && trimmed.starts_with("<?xml") && trimmed.contains("<plist") {
            return ValueView::XmlPlist { text };
        }
        return ValueView::Text {
            text,
            nul_terminated,
        };
    }
    ValueView::Binary { problem: None }
}

/// Seconds between 1970 and 2001, the epochs of Unix and Core Foundation.
const CF_EPOCH: i64 = 978_307_200;

/// A UTC date and time in ISO 8601 form, or `None` out of range.
pub fn utc_time(unix_seconds: i64) -> Option<String> {
    let days = unix_seconds.div_euclid(86_400);
    let seconds = unix_seconds.rem_euclid(86_400);
    if !(-719_468..=2_932_896).contains(&days) {
        return None;
    }
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    Some(format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    ))
}

/// A property list date as text.
pub fn plist_date(seconds: f64) -> String {
    if !seconds.is_finite() {
        return format!("{seconds} seconds after 2001");
    }
    utc_time(seconds.floor() as i64 + CF_EPOCH)
        .unwrap_or_else(|| format!("{seconds} seconds after 2001"))
}

fn string_items(root: &PlistValue) -> Option<Vec<&str>> {
    match root {
        PlistValue::Array(items) => items
            .iter()
            .map(|item| match item {
                PlistValue::String(text) => Some(text.as_str()),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

/// What the value of a well-known attribute means, when it reads as that
/// attribute's form: from the property list `decoded` already holds, or
/// from the bytes of a short text value.
fn meaning(name: &str, value: &[u8], decoded: &ValueView) -> Option<String> {
    /// Text values with a meaning are short; a longer one is shown as is.
    const MEANING_BYTES: usize = 4096;
    let plist = || match decoded {
        ValueView::Plist { root } => Some(root),
        _ => None,
    };
    if !matches!(decoded, ValueView::Plist { .. }) && value.len() > MEANING_BYTES {
        return None;
    }
    match name {
        "com.apple.metadata:_kMDItemUserTags" => {
            let root = plist()?;
            let tags: Vec<String> = string_items(root)?
                .into_iter()
                .map(|tag| match tag.rsplit_once('\n') {
                    Some((name, color)) => match color.parse::<u8>() {
                        Ok(0) | Err(_) => name.to_owned(),
                        Ok(index) => format!("{name} ({})", label_color(index)),
                    },
                    None => tag.to_owned(),
                })
                .collect();
            Some(if tags.is_empty() {
                "No tags".into()
            } else {
                format!("Tags: {}", tags.join(", "))
            })
        }
        "com.apple.metadata:kMDItemWhereFroms" => {
            let root = plist()?;
            let sources = string_items(root)?;
            Some(format!("Where from: {}", sources.join(", ")))
        }
        "com.apple.metadata:kMDItemDownloadedDate" => match plist()? {
            PlistValue::Array(items) => match items.as_slice() {
                [PlistValue::Date(seconds)] => Some(format!("Downloaded {}", plist_date(*seconds))),
                _ => None,
            },
            _ => None,
        },
        "com.apple.quarantine" => {
            let text = std::str::from_utf8(value).ok()?.trim_end_matches('\0');
            let mut parts = text.split(';');
            let flags = parts.next()?;
            let time = i64::from_str_radix(parts.next()?, 16).ok()?;
            let agent = parts.next().unwrap_or("");
            let mut meaning = format!(
                "Quarantine flags {flags}, set {}",
                utc_time(time).unwrap_or_else(|| time.to_string())
            );
            if !agent.is_empty() {
                meaning.push_str(&format!(" by {agent}"));
            }
            Some(meaning)
        }
        "com.apple.lastuseddate#PS" => {
            let seconds = i64::from_le_bytes(value.get(..8)?.try_into().ok()?);
            Some(format!("Last opened {}", utc_time(seconds)?))
        }
        "com.apple.TextEncoding" => {
            let text = std::str::from_utf8(value).ok()?;
            let (encoding, _) = text.split_once(';').unwrap_or((text, ""));
            Some(format!("Text encoding {encoding}"))
        }
        _ => None,
    }
}

/// Read a binary property list (`bplist00`), every offset and count
/// checked against its bytes, with the budget of one member.
pub fn read_plist(data: &[u8]) -> Result<PlistValue, String> {
    plist_at(data, 0, &Budget::new(MAX_DECODED_BYTES))
}

/// Read the property list `data`, which starts at `base` in the member,
/// so its data objects name their place there.
fn plist_at(data: &[u8], base: usize, budget: &Budget) -> Result<PlistValue, String> {
    if !data.starts_with(b"bplist00") || data.len() < 8 + 32 {
        return Err("it is too short".into());
    }
    let trailer = &data[data.len() - 32..];
    let offset_size = usize::from(trailer[6]);
    let ref_size = usize::from(trailer[7]);
    let objects = u64::from_be_bytes(trailer[8..16].try_into().expect("8 bytes"));
    let top = u64::from_be_bytes(trailer[16..24].try_into().expect("8 bytes"));
    let table = u64::from_be_bytes(trailer[24..32].try_into().expect("8 bytes"));
    if !(1..=8).contains(&offset_size) || !(1..=8).contains(&ref_size) {
        return Err("its trailer is damaged".into());
    }
    let body_end = data.len() - 32;
    let objects = usize::try_from(objects).map_err(|_| "its trailer is damaged")?;
    let table = usize::try_from(table).map_err(|_| "its trailer is damaged")?;
    if objects == 0
        || table < 8
        || objects
            .checked_mul(offset_size)
            .and_then(|size| table.checked_add(size))
            .is_none_or(|end| end > body_end)
    {
        return Err("its offset table lies outside it".into());
    }
    let reader = PlistReader {
        data: &data[..body_end],
        offsets: &data[table..table + objects * offset_size],
        offset_size,
        ref_size,
        objects,
        table,
        produced: Cell::new(0),
        base,
        budget,
    };
    let top = usize::try_from(top).map_err(|_| "its top object is missing")?;
    reader.object(top, 0)
}

struct PlistReader<'a> {
    data: &'a [u8],
    offsets: &'a [u8],
    offset_size: usize,
    ref_size: usize,
    objects: usize,
    table: usize,
    produced: Cell<usize>,
    /// Where `data` starts in the member.
    base: usize,
    budget: &'a Budget,
}

fn uint(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0, |value, &byte| (value << 8) | u64::from(byte))
}

impl PlistReader<'_> {
    fn offset(&self, index: usize) -> Result<usize, String> {
        if index >= self.objects {
            return Err("an object reference is out of range".into());
        }
        let at = index * self.offset_size;
        let offset = usize::try_from(uint(&self.offsets[at..at + self.offset_size]))
            .map_err(|_| "an object offset is out of range")?;
        if offset < 8 || offset >= self.table {
            return Err("an object offset is out of range".into());
        }
        Ok(offset)
    }

    fn bytes(&self, start: usize, length: usize) -> Result<&[u8], String> {
        start
            .checked_add(length)
            .and_then(|end| self.data.get(start..end))
            .ok_or_else(|| "an object runs past the end".into())
    }

    /// The length of a marker's object, and where its contents start.
    fn length(&self, marker: u8, at: usize) -> Result<(usize, usize), String> {
        let low = usize::from(marker & 0x0f);
        if low != 0x0f {
            return Ok((low, at + 1));
        }
        let size_marker = *self.data.get(at + 1).ok_or("an object runs past the end")?;
        if size_marker & 0xf0 != 0x10 {
            return Err("an object length is damaged".into());
        }
        let width = 1usize << (size_marker & 0x0f);
        if width > 8 {
            return Err("an object length is damaged".into());
        }
        let length = usize::try_from(uint(self.bytes(at + 2, width)?))
            .map_err(|_| "an object length is out of range")?;
        Ok((length, at + 2 + width))
    }

    fn reference(&self, at: usize, index: usize) -> Result<usize, String> {
        let start = at + index * self.ref_size;
        usize::try_from(uint(self.bytes(start, self.ref_size)?))
            .map_err(|_| "an object reference is out of range".into())
    }

    fn object(&self, index: usize, depth: usize) -> Result<PlistValue, String> {
        if depth > MAX_PLIST_DEPTH {
            return Err("it nests too deeply".into());
        }
        let produced = self.produced.get() + 1;
        if produced > MAX_PLIST_VALUES {
            return Err("it holds too many values to show".into());
        }
        self.produced.set(produced);
        if !self.budget.take(std::mem::size_of::<PlistValue>()) {
            return Err(over_budget());
        }
        let at = self.offset(index)?;
        let marker = self.data[at];
        Ok(match marker >> 4 {
            0x0 => match marker {
                0x00 => PlistValue::Null,
                0x08 => PlistValue::Bool(false),
                0x09 => PlistValue::Bool(true),
                _ => return Err(format!("it has an unknown object 0x{marker:02x}")),
            },
            0x1 => {
                let width = 1usize << (marker & 0x0f);
                let bytes = self.bytes(at + 1, width)?;
                match width {
                    1 | 2 | 4 => PlistValue::Integer(i128::from(uint(bytes))),
                    8 => PlistValue::Integer(i128::from(i64::from_be_bytes(
                        bytes.try_into().expect("8 bytes"),
                    ))),
                    16 => PlistValue::Integer(i128::from_be_bytes(
                        bytes.try_into().expect("16 bytes"),
                    )),
                    _ => return Err("an integer has an unknown width".into()),
                }
            }
            0x2 => match marker & 0x0f {
                2 => PlistValue::Real(f64::from(f32::from_be_bytes(
                    self.bytes(at + 1, 4)?.try_into().expect("4 bytes"),
                ))),
                3 => PlistValue::Real(f64::from_be_bytes(
                    self.bytes(at + 1, 8)?.try_into().expect("8 bytes"),
                )),
                _ => return Err("a real number has an unknown width".into()),
            },
            0x3 if marker == 0x33 => PlistValue::Date(f64::from_be_bytes(
                self.bytes(at + 1, 8)?.try_into().expect("8 bytes"),
            )),
            0x4 => {
                let (length, start) = self.length(marker, at)?;
                self.bytes(start, length)?;
                // Kept as a range, but Copy Value gives all of its bytes
                // each time it is shown.
                if !self.budget.take(length) {
                    return Err(over_budget());
                }
                PlistValue::Data(ByteSpan::new(self.base + start, self.base + start + length))
            }
            0x5 => {
                let (length, start) = self.length(marker, at)?;
                let bytes = self.bytes(start, length)?;
                if !bytes.is_ascii() {
                    return Err("an ASCII string holds other bytes".into());
                }
                if !self.budget.take(length) {
                    return Err(over_budget());
                }
                PlistValue::String(String::from_utf8_lossy(bytes).into_owned())
            }
            0x6 => {
                let (length, start) = self.length(marker, at)?;
                let bytes =
                    self.bytes(start, length.checked_mul(2).ok_or("a string is too long")?)?;
                // UTF-8 takes at most three bytes for each UTF-16 unit.
                if !self.budget.take(length.saturating_mul(3)) {
                    return Err(over_budget());
                }
                let units: Vec<u16> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_be_bytes(*pair))
                    .collect();
                PlistValue::String(
                    String::from_utf16(&units).map_err(|_| "a string is not valid UTF-16")?,
                )
            }
            0x8 => {
                let width = usize::from(marker & 0x0f) + 1;
                PlistValue::Uid(uint(self.bytes(at + 1, width)?))
            }
            0xa => {
                let (length, start) = self.length(marker, at)?;
                self.bytes(start, length.checked_mul(self.ref_size).ok_or("too long")?)?;
                let mut items = Vec::new();
                for item in 0..length {
                    items.push(self.object(self.reference(start, item)?, depth + 1)?);
                }
                PlistValue::Array(items)
            }
            0xd => {
                let (length, start) = self.length(marker, at)?;
                self.bytes(
                    start,
                    length.checked_mul(2 * self.ref_size).ok_or("too long")?,
                )?;
                let mut entries = Vec::new();
                for item in 0..length {
                    let key = match self.object(self.reference(start, item)?, depth + 1)? {
                        PlistValue::String(key) => key,
                        _ => return Err("a dictionary key is not a string".into()),
                    };
                    let value = self.object(self.reference(start, length + item)?, depth + 1)?;
                    entries.push((key, value));
                }
                PlistValue::Dictionary(entries)
            }
            _ => return Err(format!("it has an unknown object 0x{marker:02x}")),
        })
    }
}

/// Write `bytes`, a value read from an AppleDouble file, to `destination`,
/// which the user chose in a save panel that already asked before
/// replacing a file. The bytes go to a new file beside it first, with a
/// short name of its own so that any destination name fits, which replaces
/// the destination in one rename once it is complete, so a failed export
/// leaves no partial file and keeps a file it would have replaced. The
/// volume keeps its free space reserve. A file that `snapshot`, the archive
/// with the value, is read from is never replaced.
pub fn write_value(
    snapshot: &ArchiveSnapshot,
    destination: &Path,
    bytes: &[u8],
) -> Result<(), ArchiveError> {
    SourceFiles::of(snapshot).refuse_path(destination)?;
    place_value(destination, bytes)
}

fn place_value(destination: &Path, bytes: &[u8]) -> Result<(), ArchiveError> {
    let invalid = || ArchiveError::InvalidDestination("choose a file name for the value".into());
    destination.file_name().ok_or_else(invalid)?;
    let folder = destination
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .ok_or_else(invalid)?;
    let mut random = [0; 8];
    getrandom::fill(&mut random)
        .map_err(|error| ArchiveError::Io(format!("temporary export name: {error}")))?;
    let suffix: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let name = format!(".arcforge-export-{suffix}");
    let create = |path: &Path| {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
    };
    let mut staged = folder.join(&name);
    let elsewhere;
    let mut file = match create(&staged) {
        Err(error) if super::folder::not_granted(&error) => {
            let target = DestinationParent::open_file(destination, "choose a file name")?;
            elsewhere = ReplacementFolder::new(&target)?;
            staged = elsewhere.path().join(&name);
            create(&staged)?
        }
        created => created?,
    };
    let written =
        super::free_space::check_needed(super::free_space::volume_space(&file), bytes.len() as u64)
            .and_then(|()| {
                file.write_all(bytes)?;
                crate::durable::sync_all(&file)?;
                Ok(())
            });
    drop(file);
    let published = written.and_then(|()| fs::rename(&staged, destination).map_err(Into::into));
    if published.is_err() {
        let _ = fs::remove_file(&staged);
    }
    published
}

#[cfg(test)]
#[path = "apple_double_inspect_tests.rs"]
mod tests;
