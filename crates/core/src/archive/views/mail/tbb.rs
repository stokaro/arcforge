//! A message base of The Bat! (`MESSAGES.TBB`): records one after another,
//! each with a header and a message as it was received. The layout is in
//! docs/research/mailboxes.md.

use super::super::index::{Index, Piece, Span, le32};
use super::mime::{Content, Entity, Parser};
use super::{Layout, message_name};
use crate::archive::tar::part;
use crate::archive::{ArchiveError, FormatDetail};

const SIGNATURE: [u8; 4] = 0x1979_0620_u32.to_le_bytes();
const RECORD: [u8; 4] = 0x1970_0921_u32.to_le_bytes();
/// The part of a record's header that has a meaning.
const HEADER: u64 = 48;
/// Longer headers than any that is known.
const MAX_HEADER: u64 = 64 * 1024;
/// The bytes read at a time to find a record.
const STEP: u64 = 64 * 1024;

const DELETED: u64 = 1;
const ATTACHMENT: u64 = 16;
const FLAGS: [(u64, &str); 6] = [
    (DELETED, "deleted"),
    (2, "read"),
    (4, "answered"),
    (128, "forwarded"),
    (8, "parked"),
    (64, "flagged"),
];

const ENCRYPTED: &str = "The Bat! message base: this file does not have the layout of a message base. The Bat! Professional can encrypt its bases, and no description of an encrypted one is public, so ArcForge cannot read it. Export the messages from The Bat! instead";

pub(super) fn is_base(prefix: &[u8]) -> bool {
    prefix.starts_with(&SIGNATURE)
}

/// The header of a message in the base.
#[derive(Clone, Copy)]
struct Record {
    header: u64,
    received: u64,
    number: u64,
    flags: u64,
    color: u64,
    priority: i32,
    size: u64,
}

impl Record {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let header = (bytes.len() as u64 >= HEADER && bytes.starts_with(&RECORD))
            .then(|| le32(bytes, 4))
            .filter(|header| (HEADER..=MAX_HEADER).contains(header))?;
        Some(Self {
            header,
            received: le32(bytes, 12),
            number: le32(bytes, 16),
            flags: le32(bytes, 20),
            color: le32(bytes, 28),
            priority: le32(bytes, 32) as u32 as i32,
            size: le32(bytes, 36),
        })
    }

    /// The record at `at`, if there is one.
    fn at(ix: &mut Index<'_>, at: u64, end: u64) -> Result<Option<Self>, ArchiveError> {
        if end - at < HEADER {
            return Ok(None);
        }
        let bytes = ix.read(Span { at, len: HEADER })?;
        Ok(Self::parse(&bytes).filter(|record| record.header <= end - at))
    }

    fn details(&self) -> Vec<FormatDetail> {
        let status: Vec<_> = FLAGS
            .iter()
            .filter(|(flag, _)| self.flags & flag != 0)
            .map(|(_, name)| *name)
            .collect();
        let status = if status.is_empty() {
            "unread".into()
        } else {
            status.join(", ")
        };
        let mut details = vec![
            FormatDetail::new("Number in the base", self.number.to_string()),
            FormatDetail::new("Status", status),
        ];
        let received = i64::try_from(self.received).ok().filter(|&time| time != 0);
        if let Some(received) = received.and_then(part::utc_text) {
            details.insert(1, FormatDetail::new("Received", format!("{received} UTC")));
        }
        if self.priority != 0 {
            let priority = match self.priority {
                5 => "high".into(),
                -5 => "low".into(),
                other => other.to_string(),
            };
            details.push(FormatDetail::new("Priority", priority));
        }
        if self.color != 0 {
            details.push(FormatDetail::new("Color group", self.color.to_string()));
        }
        details
    }
}

/// What the base has at one place.
enum Found {
    Message {
        record: Record,
        body: Span,
        entity: Option<Entity>,
    },
    /// Bytes that belong to no record.
    Lost(Span),
}

/// The place of the next record from `at` on that starts before `until`.
fn next_record(
    ix: &mut Index<'_>,
    mut at: u64,
    until: u64,
    end: u64,
) -> Result<Option<u64>, ArchiveError> {
    let until = until.min(end.saturating_sub(HEADER - 1));
    while at < until {
        // The word of the last record can end after `until`.
        let len = STEP.min(until - at + RECORD.len() as u64 - 1);
        let mut places = Vec::new();
        ix.visit_payload(Span { at, len }, |bytes| {
            let words = bytes.windows(RECORD.len()).enumerate();
            places = words
                .filter(|(_, word)| *word == RECORD)
                .map(|(found, _)| at + found as u64)
                .collect();
        })?;
        for place in places {
            if Record::at(ix, place, end)?.is_some() {
                return Ok(Some(place));
            }
        }
        at += len - (RECORD.len() as u64 - 1);
    }
    Ok(None)
}

fn find(ix: &mut Index<'_>, whole: Span) -> Result<Vec<Found>, ArchiveError> {
    let end = whole.end();
    let start = le32(&ix.read(whole.part(0, 8)?)?, 4);
    let mut found = Vec::new();
    // The size of the header is only there to skip it. When it is wrong, the
    // messages before the place that it names would not be missed.
    let sound = (8..=end).contains(&start);
    let mut at = match next_record(ix, 8, if sound { start } else { end }, end)? {
        Some(first) => {
            ix.warnings.push(format!(
                "The header of the base is damaged: it says that the messages start at byte {start}, and there is one at byte {first}. They are read from there."
            ));
            first
        }
        None if sound => start,
        None => 8,
    };
    while at < end {
        ix.check_count(found.len() as u64)?;
        let Some(record) = Record::at(ix, at, end)? else {
            let next = next_record(ix, at + 1, end, end)?.unwrap_or(end);
            found.push(Found::Lost(Span { at, len: next - at }));
            at = next;
            continue;
        };
        let body = at + record.header;
        let mut len = record.size;
        let mut lost = 0;
        let next = body + len;
        if next != end && (next > end || Record::at(ix, next, end)?.is_none()) {
            // Either the size is wrong, or what follows is damaged.
            let place = next_record(ix, body, end, end)?.unwrap_or(end);
            if place < next {
                len = place - body;
            } else {
                lost = place - next;
            }
        }
        let body = Span { at: body, len };
        let entity = if len == 0 {
            None
        } else {
            let mut parser = Parser::new(ix, body);
            Some(parser.entity(body.at, &mut Vec::new(), false, 0)?.0)
        };
        found.push(Found::Message {
            record,
            body,
            entity,
        });
        at = body.end();
        if lost > 0 {
            found.push(Found::Lost(Span { at, len: lost }));
            at += lost;
        }
    }
    Ok(found)
}

/// Whether a message has a part besides its text.
fn has_file(entity: &Entity) -> bool {
    match &entity.content {
        Content::Multipart { parts } => parts.len() > 1 || parts.iter().any(has_file),
        Content::Message { .. } => true,
        Content::Leaf { .. } => {
            let kind = super::media_type(&entity.headers, false);
            !matches!(kind.as_str(), "text/plain" | "text/html")
        }
    }
}

pub(super) fn read(layout: &mut Layout<'_, '_>, whole: Span) -> Result<(), ArchiveError> {
    layout.ix.read_in_order()?;
    let signature = layout.ix.read(whole.part(0, whole.len.min(4))?)?;
    if !is_base(&signature) {
        return Err(ArchiveError::Unsupported(ENCRYPTED.into()));
    }
    let found = find(layout.ix, whole)?;
    let messages = found
        .iter()
        .filter(|found| matches!(found, Found::Message { .. }));
    let count = messages.clone().count();
    let deleted = messages
        .filter(
            |found| matches!(found, Found::Message { record, .. } if record.flags & DELETED != 0),
        )
        .count();
    if count == 0 && !found.is_empty() {
        return Err(ArchiveError::Unsupported(ENCRYPTED.into()));
    }
    layout.ix.fact("Messages", count.to_string());
    if deleted > 0 {
        layout.ix.fact(
            "Deleted messages",
            format!("{deleted}. They stay in the base until The Bat! compresses the folder."),
        );
    }
    let width = count.to_string().len().max(4);
    let mut number = 0;
    let mut damage = Vec::new();
    for found in found {
        layout.ix.check()?;
        let (record, body, entity) = match found {
            Found::Message {
                record,
                body,
                entity,
            } => (record, body, entity),
            Found::Lost(span) => {
                damage.push(span.at);
                lost(
                    layout,
                    &format!("Unreadable data at {}", span.at),
                    span.at,
                    span.len,
                    format!(
                        "The base is damaged: {} bytes at {} belong to no message.",
                        span.len, span.at
                    ),
                )?;
                continue;
            }
        };
        number += 1;
        let subject = entity
            .as_ref()
            .and_then(|entity| entity.headers.text("subject"))
            .unwrap_or_default();
        let stem = message_name(number, width, &subject);
        let mut details = vec![FormatDetail::new("Message", number.to_string())];
        details.extend(record.details());
        details.push(FormatDetail::new("Message at", body.at.to_string()));
        let mut problems = Vec::new();
        if record.flags & ATTACHMENT != 0 && !entity.as_ref().is_some_and(has_file) {
            problems.push(
                "The base says that this message has an attachment, and there is none in it. The Bat! can keep attachments as files in another folder."
                    .into(),
            );
        }
        let received = i64::try_from(record.received)
            .ok()
            .filter(|&time| time != 0);
        let folder = layout.listed(&stem, body, entity.as_ref(), details, &problems, received)?;
        if body.len != record.size {
            damage.push(body.at);
            lost(
                layout,
                &format!("{folder} (missing end)"),
                body.end(),
                record.size - body.len,
                format!(
                    "The base is damaged: it says that this message has {} bytes, and only {} are there.",
                    record.size, body.len
                ),
            )?;
        }
    }
    if let Some(first) = damage.first() {
        layout.ix.warnings.push(format!(
            "The base is damaged in {} place{}, first at byte {first}. The other messages can be read.",
            damage.len(),
            if damage.len() == 1 { "" } else { "s" }
        ));
    }
    Ok(())
}

/// An entry for bytes that cannot be read.
fn lost(
    layout: &mut Layout<'_, '_>,
    name: &str,
    at: u64,
    size: u64,
    reason: String,
) -> Result<(), ArchiveError> {
    let path = layout.unique("", name);
    let raw = path.clone();
    let piece = Piece::NotRead {
        reason,
        size: Some(size),
        damaged: true,
    };
    layout
        .ix
        .add(path, raw.as_bytes(), at, vec![piece], Vec::new())?;
    Ok(())
}
