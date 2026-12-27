//! Saved mail: a message (EML), a web page saved as MHTML, a mailbox
//! (MBox), a message base of The Bat! and Outlook's TNEF `winmail.dat`.
//! Each part of a message is an
//! entry that reads its bytes from the source and decodes base64 or
//! quoted-printable as it is read. An attached message is listed as its
//! raw `.eml` beside a folder with its parts; a mailbox lists every message
//! that way. Nothing is fetched, rendered or run.

mod header;
mod mime;
mod rtf;
mod tbb;
mod tnef;
mod transfer;

pub(in crate::archive::views) use rtf::RichText;
pub(in crate::archive::views) use transfer::Transfer;

use super::index::{Index, Piece, Span, bad};
use crate::archive::registry::{ArchiveProvider, OpenedArchive, ProviderSource};
use crate::archive::source::{HostFile, ReadSource};
use crate::archive::zip_metadata::policy::{EXTRACT_DEFAULT, RESTORE_TIMES};
use crate::archive::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken,
    FilenamePolicy, FormatCapabilities, FormatDetail, MetadataOperation, MetadataPolicy,
    OpenProgressSink, ProviderDescriptor,
};
use header::{Headers, parameters};
use mime::{Content, End, Entity, Parser, Stop, media_type, transfer_name};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(in crate::archive) const PROVIDER: &str = "mail-rs";
pub(in crate::archive) const EML: &str = "eml";
pub(in crate::archive) const MHT: &str = "mht";
pub(in crate::archive) const MBOX: &str = "mbox";
pub(in crate::archive) const TNEF: &str = "tnef";
pub(in crate::archive) const TBB: &str = "tbb";

const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Export parts and attachments with filesystem defaults. The date of a message is restored only when selected. No permission is copied.",
    &[EXTRACT_DEFAULT],
);

/// The longest name kept for an entry, in bytes, before it is shortened.
const MAX_NAME: usize = 200;

pub(in crate::archive) struct MailProvider;

impl MailProvider {
    pub(in crate::archive) fn describe() -> ProviderDescriptor {
        let variant = |id: &str, label: &str, codecs: &[&str]| FormatCapabilities {
            id: id.into(),
            label: label.into(),
            extension: String::new(),
            operations: vec![
                ArchiveCapability::List,
                ArchiveCapability::Info,
                ArchiveCapability::Preview,
                ArchiveCapability::Extract,
                ArchiveCapability::Test,
                ArchiveCapability::Hash,
            ],
            preview_compression: codecs.iter().map(|c| (*c).into()).collect(),
            extraction_compression: codecs.iter().map(|c| (*c).into()).collect(),
            write_compression: Vec::new(),
            write_encryption: Vec::new(),
            encrypted_content: false,
            encrypted_headers: false,
            multi_disk: false,
            solid_streams: false,
            metadata_policies: vec![POLICY, RESTORE_TIMES],
            write: false,
        };
        let mime = ["stored", "base64", "quoted-printable", "x-uuencode"];
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![
                variant(EML, "Email message", &mime),
                variant(MHT, "MHTML web archive", &mime),
                variant(MBOX, "Mailbox", &mime),
                variant(TNEF, "TNEF winmail.dat", &["stored", "LZFu"]),
                variant(TBB, "The Bat! message base", &mime),
            ],
        }
    }
}

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default()
}

/// The variant a file named `name` that starts with `prefix` holds, if it
/// is mail.
fn variant(name: &str, prefix: &[u8]) -> Option<&'static str> {
    if prefix.starts_with(&tnef::SIGNATURE) {
        return Some(TNEF);
    }
    if tbb::is_base(prefix) {
        return Some(TBB);
    }
    if mime::looks_like_mailbox(prefix) {
        return Some(MBOX);
    }
    if mime::looks_like_message(prefix) {
        return Some(message_variant(name, prefix));
    }
    None
}

/// What `prefix` holds, for a diagnosis of a file that does not open.
pub(in crate::archive) fn label(prefix: &[u8]) -> Option<&'static str> {
    variant("", prefix).map(|format| match format {
        TNEF => "TNEF winmail.dat",
        TBB => "The Bat! message base",
        MBOX => "mailbox",
        MHT => "MHTML web archive",
        _ => "email message",
    })
}

fn message_variant(name: &str, prefix: &[u8]) -> &'static str {
    let snapshot = prefix
        .split(|&b| b == b'\n')
        .take_while(|line| !matches!(line, [] | [b'\r']))
        .any(|line| {
            line.len() > 26 && line[..26].eq_ignore_ascii_case(b"snapshot-content-location:")
        });
    if snapshot || matches!(extension(name).as_str(), "mht" | "mhtml") {
        MHT
    } else {
        EML
    }
}

/// Whether the first line of `prefix` is a header field.
fn starts_with_field(prefix: &[u8]) -> bool {
    let line = prefix.split(|&b| b == b'\n').next().unwrap_or_default();
    line.iter()
        .position(|&b| b == b':')
        .is_some_and(|colon| header::is_field_name(&line[..colon]))
}

impl ArchiveProvider for MailProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        Self::describe()
    }
    fn recognizes(&self, prefix: &[u8]) -> bool {
        variant("", prefix).is_some()
    }
    fn recognizes_name(&self, name: &str, prefix: &[u8]) -> bool {
        match extension(name).as_str() {
            "eml" | "mht" | "mhtml" => starts_with_field(prefix),
            "mbox" | "mbx" => prefix.starts_with(b"From "),
            // An encrypted base has no known signature, and opening it says
            // so.
            "tbb" => true,
            _ => false,
        }
    }
    fn recognized_format(&self, name: &str, prefix: &[u8]) -> Option<String> {
        variant(name, prefix)
            .or_else(|| match extension(name).as_str() {
                "mbox" | "mbx" => Some(MBOX),
                "tbb" => Some(TBB),
                _ => Some(message_variant(name, prefix)),
            })
            .map(Into::into)
    }
    fn meters_reads(&self) -> bool {
        true
    }
    fn open(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        self.open_with_progress(
            source,
            policy,
            limits,
            cancel,
            password,
            &OpenProgressSink::default(),
        )
    }
    fn open_with_progress(
        &self,
        source: ProviderSource,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cancel.check()?;
        let name = source
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let marked = source.file.try_clone()?;
        let host = Arc::new(HostFile::from_open(source.path, source.file, None, true)?);
        let whole = Span::whole(host.len());
        let mut ix = Index::new(host, source.meter, limits, cancel, progress);
        let prefix = ix.read(whole.part(0, whole.len.min(512))?)?;
        let format = variant(&name, &prefix)
            .or_else(|| {
                MailProvider.recognizes_name(&name, &prefix).then(|| {
                    match extension(&name).as_str() {
                        "mbox" | "mbx" => MBOX,
                        "tbb" => TBB,
                        _ => message_variant(&name, &prefix),
                    }
                })
            })
            .ok_or_else(|| bad("not a message, mailbox or TNEF stream"))?;
        let mut layout = Layout {
            ix: &mut ix,
            names: Names::default(),
            mht: format == MHT,
        };
        match format {
            TNEF => tnef::read(&mut layout, whole, "")?,
            MBOX => mailbox(&mut layout, whole)?,
            TBB => tbb::read(&mut layout, whole)?,
            _ => message(&mut layout, whole)?,
        }
        ix.finish(marked, format)
    }
}

/// Where entries go: the index, and the paths taken so far.
pub(super) struct Layout<'p, 'a> {
    pub ix: &'p mut Index<'a>,
    names: Names,
    mht: bool,
}

impl Layout<'_, '_> {
    /// A path in `folder` for `name` that no other entry has, numbered
    /// `name (2).ext` and on as the Finder and mail apps number copies.
    pub fn unique(&mut self, folder: &str, name: &str) -> String {
        let folder = if folder.is_empty() {
            String::new()
        } else {
            format!("{folder}/")
        };
        let (name, _) = self.names.take(&folder, name);
        folder + &name
    }
}

/// The paths that are taken, in lower case, so that names that differ only in
/// case get numbers too.
#[derive(Debug, Default)]
pub(in crate::archive) struct Names {
    taken: HashSet<String>,
    /// Where to look for the next free number of a path that is taken. A
    /// message can have tens of thousands of files with one name.
    next: HashMap<String, u32>,
}

impl Names {
    /// Take `path`, or the first `path (2)` and on that is free and has a
    /// free `.eml` next to it.
    fn take_folder(&mut self, path: &str) -> String {
        // The slash keeps this apart from the count of a file with the name.
        let next = self.next.entry(path.to_lowercase() + "/").or_insert(1);
        loop {
            let copy = *next;
            *next += 1;
            let folder = match copy {
                1 => path.to_owned(),
                copy => format!("{path} ({copy})"),
            };
            let key = folder.to_lowercase();
            if !self.taken.contains(&format!("{key}.eml")) && self.taken.insert(key) {
                return folder;
            }
        }
    }

    /// Take `path`, whether it is free or not.
    pub fn reserve(&mut self, path: &str) {
        self.taken.insert(path.to_lowercase());
    }

    /// Take `name`, or the first `name (2).ext` and on that is free, in
    /// `folder`, which is empty or ends with a slash. Gives the name and its
    /// number.
    pub fn take(&mut self, folder: &str, name: &str) -> (String, u32) {
        self.take_from(2, folder, name)
    }

    /// Take `name`, or the first free one from `name (start).ext` on.
    pub fn take_from(&mut self, start: u32, folder: &str, name: &str) -> (String, u32) {
        let path = |name: &str| format!("{folder}{name}").to_lowercase();
        let first = path(name);
        if !self.taken.contains(&first) {
            self.taken.insert(first);
            return (name.to_owned(), 1);
        }
        let next = self.next.entry(first).or_insert(start);
        loop {
            let copy = *next;
            *next += 1;
            let candidate = with_number(name, copy);
            if self.taken.insert(path(&candidate)) {
                return (candidate, copy);
            }
        }
    }
}

/// The name of the copy `copy` of `name`, counted from 1.
pub(in crate::archive) fn numbered(name: &str, copy: u32) -> String {
    if copy == 1 {
        return name.to_owned();
    }
    with_number(name, copy)
}

fn with_number(name: &str, copy: u32) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem} ({copy}).{ext}"),
        _ => format!("{name} ({copy})"),
    }
}

/// Add the details that have a value, in order.
pub(super) fn unique_details<const N: usize>(
    details: &mut Vec<FormatDetail>,
    optional: [(&'static str, Option<String>); N],
) {
    for (name, value) in optional {
        if let Some(value) = value.filter(|v| !v.is_empty()) {
            details.push(FormatDetail::new(name, value));
        }
    }
}

/// A name from a message made safe as one path component on every
/// platform: the last segment of a path, characters Windows reserves and
/// control characters as `_`, no trailing dot or space, no device name, at
/// most [`MAX_NAME`] bytes with the extension kept. `None` when nothing is
/// left.
pub(in crate::archive) fn file_name(raw: &str) -> Option<String> {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let clean: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim().trim_end_matches(['.', ' ']).to_owned();
    if clean.is_empty() || clean.chars().all(|c| c == '.') {
        return None;
    }
    let mut name = if clean.len() > MAX_NAME {
        use sha2::{Digest, Sha256};
        let digest = format!("{:x}", Sha256::digest(base.as_bytes()));
        let ext = clean
            .rsplit_once('.')
            .map(|(_, ext)| ext)
            .filter(|ext| ext.len() <= 16)
            .map(|ext| format!(".{ext}"))
            .unwrap_or_default();
        let mut end = MAX_NAME - ext.len() - 9;
        while !clean.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}~{}{ext}", clean[..end].trim_end(), &digest[..8])
    } else {
        clean
    };
    if crate::archive::extraction::reserved_device_name(&name)
        || crate::archive::extraction::reserved_stage_name(name.as_ref())
    {
        name.insert(0, '_');
    }
    Some(name)
}

/// The longest subject in the name of a message of a list, in bytes.
const SUBJECT_IN_NAME: usize = 80;

/// The whole of a title, such as a subject, as one component of a path. It is
/// no path, so a slash in it becomes `_` like the other characters that a name
/// cannot have.
pub(in crate::archive) fn title_name(title: &str) -> Option<String> {
    file_name(&title.replace(['/', '\\'], "_"))
}

/// The name of the message `number` in a list: the number, which has at least
/// `width` digits, and the start of the subject.
pub(in crate::archive) fn message_name(number: usize, width: usize, subject: &str) -> String {
    let mut name = format!("{number:0width$}");
    if let Some(subject) = title_name(subject) {
        let end = subject.floor_char_boundary(SUBJECT_IN_NAME);
        name.push(' ');
        name.push_str(subject[..end].trim_end_matches(['.', ' ']));
    }
    name
}

/// The extension for a part of `kind` that has no name.
fn extension_for(kind: &str) -> &'static str {
    match kind {
        "text/plain" => "txt",
        "text/html" => "html",
        "text/css" => "css",
        "text/csv" => "csv",
        "text/calendar" => "ics",
        "text/vcard" | "text/x-vcard" | "text/directory" => "vcf",
        "text/xml" | "application/xml" => "xml",
        "text/javascript" | "application/javascript" => "js",
        "text/rtf" | "application/rtf" => "rtf",
        "text/markdown" => "md",
        "application/json" => "json",
        "application/pdf" => "pdf",
        "application/zip" => "zip",
        "application/gzip" => "gz",
        "application/ms-tnef" | "application/vnd.ms-tnef" => "dat",
        "application/pgp-signature" => "asc",
        "application/pgp-encrypted" => "pgp",
        "application/pkcs7-signature" | "application/x-pkcs7-signature" => "p7s",
        "application/pkcs7-mime" | "application/x-pkcs7-mime" => "p7m",
        "application/msword" => "doc",
        "application/vnd.ms-excel" => "xls",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => "docx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => "xlsx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => "pptx",
        "message/rfc822" | "message/global" => "eml",
        "message/delivery-status" | "message/global-delivery-status" => "txt",
        "image/png" => "png",
        "image/jpeg" | "image/jpg" | "image/pjpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "image/bmp" => "bmp",
        "image/tiff" => "tif",
        "image/heic" => "heic",
        "audio/mpeg" => "mp3",
        "audio/wav" | "audio/x-wav" => "wav",
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        kind if kind.starts_with("text/") => "txt",
        _ => "bin",
    }
}

/// The last segment of a URL in a `Content-Location`, decoded, for a part
/// of a saved web page. A folder's URL names no file.
fn location_name(location: &str) -> Option<String> {
    let path = location.split(['?', '#']).next().unwrap_or_default();
    if path.ends_with('/') {
        return None;
    }
    let path = path.split_once("://").map_or(path, |(_, rest)| {
        rest.split_once('/').map_or("", |(_, path)| path)
    });
    let segment = path.rsplit('/').next().unwrap_or_default();
    let mut bytes = Vec::with_capacity(segment.len());
    let raw = segment.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%'
            && let Some(byte) = raw
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok())
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            bytes.push(byte);
            i += 3;
            continue;
        }
        bytes.push(raw[i]);
        i += 1;
    }
    file_name(&header::lossy(&bytes))
}

/// The date of a message, as seconds since the epoch.
fn date(headers: &Headers) -> Option<i64> {
    let value = headers.get("date")?;
    jiff::fmt::rfc2822::DateTimeParser::new()
        .relaxed_weekday(true)
        .parse_timestamp(value)
        .ok()
        .map(|moment| moment.as_second())
}

/// One message whose parts go in `folder`, with its date on every entry.
struct Message<'m> {
    folder: &'m str,
    date: Option<i64>,
}

impl Layout<'_, '_> {
    fn add(
        &mut self,
        message: &Message<'_>,
        name: &str,
        raw: &[u8],
        piece: Piece,
        details: Vec<FormatDetail>,
        problems: &[String],
    ) -> Result<(), ArchiveError> {
        let at = match &piece {
            Piece::Transfer(transfer) => transfer.source.at,
            Piece::Source(span) => span.at,
            _ => 0,
        };
        let path = self.unique(message.folder, name);
        let id = self.ix.add(path, raw, at, vec![piece], details)?;
        let row = self.ix.row_mut(id);
        if let Some(seconds) = message.date {
            row.modified_time.utc_seconds = Some(seconds);
            row.modified = row.modified_time.in_zone(&jiff::tz::TimeZone::UTC);
        }
        row.warnings.extend(problems.iter().cloned());
        Ok(())
    }

    /// The parts of `entity`, numbered as IMAP numbers them (RFC 3501
    /// 6.4.5). `body` says whether `entity` is the body of a message
    /// numbered `number`, whose single part is `number.1`.
    fn walk(
        &mut self,
        entity: &Entity,
        message: &Message<'_>,
        number: &str,
        body: bool,
    ) -> Result<(), ArchiveError> {
        self.ix.check()?;
        let child = |i: usize| {
            if number.is_empty() {
                i.to_string()
            } else {
                format!("{number}.{i}")
            }
        };
        match &entity.content {
            Content::Multipart { parts } => {
                // A mailbox can have messages that their writer left so. Only
                // the end of the file says that the rest is missing.
                if entity.cut && self.ix.source_len().saturating_sub(entity.end) <= 2 {
                    self.ix.damage.get_or_insert_with(|| {
                        "The file ends inside a message, so files can be cut short or missing."
                            .into()
                    });
                }
                for problem in &entity.problems {
                    let at = if number.is_empty() {
                        "The message".to_owned()
                    } else {
                        format!("MIME part {number}")
                    };
                    self.ix
                        .warnings
                        .push(format!("{at} at byte {}: {problem}.", entity.start));
                }
                for (i, part) in parts.iter().enumerate() {
                    self.walk(part, message, &child(i + 1), false)?;
                }
                Ok(())
            }
            Content::Leaf {
                body: span,
                encoding,
                decoded,
            } => {
                let number = if body { child(1) } else { number.to_owned() };
                self.leaf(entity, message, &number, *span, *encoding, *decoded)
            }
            Content::Message { body: span, inner } => {
                let number = if body { child(1) } else { number.to_owned() };
                self.attached(entity, message, &number, *span, inner)
            }
        }
    }

    fn names(&self, headers: &Headers) -> (Option<String>, Option<String>) {
        let disposition = headers.get("content-disposition").map(parameters);
        let kind = headers.get("content-type").map(parameters);
        let stored = disposition
            .as_ref()
            .and_then(|p| p.get("filename"))
            .or_else(|| kind.as_ref().and_then(|p| p.get("name")))
            .map(str::to_owned)
            .filter(|name| !name.trim().is_empty());
        let location = headers.text("content-location");
        (stored, location)
    }

    fn details(&self, entity: &Entity, number: &str, kind: &str) -> Vec<FormatDetail> {
        let headers = &entity.headers;
        let disposition = headers
            .get("content-disposition")
            .map(|field| parameters(field).value);
        let charset = headers
            .get("content-type")
            .and_then(|field| parameters(field).get("charset").map(str::to_owned));
        let transfer = transfer_name(headers);
        let mut details = vec![
            FormatDetail::new("MIME part", number.to_owned()),
            FormatDetail::new("Content type", kind.to_owned()),
        ];
        let (stored, _) = self.names(headers);
        unique_details(
            &mut details,
            [
                ("Charset", charset),
                (
                    "Transfer encoding",
                    Some(if transfer.is_empty() {
                        "7bit".into()
                    } else {
                        transfer
                    }),
                ),
                ("Disposition", disposition),
                ("Stored name", stored),
                ("Content-ID", headers.raw("content-id")),
                ("Content-Location", headers.raw("content-location")),
                ("Description", headers.text("content-description")),
                ("Header at", Some(entity.start.to_string())),
            ],
        );
        details
    }

    fn leaf(
        &mut self,
        entity: &Entity,
        message: &Message<'_>,
        number: &str,
        span: Span,
        encoding: Option<transfer::Encoding>,
        decoded: u64,
    ) -> Result<(), ArchiveError> {
        let kind = media_type(&entity.headers, false);
        let (stored, location) = self.names(&entity.headers);
        let attachment = entity
            .headers
            .get("content-disposition")
            .is_some_and(|field| parameters(field).value == "attachment");
        let name = stored
            .as_deref()
            .and_then(file_name)
            .or_else(|| {
                location
                    .as_deref()
                    .filter(|_| self.mht)
                    .and_then(location_name)
            })
            .unwrap_or_else(|| {
                let ext = extension_for(&kind);
                if !attachment && matches!(kind.as_str(), "text/plain" | "text/html") {
                    format!("{}.{ext}", if self.mht { "Page" } else { "Message" })
                } else {
                    format!("Part {number}.{ext}")
                }
            });
        let mut details = self.details(entity, number, &kind);
        details.push(FormatDetail::new("Body at", span.at.to_string()));
        let piece = match encoding {
            Some(encoding) => Piece::Transfer(Transfer {
                source: span,
                encoding,
                decoded,
            }),
            None => Piece::Source(span),
        };
        let raw = stored.unwrap_or_else(|| name.clone());
        self.add(
            message,
            &name,
            raw.as_bytes(),
            piece,
            details,
            &entity.problems,
        )
    }

    /// An attached message: its raw `.eml` and a folder of its parts.
    fn attached(
        &mut self,
        entity: &Entity,
        message: &Message<'_>,
        number: &str,
        span: Span,
        inner: &Entity,
    ) -> Result<(), ArchiveError> {
        let (stored, _) = self.names(&entity.headers);
        let subject = inner.headers.text("subject");
        let stem = match &stored {
            Some(name) => file_name(name),
            None => subject.as_deref().and_then(title_name),
        };
        let stem = stem
            .map(|name| match name.rsplit_once('.') {
                Some((stem, ext)) if ext.eq_ignore_ascii_case("eml") && !stem.is_empty() => {
                    stem.to_owned()
                }
                _ => name,
            })
            .unwrap_or_else(|| format!("Message {number}"));
        let kind = media_type(&entity.headers, false);
        let mut details = self.details(entity, number, &kind);
        details.push(FormatDetail::new("Body at", span.at.to_string()));
        message_details(&mut details, &inner.headers);
        let folder = self.folder_for(message.folder, &stem);
        let file = format!("{}.eml", folder.rsplit('/').next().unwrap_or(&stem));
        let raw = stored.clone().unwrap_or_else(|| file.clone());
        self.add(
            message,
            &file,
            raw.as_bytes(),
            Piece::Source(span),
            details,
            &entity.problems,
        )?;
        let inner_message = Message {
            folder: &folder,
            date: date(&inner.headers).or(message.date),
        };
        self.walk(inner, &inner_message, number, true)
    }

    /// A message of a list: its raw `.eml`, and a folder with its parts.
    /// `received` is its date when the message has none, and `entity` is
    /// `None` for a message without a byte. Returns the folder's name.
    fn listed(
        &mut self,
        stem: &str,
        span: Span,
        entity: Option<&Entity>,
        mut details: Vec<FormatDetail>,
        problems: &[String],
        received: Option<i64>,
    ) -> Result<String, ArchiveError> {
        let folder = self.folder_for("", stem);
        if let Some(entity) = entity {
            message_details(&mut details, &entity.headers);
        }
        let date = entity.and_then(|entity| date(&entity.headers)).or(received);
        let file = format!("{folder}.eml");
        let root = Message { folder: "", date };
        self.add(
            &root,
            &file,
            file.as_bytes(),
            Piece::Source(span),
            details,
            problems,
        )?;
        if let Some(entity) = entity {
            let parts = Message {
                folder: &folder,
                date,
            };
            self.walk(entity, &parts, "", true)?;
        }
        Ok(folder)
    }

    /// A folder in `parent` named `stem` that no entry takes, with
    /// `stem.eml` beside it free too.
    fn folder_for(&mut self, parent: &str, stem: &str) -> String {
        let path = if parent.is_empty() {
            stem.to_owned()
        } else {
            format!("{parent}/{stem}")
        };
        self.names.take_folder(&path)
    }
}

/// The sender, recipients, date, subject and ID of a message.
fn message_details(details: &mut Vec<FormatDetail>, headers: &Headers) {
    unique_details(
        details,
        [
            ("From", headers.text("from")),
            ("To", headers.text("to")),
            ("Date", headers.raw("date")),
            ("Subject", headers.text("subject")),
            ("Message-ID", headers.raw("message-id")),
        ],
    );
}

/// A file with one message: EML or MHTML.
fn message(layout: &mut Layout<'_, '_>, whole: Span) -> Result<(), ArchiveError> {
    let (entity, _) = {
        let mut parser = Parser::new(layout.ix, whole);
        parser.entity(0, &mut Vec::new(), false, 0)?
    };
    let names = [
        ("From", entity.headers.text("from")),
        ("To", entity.headers.text("to")),
        ("Date", entity.headers.raw("date")),
        ("Subject", entity.headers.text("subject")),
        ("Message-ID", entity.headers.raw("message-id")),
        (
            "Snapshot location",
            entity.headers.raw("snapshot-content-location"),
        ),
    ];
    for (name, value) in names {
        if let Some(value) = value {
            layout.ix.fact(name, value);
        }
    }
    let top = Message {
        folder: "",
        date: date(&entity.headers),
    };
    layout.walk(&entity, &top, "", true)
}

/// A mailbox: messages each after a `From ` line, each listed as its raw
/// `.eml` and a folder with its parts.
fn mailbox(layout: &mut Layout<'_, '_>, whole: Span) -> Result<(), ArchiveError> {
    let mut messages: Vec<(Vec<u8>, u64, Entity)> = Vec::new();
    {
        let mut parser = Parser::new(layout.ix, whole);
        let first = parser.next()?.ok_or_else(|| bad("empty mailbox"))?;
        let mut envelope = parser.lines.bytes(&first).to_vec();
        if !envelope.starts_with(b"From ") {
            return Err(bad("a mailbox starts with a From line"));
        }
        loop {
            let start = parser.lines.position();
            let mut stops = vec![Stop::From];
            let (entity, end) = parser.entity(start, &mut stops, false, 0)?;
            messages.push((std::mem::take(&mut envelope), start, entity));
            match end {
                End::From { line } => envelope = line,
                End::Eof | End::Delimiter { .. } => break,
            }
        }
    }
    layout.ix.fact("Messages", messages.len().to_string());
    let width = messages.len().to_string().len().max(4);
    for (index, (envelope, start, entity)) in messages.iter().enumerate() {
        layout.ix.check()?;
        let number = index + 1;
        let subject = entity.headers.text("subject").unwrap_or_default();
        let stem = message_name(number, width, &subject);
        let span = Span {
            at: *start,
            len: entity.end - start,
        };
        let details = vec![
            FormatDetail::new("Message", number.to_string()),
            FormatDetail::new("Envelope", header::lossy(envelope)),
            FormatDetail::new("Message at", start.to_string()),
        ];
        layout.listed(&stem, span, Some(entity), details, &[], None)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_equal_names_get_the_next_number_and_not_a_search_for_it() {
        let mut names = Names::default();
        // Someone's file has the name that a number would make.
        assert_eq!(names.take("a/", "File (3).txt").1, 1);
        assert_eq!(names.take("a/", "file.txt"), ("file.txt".into(), 1));
        assert_eq!(names.take("a/", "File.txt"), ("File (2).txt".into(), 2));
        assert_eq!(names.take("a/", "FILE.txt"), ("FILE (4).txt".into(), 4));
        assert_eq!(names.take("b/", "File.txt").1, 1);
        // Counting from 2 for each of them would take hours.
        for number in 5..300_000 {
            assert_eq!(names.take("a/", "file.txt").1, number);
        }
        // A message and its folder have one number.
        names.reserve("c/Mail (2).eml");
        assert_eq!(names.take_folder("c/Mail"), "c/Mail");
        assert_eq!(names.take_folder("c/mail"), "c/mail (3)");
    }
}
