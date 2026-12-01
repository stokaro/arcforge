//! ZIP name/comment serialization shared by rewrites and future payload edits.
//!
//! Payload replacement can retain `Preserve` for both fields. Serialization
//! never derives a raw name from display text unless an explicit edit requests it.

use std::collections::BTreeSet;

use super::super::zip_metadata::policy::{RewritableExtra, rewritable_extra};
use super::super::{ArchiveError, CommentChoice, Utf8EntryMetadata};
use super::headers::{u16_at, u32_at};

pub(super) const UTF8_FLAG: u16 = 1 << 11;

#[derive(Clone, Copy)]
pub(super) struct OriginalRepresentation<'a> {
    pub local_name: &'a [u8],
    pub central_name: &'a [u8],
    pub local_flags: u16,
    pub central_flags: u16,
    pub local_extra: &'a [u8],
    pub central_extra: &'a [u8],
    pub comment: &'a [u8],
}

#[derive(Clone, Copy)]
pub(super) enum NameWrite<'a> {
    Preserve,
    Utf8(&'a str),
}

#[derive(Clone, Copy)]
pub(super) enum CommentWrite<'a> {
    Preserve,
    Utf8(&'a str),
}

#[derive(Debug)]
pub(super) struct SerializedRepresentation {
    pub local_name: Vec<u8>,
    pub central_name: Vec<u8>,
    pub local_flags: u16,
    pub central_flags: u16,
    pub local_extra: Vec<u8>,
    pub central_extra: Vec<u8>,
    pub comment: Vec<u8>,
}

/// Check framing and the exact set whose semantics survive moving a ZIP record.
/// Undefined 0x0008 data is never interpreted as an encoding declaration.
fn check_extra_fields(original: OriginalRepresentation<'_>) -> Result<(), ArchiveError> {
    const DISPLAYED_FIELDS: usize = 8;
    let mut unverified = Vec::new();
    for (header, bytes) in [
        ("local header", original.local_extra),
        ("central header", original.central_extra),
    ] {
        let fields = extra_fields(bytes)?
            .into_iter()
            .map(|field| u16_at(field, 0))
            .filter(|&id| rewritable_extra(id).is_none())
            .collect::<BTreeSet<_>>();
        if fields.is_empty() {
            continue;
        }
        let mut detail = fields
            .iter()
            .take(DISPLAYED_FIELDS)
            .map(|id| format!("0x{id:04x}"))
            .collect::<Vec<_>>()
            .join(", ");
        if fields.len() > DISPLAYED_FIELDS {
            use std::fmt::Write as _;
            let _ = write!(detail, ", {} more", fields.len() - DISPLAYED_FIELDS);
        }
        unverified.push(format!("{header} ({detail})"));
    }
    if unverified.is_empty() {
        Ok(())
    } else {
        Err(ArchiveError::Unsupported(format!(
            "retained entry has unverified ZIP extra fields in the {}",
            unverified.join(" and the "),
        )))
    }
}

fn extra_fields(mut bytes: &[u8]) -> Result<Vec<&[u8]>, ArchiveError> {
    if bytes.len() > usize::from(u16::MAX) {
        return Err(ArchiveError::LimitExceeded("ZIP extra-field bytes".into()));
    }
    let mut fields = Vec::new();
    while !bytes.is_empty() {
        if bytes.len() < 4 {
            return Err(ArchiveError::InvalidArchive(
                "truncated ZIP extra-field header".into(),
            ));
        }
        let length = 4 + usize::from(u16_at(bytes, 2));
        if length > bytes.len() {
            return Err(ArchiveError::InvalidArchive(
                "truncated ZIP extra-field value".into(),
            ));
        }
        let (field, remaining) = bytes.split_at(length);
        fields.push(field);
        bytes = remaining;
    }
    Ok(fields)
}

/// Differences in optional metadata fields. ZIP64 addressing is regenerated
/// by the layout writer and reported by the general policy.
pub(super) fn removed_extra_fields(before: &[u8], after: &[u8]) -> Result<Vec<u16>, ArchiveError> {
    use std::collections::BTreeMap;

    let mut output_counts = BTreeMap::<&[u8], usize>::new();
    for field in extra_fields(after)? {
        *output_counts.entry(field).or_default() += 1;
    }
    let mut removed = Vec::new();
    for field in extra_fields(before)? {
        let id = u16_at(field, 0);
        if id != 0x0001 {
            match output_counts.get_mut(field) {
                Some(count) if *count != 0 => *count -= 1,
                _ => removed.push(id),
            }
        }
    }
    Ok(removed)
}

fn length(bytes: &[u8], field: &str) -> Result<(), ArchiveError> {
    if bytes.len() > usize::from(u16::MAX) {
        Err(ArchiveError::LimitExceeded(format!(
            "UTF-8 {field} exceeds the ZIP 65535-byte field"
        )))
    } else {
        Ok(())
    }
}

/// Retained fields are copied exactly. A changed field invalidates only its
/// corresponding Unicode extra; both UTF-8 fields must agree with EFS.
pub(super) fn serialize(
    original: OriginalRepresentation<'_>,
    name: NameWrite<'_>,
    comment: CommentWrite<'_>,
) -> Result<SerializedRepresentation, ArchiveError> {
    for (bytes, label) in [
        (original.local_name, "local name"),
        (original.central_name, "central name"),
        (original.comment, "entry comment"),
    ] {
        length(bytes, label)?;
    }
    check_extra_fields(original)?;
    let name_changed = matches!(name, NameWrite::Utf8(_));
    let comment_changed = matches!(comment, CommentWrite::Utf8(_));
    let (local_name, central_name, local_flags, central_flags) = match name {
        NameWrite::Preserve => (
            original.local_name.to_vec(),
            original.central_name.to_vec(),
            original.local_flags,
            original.central_flags,
        ),
        NameWrite::Utf8(value) => {
            if value.is_empty() || value.contains('\0') {
                return Err(ArchiveError::Unsupported(
                    "a ZIP filename must be nonempty and contain no NUL".into(),
                ));
            }
            length(value.as_bytes(), "filename")?;
            (
                value.as_bytes().to_vec(),
                value.as_bytes().to_vec(),
                original.local_flags | UTF8_FLAG,
                original.central_flags | UTF8_FLAG,
            )
        }
    };
    let comment = match comment {
        CommentWrite::Preserve => {
            if name_changed {
                // An EFS transition cannot silently reinterpret a legacy comment.
                let old_utf8 = original.central_flags & UTF8_FLAG != 0;
                let (resolved, _) = resolve_comment(original, CommentChoice::default())?;
                if (!old_utf8 && !original.comment.is_ascii())
                    || resolved.as_bytes() != original.comment
                {
                    return Err(ArchiveError::Unsupported(
                        "entry comment needs an explicit UTF-8 conversion before renaming".into(),
                    ));
                }
            }
            original.comment.to_vec()
        }
        CommentWrite::Utf8(value) => {
            length(value.as_bytes(), "entry comment")?;
            if !name_changed && (local_flags & UTF8_FLAG == 0 || central_flags & UTF8_FLAG == 0) {
                return Err(ArchiveError::Unsupported(
                    "a UTF-8 comment edit requires an explicit UTF-8 filename representation"
                        .into(),
                ));
            }
            value.as_bytes().to_vec()
        }
    };
    Ok(SerializedRepresentation {
        local_name,
        central_name,
        local_flags,
        central_flags,
        local_extra: filtered_extra(original.local_extra, name_changed, comment_changed)?,
        central_extra: filtered_extra(original.central_extra, name_changed, comment_changed)?,
        comment,
    })
}

fn filtered_extra(bytes: &[u8], name: bool, comment: bool) -> Result<Vec<u8>, ArchiveError> {
    let mut kept = Vec::with_capacity(bytes.len());
    for field in extra_fields(bytes)? {
        let id = u16_at(field, 0);
        if (id == 0x7075 && name) || (id == 0x6375 && comment) {
            continue;
        }
        kept.extend_from_slice(field);
    }
    Ok(kept)
}

/// Replace the structural ZIP64 field in place, preserving the order and
/// bytes of every other extra field.
pub(super) fn zip64_fields(bytes: &[u8], payload: &[u8]) -> Result<Vec<u8>, ArchiveError> {
    if bytes.is_empty() && payload.is_empty() {
        return Ok(Vec::new());
    }
    let mut fields = Vec::with_capacity(bytes.len());
    let mut written = false;
    let append = |fields: &mut Vec<u8>| {
        if !payload.is_empty() {
            fields.extend_from_slice(&1_u16.to_le_bytes());
            fields.extend_from_slice(&(payload.len() as u16).to_le_bytes());
            fields.extend_from_slice(payload);
        }
    };
    for field in extra_fields(bytes)? {
        if u16_at(field, 0) == 1 {
            append(&mut fields);
            written = true;
        } else {
            fields.extend_from_slice(field);
        }
    }
    if !written {
        append(&mut fields);
    }
    length(&fields, "extra fields")?;
    Ok(fields)
}

/// The extra fields a replaced entry keeps: the Unicode name and comment
/// fields, which still describe its name and comment. Times, ownership and
/// sizes described the old content.
pub(super) fn replaced_extra(bytes: &[u8]) -> Result<Vec<u8>, ArchiveError> {
    let mut kept = Vec::with_capacity(bytes.len());
    for field in extra_fields(bytes)? {
        if replacement_extra(u16_at(field, 0)) == ReplacementExtra::Keep {
            kept.extend_from_slice(field);
        }
    }
    Ok(kept)
}

#[derive(PartialEq)]
enum ReplacementExtra {
    Keep,
    Rebuild,
    Discard,
}

fn replacement_extra(id: u16) -> ReplacementExtra {
    match rewritable_extra(id) {
        Some(RewritableExtra::Unicode) => ReplacementExtra::Keep,
        Some(RewritableExtra::Structure) => ReplacementExtra::Rebuild,
        Some(RewritableExtra::TimeOrOwnership) | None => ReplacementExtra::Discard,
    }
}

/// Kinds of old metadata discarded by payload replacement. Structural sizes
/// are regenerated and Unicode fields still describe the selected name/comment.
pub(super) fn discarded_replacement_fields(bytes: &[u8]) -> Result<Vec<u16>, ArchiveError> {
    let mut discarded = extra_fields(bytes)?
        .into_iter()
        .map(|field| u16_at(field, 0))
        .filter(|&id| replacement_extra(id) == ReplacementExtra::Discard)
        .collect::<Vec<_>>();
    discarded.sort_unstable();
    discarded.dedup();
    Ok(discarded)
}

fn removed_unicode_fields(bytes: &[u8]) -> Result<Vec<u16>, ArchiveError> {
    Ok(extra_fields(bytes)?
        .into_iter()
        .map(|field| u16_at(field, 0))
        .filter(|&id| matches!(id, 0x7075 | 0x6375))
        .collect())
}

pub(super) fn prepare_utf8(
    original: OriginalRepresentation<'_>,
    name: &str,
    choice: CommentChoice,
) -> Result<Utf8EntryMetadata, ArchiveError> {
    let (comment, provenance) = resolve_comment(original, choice)?;
    let encoded = serialize(
        original,
        NameWrite::Utf8(name),
        CommentWrite::Utf8(&comment),
    )?;
    let changed = original.local_name != encoded.local_name
        || original.central_name != encoded.central_name
        || original.local_flags != encoded.local_flags
        || original.central_flags != encoded.central_flags
        || original.local_extra != encoded.local_extra
        || original.central_extra != encoded.central_extra
        || original.comment != encoded.comment;
    Ok(Utf8EntryMetadata {
        comment,
        comment_provenance: provenance,
        removed_local_unicode_fields: removed_unicode_fields(original.local_extra)?,
        removed_central_unicode_fields: removed_unicode_fields(original.central_extra)?,
        representation_changed: changed,
    })
}

/// Unicode Comment 0x6375 uses the CRC of the original central comment bytes,
/// independently from Unicode Path 0x7075 and from the EOCD archive comment.
fn resolve_comment(
    original: OriginalRepresentation<'_>,
    choice: CommentChoice,
) -> Result<(String, String), ArchiveError> {
    choice.validate()?;
    let decode = |encoding| {
        super::super::names::decode(original.comment, encoding).ok_or_else(|| {
            ArchiveError::Unsupported(
                "entry comment cannot be decoded strictly with the selected encoding".into(),
            )
        })
    };
    if choice.recovery {
        let encoding = choice.encoding.expect("recovery encoding validated");
        return Ok((
            decode(encoding)?,
            format!("explicit raw-comment recovery ({})", encoding.as_str()),
        ));
    }
    let mut declared: Option<String> = None;
    let mut provenance = String::new();
    let mut declare = |value: &str, source: &str| -> Result<(), ArchiveError> {
        if declared.as_ref().is_some_and(|previous| previous != value) {
            return Err(ArchiveError::Unsupported(
                "entry comment declarations conflict; select an explicit comment recovery encoding"
                    .into(),
            ));
        }
        if declared.is_none() {
            declared = Some(value.to_owned());
            provenance = source.to_owned();
        }
        Ok(())
    };
    if original.central_flags & UTF8_FLAG != 0 {
        let value = std::str::from_utf8(original.comment).map_err(|_| {
            ArchiveError::Unsupported(
                "EFS declares an invalid UTF-8 entry comment; select explicit comment recovery"
                    .into(),
            )
        })?;
        declare(value, "EFS UTF-8 comment")?;
    }
    let crc = crc32fast::hash(original.comment);
    for (extra, source) in [
        (original.local_extra, "local Unicode Comment 0x6375"),
        (original.central_extra, "central Unicode Comment 0x6375"),
    ] {
        for field in extra_fields(extra)? {
            if u16_at(field, 0) != 0x6375 {
                continue;
            }
            let payload = &field[4..];
            if payload.len() < 5 || payload[0] != 1 || u32_at(payload, 1) != crc {
                return Err(ArchiveError::Unsupported(
                    "invalid Unicode Comment 0x6375 version or source CRC; select explicit comment recovery".into(),
                ));
            }
            let value = std::str::from_utf8(&payload[5..]).map_err(|_| {
                ArchiveError::Unsupported(
                    "invalid Unicode Comment 0x6375 UTF-8; select explicit comment recovery".into(),
                )
            })?;
            declare(value, source)?;
        }
    }
    if let Some(value) = declared {
        return Ok((value, provenance));
    }
    if original.comment.is_ascii() {
        return Ok((
            String::from_utf8(original.comment.to_vec()).expect("ASCII is UTF-8"),
            "ASCII comment".into(),
        ));
    }
    if let Some(encoding) = choice.encoding {
        return Ok((
            decode(encoding)?,
            format!("explicit comment fallback ({})", encoding.as_str()),
        ));
    }
    Err(ArchiveError::Unsupported(
        "legacy entry comment needs an explicit comment encoding before UTF-8 conversion".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unicode_field(id: u16, raw: &[u8], value: &str) -> Vec<u8> {
        let mut bytes = id.to_le_bytes().to_vec();
        bytes.extend_from_slice(&u16::try_from(5 + value.len()).unwrap().to_le_bytes());
        bytes.push(1);
        bytes.extend_from_slice(&crc32fast::hash(raw).to_le_bytes());
        bytes.extend_from_slice(value.as_bytes());
        bytes
    }

    fn representation<'a>(
        name: &'a [u8],
        extra: &'a [u8],
        comment: &'a [u8],
    ) -> OriginalRepresentation<'a> {
        OriginalRepresentation {
            local_name: name,
            central_name: name,
            local_flags: 0,
            central_flags: 0,
            local_extra: extra,
            central_extra: extra,
            comment,
        }
    }

    #[test]
    fn payload_replacement_can_preserve_distinct_original_names_flags_and_stale_evidence() {
        // Payload CRC and sizes are owned by the replacement writer. These name
        // fields depend only on original name/comment bytes, not payload bytes.
        let mut central_extra = unicode_field(0x7075, b"central\x82", "centralé");
        let mut stale_comment = unicode_field(0x6375, b"other", "old comment");
        stale_comment[4] = 9;
        central_extra.extend(stale_comment);
        let local_extra = unicode_field(0x7075, b"local\x82", "localé");
        let original = OriginalRepresentation {
            local_name: b"local\x82",
            central_name: b"central\x82",
            local_flags: UTF8_FLAG | 8,
            central_flags: 8,
            local_extra: &local_extra,
            central_extra: &central_extra,
            comment: b"legacy\xff",
        };
        let saved = serialize(original, NameWrite::Preserve, CommentWrite::Preserve).unwrap();
        assert_eq!(saved.local_name, b"local\x82");
        assert_eq!(saved.central_name, b"central\x82");
        assert_eq!(saved.local_flags, UTF8_FLAG | 8);
        assert_eq!(saved.central_flags, 8);
        assert_eq!(saved.local_extra, local_extra);
        assert_eq!(saved.central_extra, central_extra);
        assert_eq!(saved.comment, b"legacy\xff");
    }

    #[test]
    fn renamed_or_moved_names_discard_only_name_extras_and_keep_compatible_comment_evidence() {
        let name = b"old/caf\x82";
        let comment = b"comment";
        let comment_extra = unicode_field(0x6375, comment, "comment");
        let mut extra = unicode_field(0x7075, name, "old/café");
        extra.extend_from_slice(&comment_extra);
        let timestamp = [0x55, 0x54, 1, 0, 0];
        extra.extend(timestamp);
        let original = representation(name, &extra, comment);
        for intended in ["old/renamed.txt", "new/folder/café"] {
            let saved =
                serialize(original, NameWrite::Utf8(intended), CommentWrite::Preserve).unwrap();
            assert_eq!(saved.local_name, intended.as_bytes());
            assert_eq!(saved.central_name, saved.local_name);
            assert_eq!(saved.local_flags, UTF8_FLAG);
            assert_eq!(saved.central_flags, UTF8_FLAG);
            let mut remaining = comment_extra.clone();
            remaining.extend(timestamp);
            assert_eq!(saved.local_extra, remaining);
            assert_eq!(saved.central_extra, remaining);
            assert_eq!(saved.comment, comment);
        }
    }

    #[test]
    fn legacy_comment_is_never_silently_declared_utf8_or_dropped_on_rename() {
        let original = representation(b"old", &[], b"legacy\x82");
        assert!(matches!(
            serialize(original, NameWrite::Utf8("new"), CommentWrite::Preserve),
            Err(ArchiveError::Unsupported(_))
        ));
        let saved = serialize(
            original,
            NameWrite::Utf8("new"),
            CommentWrite::Utf8("legacyé"),
        )
        .unwrap();
        assert_eq!(saved.comment, "legacyé".as_bytes());
        assert_eq!(saved.local_flags, UTF8_FLAG);
        assert_eq!(saved.central_flags, UTF8_FLAG);
        assert_eq!(original.comment, b"legacy\x82");
    }

    #[test]
    fn comment_only_edit_retains_name_bytes_efs_and_unicode_path_but_removes_unicode_comment() {
        let name = "café.txt".as_bytes();
        let path_extra = unicode_field(0x7075, name, "café.txt");
        let mut extra = path_extra.clone();
        extra.extend(unicode_field(0x6375, b"old", "old"));
        let mut original = representation(name, &extra, b"old");
        original.local_flags = UTF8_FLAG;
        original.central_flags = UTF8_FLAG;
        let saved = serialize(
            original,
            NameWrite::Preserve,
            CommentWrite::Utf8("новый комментарий"),
        )
        .unwrap();
        assert_eq!(saved.local_name, name);
        assert_eq!(saved.central_name, name);
        assert_eq!(saved.local_flags, UTF8_FLAG);
        assert_eq!(saved.central_flags, UTF8_FLAG);
        assert_eq!(saved.local_extra, path_extra);
        assert_eq!(saved.central_extra, path_extra);
        assert_eq!(saved.comment, "новый комментарий".as_bytes());
        original.central_flags = 0;
        assert!(matches!(
            serialize(original, NameWrite::Preserve, CommentWrite::Utf8("new")),
            Err(ArchiveError::Unsupported(_))
        ));
    }

    #[test]
    fn new_utf8_fields_use_checked_byte_lengths_and_reject_undefined_or_truncated_extras() {
        let empty = representation(b"", &[], b"");
        let created = serialize(
            empty,
            NameWrite::Utf8("folder/файл"),
            CommentWrite::Utf8("комментарий"),
        )
        .unwrap();
        assert_eq!(created.local_name, "folder/файл".as_bytes());
        assert_eq!(created.local_flags, UTF8_FLAG);
        assert_eq!(created.central_flags, UTF8_FLAG);
        let maximum = "x".repeat(usize::from(u16::MAX));
        assert!(
            serialize(
                empty,
                NameWrite::Utf8(&maximum),
                CommentWrite::Utf8(&maximum)
            )
            .is_ok()
        );
        let oversized = "é".repeat(32768);
        assert!(matches!(
            serialize(empty, NameWrite::Utf8(&oversized), CommentWrite::Utf8("")),
            Err(ArchiveError::LimitExceeded(_))
        ));
        assert!(matches!(
            serialize(
                empty,
                NameWrite::Utf8("name"),
                CommentWrite::Utf8(&oversized)
            ),
            Err(ArchiveError::LimitExceeded(_))
        ));
        assert!(
            matches!(serialize(representation(b"name", &[8, 0, 0, 0], b""), NameWrite::Preserve, CommentWrite::Preserve),
            Err(ArchiveError::Unsupported(reason)) if reason.contains("0x0008"))
        );
        assert!(matches!(
            serialize(
                representation(b"name", &[0x75, 0x70, 9, 0, 1], b""),
                NameWrite::Preserve,
                CommentWrite::Preserve
            ),
            Err(ArchiveError::InvalidArchive(_))
        ));
    }
}
