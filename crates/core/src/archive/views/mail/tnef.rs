//! Transport Neutral Encapsulation Format (MS-OXTNEF), the `winmail.dat`
//! that Outlook and Exchange attach to a message. The attachments, their
//! names and plain text and RTF bodies come from the attributes. The bytes
//! stay in the source. Every attribute's checksum is checked on open.

use super::super::index::{Index, Piece, Span, bad, le16, le32};
use super::header::lossy;
use super::{Layout, unique_details};
use crate::archive::{ArchiveError, FormatDetail};

pub(super) const SIGNATURE: [u8; 4] = [0x78, 0x9f, 0x3e, 0x22];

/// The attribute IDs, without the type in their high 16 bits.
const ATT_FROM: u64 = 0x8000;
const ATT_SUBJECT: u64 = 0x8004;
const ATT_MESSAGE_ID: u64 = 0x8009;
const ATT_BODY: u64 = 0x800c;
const ATT_ATTACH_DATA: u64 = 0x800f;
const ATT_ATTACH_TITLE: u64 = 0x8010;
const ATT_ATTACH_MODIFY_DATE: u64 = 0x8013;
const ATT_MESSAGE_CLASS: u64 = 0x8008;
const ATT_ATTACH_REND_DATA: u64 = 0x9002;
const ATT_MSG_PROPS: u64 = 0x9003;
const ATT_ATTACHMENT: u64 = 0x9005;
const ATT_TNEF_VERSION: u64 = 0x9006;
const ATT_OEM_CODEPAGE: u64 = 0x9007;

/// MAPI properties read from a message or an attachment.
const PR_RTF_COMPRESSED: u64 = 0x1009;
const PR_DISPLAY_NAME: u64 = 0x3001;
const PR_ATTACH_DATA: u64 = 0x3701;
const PR_ATTACH_FILENAME: u64 = 0x3704;
const PR_ATTACH_METHOD: u64 = 0x3705;
const PR_ATTACH_LONG_FILENAME: u64 = 0x3707;
const PR_ATTACH_MIME_TAG: u64 = 0x370e;
const PR_ATTACH_CONTENT_ID: u64 = 0x3712;
const PR_ATTACH_CONTENT_LOCATION: u64 = 0x3713;

/// The longest string property read. Longer values are skipped.
const MAX_TEXT: u64 = 64 * 1024;
const CHUNK: u64 = 64 * 1024;

#[derive(Default)]
struct Attachment {
    title: Option<String>,
    long_name: Option<String>,
    short_name: Option<String>,
    display_name: Option<String>,
    mime: Option<String>,
    content_id: Option<String>,
    location: Option<String>,
    method: Option<u64>,
    modified: Option<(i64, String)>,
    data: Option<Span>,
    object: Option<Span>,
    at: u64,
    problems: Vec<String>,
}

struct Stream {
    codepage: Option<u32>,
}

impl Stream {
    fn text(&self, bytes: &[u8]) -> String {
        let bytes = bytes.split(|&b| b == 0).next().unwrap_or_default();
        let encoding = self.codepage.and_then(|cp| {
            let label = match cp {
                65001 => "utf-8".to_owned(),
                932 => "shift_jis".into(),
                936 => "gbk".into(),
                949 => "euc-kr".into(),
                950 => "big5".into(),
                866 => "ibm866".into(),
                20866 => "koi8-r".into(),
                21866 => "koi8-u".into(),
                10000 => "macintosh".into(),
                28591..=28606 => format!("iso-8859-{}", cp - 28590),
                cp => format!("windows-{cp}"),
            };
            encoding_rs::Encoding::for_label(label.as_bytes())
        });
        match encoding {
            Some(encoding) => encoding.decode(bytes).0.into_owned(),
            None => lossy(bytes),
        }
    }
}

/// The sum of a span's bytes modulo 65536, the attribute checksum.
fn checksum(ix: &mut Index<'_>, span: Span) -> Result<u16, ArchiveError> {
    let mut sum = 0_u16;
    let mut at = span.at;
    while at < span.end() {
        let len = (span.end() - at).min(CHUNK);
        ix.visit_payload(Span { at, len }, |bytes| {
            for &byte in bytes.iter() {
                sum = sum.wrapping_add(u16::from(byte));
            }
        })?;
        at += len;
    }
    Ok(sum)
}

/// Read a whole TNEF stream into `layout` under `folder`.
pub(super) fn read(
    layout: &mut Layout<'_, '_>,
    whole: Span,
    folder: &str,
) -> Result<(), ArchiveError> {
    let head = layout.ix.read(whole.part(0, whole.len.min(6))?)?;
    if head.len() < 6 || head[..4] != SIGNATURE {
        return Err(bad("not a TNEF stream"));
    }
    layout
        .ix
        .fact("Legacy key", format!("{:#06x}", le16(&head, 4)));
    let mut stream = Stream { codepage: None };
    let mut attachments: Vec<Attachment> = Vec::new();
    let mut body: Option<(Span, u64)> = None;
    let mut rtf = None;
    let mut at = 6_u64;
    let mut count = 0_u64;
    let mut truncated = None;
    while at < whole.len {
        layout.ix.check()?;
        count += 1;
        if whole.len - at < 9 {
            truncated = Some(format!(
                "The stream ends inside the header of attribute {count}, at byte {at}."
            ));
            break;
        }
        let header = layout.ix.read(whole.part(at, 9)?)?;
        let level = header[0];
        let id = le32(&header, 1);
        let length = le32(&header, 5);
        let data_at = at + 9;
        if whole.len - data_at < length.saturating_add(2) {
            truncated = Some(format!(
                "The stream ends inside attribute {count} ({:#010x}), at byte {at}.",
                id
            ));
            break;
        }
        let data = whole.part(data_at, length)?;
        let stored = le16(&layout.ix.read(whole.part(data.end(), 2)?)?, 0) as u16;
        let sum = checksum(layout.ix, data)?;
        let problem = (sum != stored).then(|| {
            format!(
                "The checksum of attribute {count} ({id:#010x}) at byte {at} is {stored:#06x}; its data sums to {sum:#06x}."
            )
        });
        let attribute = id & 0xffff;
        match (level, attribute) {
            (2, ATT_ATTACH_REND_DATA) => attachments.push(Attachment {
                at,
                ..Attachment::default()
            }),
            (2, _) if attachments.is_empty() => {
                // An attachment attribute before any rendering data still
                // starts an attachment.
                attachments.push(Attachment {
                    at,
                    ..Attachment::default()
                });
            }
            _ => {}
        }
        if let Some(problem) = &problem {
            match (level, attachments.last_mut()) {
                (2, Some(attachment)) => attachment.problems.push(problem.clone()),
                _ => layout.ix.warnings.push(problem.clone()),
            }
        }
        match (level, attribute) {
            (1, ATT_OEM_CODEPAGE) if length >= 4 => {
                let bytes = layout.ix.read(data.part(0, 4)?)?;
                let codepage = le32(&bytes, 0) as u32;
                stream.codepage = Some(codepage);
                layout.ix.fact("OEM code page", codepage.to_string());
            }
            (1, ATT_TNEF_VERSION) if length >= 4 => {
                let bytes = layout.ix.read(data.part(0, 4)?)?;
                layout
                    .ix
                    .fact("TNEF version", format!("{:#010x}", le32(&bytes, 0)));
            }
            (1, ATT_SUBJECT | ATT_MESSAGE_CLASS | ATT_MESSAGE_ID) if length <= MAX_TEXT => {
                let text = stream.text(&layout.ix.read(data)?);
                let name = match attribute {
                    ATT_SUBJECT => "Subject",
                    ATT_MESSAGE_CLASS => "Message class",
                    _ => "Message ID",
                };
                if !text.is_empty() {
                    layout.ix.fact(name, text);
                }
            }
            (1, ATT_FROM) => {}
            (1, ATT_BODY) => body = Some((data, at)),
            (1, ATT_MSG_PROPS) => {
                let mut properties = Properties::default();
                match properties.read(layout.ix, &stream, data, Scope::Message) {
                    Ok(()) => {
                        if let Some(span) = properties.rtf {
                            if rtf.is_some() {
                                layout
                                    .ix
                                    .warnings
                                    .push("Duplicate RTF message property.".into());
                            } else {
                                rtf = Some((span, at));
                            }
                        }
                    }
                    Err(ArchiveError::InvalidArchive(reason)) => layout.ix.warnings.push(format!(
                        "The message properties at byte {at} are damaged: {reason}"
                    )),
                    Err(error) => return Err(error),
                }
            }
            (2, ATT_ATTACH_TITLE) if length <= MAX_TEXT => {
                let text = stream.text(&layout.ix.read(data)?);
                if let Some(attachment) = attachments.last_mut() {
                    attachment.title = Some(text).filter(|t| !t.is_empty());
                }
            }
            (2, ATT_ATTACH_DATA) => {
                if let Some(attachment) = attachments.last_mut() {
                    attachment.data = Some(data);
                }
            }
            (2, ATT_ATTACH_MODIFY_DATE) if length >= 12 => {
                let b = layout.ix.read(data.part(0, 12)?)?;
                let field = |i: usize| le16(&b, i * 2);
                let (year, month, day) = (field(0), field(1), field(2));
                let (hour, minute, second) = (field(3), field(4), field(5));
                if let (Some(attachment), Some(seconds)) = (
                    attachments.last_mut(),
                    crate::archive::provider::civil_seconds(
                        year as u16,
                        month as u8,
                        day as u8,
                        hour as u8,
                        minute as u8,
                        second as u8,
                    ),
                ) {
                    attachment.modified = Some((
                        seconds,
                        format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"),
                    ));
                }
            }
            (2, ATT_ATTACHMENT) => {
                let mut properties = Properties::default();
                match properties.read(layout.ix, &stream, data, Scope::Attachment) {
                    Ok(()) => {}
                    Err(ArchiveError::InvalidArchive(reason)) => {
                        if let Some(attachment) = attachments.last_mut() {
                            attachment
                                .problems
                                .push(format!("Its MAPI properties are damaged: {reason}"));
                        }
                    }
                    Err(error) => return Err(error),
                }
                if let Some(attachment) = attachments.last_mut() {
                    properties.apply(attachment);
                }
            }
            _ => {}
        }
        at = data.end() + 2;
    }
    layout.ix.fact(
        "Attributes",
        (count - u64::from(truncated.is_some())).to_string(),
    );
    if let Some(reason) = truncated {
        if count <= 1 {
            return Err(bad(&reason));
        }
        layout.ix.warnings.push(reason);
    }
    if let Some((span, at)) = body {
        let path = layout.unique(folder, "Message.txt");
        let details = vec![
            FormatDetail::new("TNEF attribute", "attBody".into()),
            FormatDetail::new("Attribute at", at.to_string()),
        ];
        layout.ix.add(
            path,
            b"Message.txt",
            span.at,
            vec![Piece::Source(span)],
            details,
        )?;
    }
    if let Some((span, at)) = rtf {
        match super::rtf::inspect(layout.ix, span) {
            Ok(piece) => {
                let path = layout.unique(folder, "Message.rtf");
                layout.ix.add(
                    path,
                    b"Message.rtf",
                    span.at,
                    vec![piece],
                    vec![
                        FormatDetail::new("MAPI property", "PR_RTF_COMPRESSED".into()),
                        FormatDetail::new("Content type", "application/rtf".into()),
                        FormatDetail::new("Attribute at", at.to_string()),
                    ],
                )?;
            }
            Err(ArchiveError::InvalidArchive(reason)) => layout.ix.warnings.push(format!(
                "The RTF message at byte {at} could not be decoded: {reason}"
            )),
            Err(error) => return Err(error),
        }
    }
    for (number, attachment) in attachments.into_iter().enumerate() {
        attachment_entry(layout, folder, number + 1, attachment)?;
    }
    Ok(())
}

fn attachment_entry(
    layout: &mut Layout<'_, '_>,
    folder: &str,
    number: usize,
    attachment: Attachment,
) -> Result<(), ArchiveError> {
    let stored = attachment
        .long_name
        .clone()
        .or_else(|| attachment.title.clone())
        .or_else(|| attachment.short_name.clone())
        .or_else(|| attachment.display_name.clone());
    let (span, embedded) = match (attachment.data, attachment.object) {
        (Some(data), _) => (data, false),
        (None, Some(object)) => (object, true),
        (None, None) => {
            layout.ix.warnings.push(format!(
                "Attachment {number} at byte {} has no data.",
                attachment.at
            ));
            return Ok(());
        }
    };
    let fallback = if embedded {
        format!("Attachment {number}.tnef")
    } else {
        format!("Attachment {number}.bin")
    };
    let mut name = stored
        .as_deref()
        .and_then(super::file_name)
        .unwrap_or(fallback);
    if embedded && !name.to_ascii_lowercase().ends_with(".tnef") {
        name.push_str(".tnef");
    }
    let path = layout.unique(folder, &name);
    let mut details = vec![
        FormatDetail::new("TNEF attachment", number.to_string()),
        FormatDetail::new("Attribute at", attachment.at.to_string()),
    ];
    let optional = [
        ("Stored name", stored.clone()),
        ("Short name", attachment.short_name.clone()),
        ("Content type", attachment.mime.clone()),
        ("Content-ID", attachment.content_id.clone()),
        ("Content-Location", attachment.location.clone()),
        ("Attach method", attachment.method.map(|m| m.to_string())),
    ];
    unique_details(&mut details, optional);
    if embedded {
        details.push(FormatDetail::new(
            "Contents",
            "An attached Outlook message, as the TNEF stream of PR_ATTACH_DATA_OBJ".into(),
        ));
    }
    let raw = stored.unwrap_or_else(|| name.clone());
    let id = layout.ix.add(
        path,
        raw.as_bytes(),
        span.at,
        vec![Piece::Source(span)],
        details,
    )?;
    let row = layout.ix.row_mut(id);
    if let Some((seconds, text)) = attachment.modified {
        row.modified_time.dos_seconds = Some(seconds);
        row.modified = Some(text);
    }
    row.warnings.extend(attachment.problems);
    Ok(())
}

enum Scope {
    Message,
    Attachment,
}

/// The MAPI properties of a message or attachment, read a field
/// at a time; only strings up to [`MAX_TEXT`] are kept.
#[derive(Default)]
struct Properties {
    long_name: Option<String>,
    short_name: Option<String>,
    display_name: Option<String>,
    mime: Option<String>,
    content_id: Option<String>,
    location: Option<String>,
    method: Option<u64>,
    object: Option<Span>,
    binary: Option<Span>,
    rtf: Option<Span>,
}

impl Properties {
    fn apply(self, attachment: &mut Attachment) {
        attachment.long_name = self.long_name.or(attachment.long_name.take());
        attachment.short_name = self.short_name.or(attachment.short_name.take());
        attachment.display_name = self.display_name.or(attachment.display_name.take());
        attachment.mime = self.mime.or(attachment.mime.take());
        attachment.content_id = self.content_id.or(attachment.content_id.take());
        attachment.location = self.location.or(attachment.location.take());
        attachment.method = self.method.or(attachment.method);
        attachment.object = self.object.or(attachment.object);
        // The data as a property, when there is no attAttachData.
        attachment.data = attachment.data.or(self.binary);
    }

    fn read(
        &mut self,
        ix: &mut Index<'_>,
        stream: &Stream,
        data: Span,
        scope: Scope,
    ) -> Result<(), ArchiveError> {
        let mut cursor = Cursor {
            at: data.at,
            end: data.end(),
        };
        let count = cursor.u32(ix)?;
        for _ in 0..count {
            ix.check()?;
            let head = cursor.take(ix, 4)?;
            let kind = le16(&head, 0);
            let id = le16(&head, 2);
            if id >= 0x8000 {
                // A named property: its GUID, then a number or a name.
                cursor.skip(16)?;
                match cursor.u32(ix)? {
                    0 => cursor.skip(4)?,
                    1 => {
                        let length = cursor.u32(ix)?;
                        cursor.skip(padded(length))?;
                    }
                    _ => return Err(bad("named property kind")),
                }
            }
            let rtf = matches!(scope, Scope::Message) && id == PR_RTF_COMPRESSED;
            if rtf && kind != 0x0102 {
                return Err(bad("invalid RTF property type"));
            }
            let multiple = kind & 0x1000 != 0;
            let base = kind & 0x0fff;
            let fixed = match base {
                0x0001 => Some(0),
                0x0002 | 0x0003 | 0x0004 | 0x000a | 0x000b => Some(4),
                0x0005..=0x0007 | 0x0014 | 0x0040 => Some(8),
                0x0048 => Some(16),
                0x000d | 0x001e | 0x001f | 0x0102 | 0x00fb => None,
                _ => return Err(bad("unknown MAPI property type")),
            };
            match fixed {
                Some(width) => {
                    let values = if multiple { cursor.u32(ix)? } else { 1 };
                    if !multiple && width == 4 && id == PR_ATTACH_METHOD {
                        let bytes = cursor.take(ix, 4)?;
                        self.method = Some(le32(&bytes, 0));
                    } else {
                        cursor.skip(
                            values
                                .checked_mul(width)
                                .ok_or_else(|| bad("property length overflow"))?,
                        )?;
                    }
                }
                None => {
                    let values = cursor.u32(ix)?;
                    if rtf && (values != 1 || self.rtf.is_some()) {
                        return Err(bad("expected one RTF property value"));
                    }
                    for value in 0..values {
                        let length = cursor.u32(ix)?;
                        let span = Span {
                            at: cursor.at,
                            len: length,
                        };
                        let text = matches!(scope, Scope::Attachment)
                            && matches!(base, 0x001e | 0x001f)
                            && value == 0
                            && length <= MAX_TEXT
                            && matches!(
                                id,
                                PR_DISPLAY_NAME
                                    | PR_ATTACH_FILENAME
                                    | PR_ATTACH_LONG_FILENAME
                                    | PR_ATTACH_MIME_TAG
                                    | PR_ATTACH_CONTENT_ID
                                    | PR_ATTACH_CONTENT_LOCATION
                            );
                        if text {
                            let bytes = cursor.take(ix, length)?;
                            let decoded = if base == 0x001f {
                                let units: Vec<u16> = bytes
                                    .as_chunks::<2>()
                                    .0
                                    .iter()
                                    .map(|pair| u16::from_le_bytes(*pair))
                                    .take_while(|&unit| unit != 0)
                                    .collect();
                                String::from_utf16_lossy(&units)
                            } else {
                                stream.text(&bytes)
                            };
                            let decoded = Some(decoded).filter(|t| !t.is_empty());
                            match id {
                                PR_DISPLAY_NAME => self.display_name = decoded,
                                PR_ATTACH_FILENAME => self.short_name = decoded,
                                PR_ATTACH_LONG_FILENAME => self.long_name = decoded,
                                PR_ATTACH_MIME_TAG => self.mime = decoded,
                                PR_ATTACH_CONTENT_ID => self.content_id = decoded,
                                _ => self.location = decoded,
                            }
                            cursor.skip(padded(length) - length)?;
                        } else {
                            if rtf {
                                self.rtf = Some(span);
                            }
                            if base == 0x0102 && id == PR_ATTACH_DATA && value == 0 {
                                self.binary = Some(span);
                            }
                            if base == 0x000d && id == PR_ATTACH_DATA && value == 0 && length >= 16
                            {
                                // An object starts with the interface ID.
                                self.object = Some(Span {
                                    at: span.at + 16,
                                    len: length - 16,
                                });
                            }
                            cursor.skip(padded(length))?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// A value's length rounded up to a multiple of four.
fn padded(length: u64) -> u64 {
    length.div_ceil(4) * 4
}

struct Cursor {
    at: u64,
    end: u64,
}

impl Cursor {
    fn take(&mut self, ix: &mut Index<'_>, len: u64) -> Result<Vec<u8>, ArchiveError> {
        if self.end - self.at < len {
            return Err(bad("property past the end of its attribute"));
        }
        let bytes = ix.read(Span { at: self.at, len })?;
        self.at += len;
        Ok(bytes)
    }

    fn u32(&mut self, ix: &mut Index<'_>) -> Result<u64, ArchiveError> {
        Ok(le32(&self.take(ix, 4)?, 0))
    }

    fn skip(&mut self, len: u64) -> Result<(), ArchiveError> {
        if self.end - self.at < len {
            return Err(bad("property past the end of its attribute"));
        }
        self.at += len;
        Ok(())
    }
}
