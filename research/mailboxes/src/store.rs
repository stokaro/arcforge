//! Folders, messages and attachments ([MS-PST] 2.4) as entries with the
//! names docs/mail.md gives the parts of a saved message.

use crate::ltp::{self, Place, Properties, STRING8, decode, row_ids};
use crate::ndb::{Error, Ndb, Result, bad, crc, u32_at};
use std::collections::HashSet;
use std::io::{self, Write};

const MESSAGE_STORE: u32 = 0x21;
const ROOT_FOLDER: u32 = 0x122;
const RECIPIENTS: u32 = 0x692;
const ATTACHMENTS: u32 = 0x671;
const MAX_DEPTH: usize = 32;
const MAX_ROWS: usize = 1 << 24;

/// How an entry's bytes come from the store.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Form {
    /// As stored.
    Stored,
    /// A string, converted to UTF-8.
    Text,
    /// Compressed RTF ([MS-OXRTFCP]), decompressed.
    Rtf,
}

/// One entry, lent to the visitor: the heap it is in goes on to the next.
pub struct Entry<'a> {
    pub ndb: &'a mut Ndb,
    pub id: String,
    pub path: String,
    pub form: Form,
    page: u32,
    kind: u16,
    place: Place,
    props: &'a mut Properties,
}

impl Entry<'_> {
    pub fn stored_size(&mut self) -> Result<u64> {
        self.props.heap.size(self.ndb, self.place)
    }

    /// Writes the entry's bytes. Attachments go through a block at a time;
    /// bodies are held in memory, up to 64 MiB.
    pub fn copy(&mut self, out: &mut dyn Write) -> Result<u64> {
        if self.form == Form::Stored {
            return self
                .props
                .heap
                .stream(self.ndb, self.place, &mut |part| Ok(out.write_all(part)?));
        }
        let data = self.props.heap.small(self.ndb, self.place, 64 << 20)?;
        let data = match self.form {
            Form::Rtf => decompress_rtf(&data)?,
            _ => decode(self.kind, &data, self.page).into_bytes(),
        };
        out.write_all(&data)?;
        Ok(data.len() as u64)
    }
}

/// What a walk found besides its entries.
#[derive(Default, Debug)]
pub struct Walk {
    pub folders: u64,
    pub messages: u64,
    pub entries: u64,
    pub password: bool,
    pub warnings: Vec<String>,
}

type Visit<'a> = &'a mut dyn FnMut(Entry) -> Result<()>;

/// Lists a store from its top folder. Damage in one folder, message or
/// attachment is a warning; cancellation and I/O errors end the walk.
pub fn walk(ndb: &mut Ndb, visit: Visit) -> Result<Walk> {
    let mut walk = Walk::default();
    let top = top_folder(ndb, &mut walk)?;
    folder(ndb, top, "", 0, &mut HashSet::new(), &mut walk, visit)?;
    Ok(walk)
}

fn open(ndb: &mut Ndb, nid: u32) -> Result<Properties> {
    match ndb.node(nid)? {
        Some(node) => Properties::open(ndb, node),
        None => bad(format!("node {nid:#x} is missing")),
    }
}

/// The folder a mail program shows as the top. A PST names it in its store;
/// an OST does not, and has an IPM_SUBTREE under each of "Root - Public" and
/// "Root - Mailbox". The root folder is the answer when neither is there.
fn top_folder(ndb: &mut Ndb, walk: &mut Walk) -> Result<u32> {
    let mut store = open(ndb, MESSAGE_STORE)?;
    // An OST has all ones here, which is not a password.
    walk.password = store
        .int(0x67FF)
        .is_some_and(|crc| crc != 0 && crc != u32::MAX);
    if let Some((_, place)) = store.place(0x35E0) {
        let entry = store.heap.small(ndb, place, 24)?;
        let nid = u32_at(&entry, 20)?;
        if ndb.node(nid)?.is_some() {
            return Ok(nid);
        }
        walk.warnings
            .push(format!("the top folder {nid:#x} is missing"));
    }
    for root in children(ndb, ROOT_FOLDER)? {
        if open(ndb, root)?.text(ndb, 0x3001, 1252)?.as_deref() != Some("Root - Mailbox") {
            continue;
        }
        for nid in children(ndb, root)? {
            if open(ndb, nid)?.text(ndb, 0x3001, 1252)?.as_deref() == Some("IPM_SUBTREE") {
                return Ok(nid);
            }
        }
    }
    Ok(ROOT_FOLDER)
}

/// 2.4.4.4: the folders under `nid`, from its hierarchy table.
fn children(ndb: &mut Ndb, nid: u32) -> Result<Vec<u32>> {
    match ndb.node(nid & !0x1F | 0x0D)? {
        Some(table) => row_ids(ndb, table, MAX_ROWS),
        None => Ok(Vec::new()),
    }
}

/// Turns damage into a warning; `None` is a part that could not be read.
fn keep<T>(result: Result<T>, what: &str, walk: &mut Walk) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(Error::Bad(why)) => {
            walk.warnings.push(format!("{what}: {why}"));
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

#[allow(clippy::too_many_arguments)]
fn folder(
    ndb: &mut Ndb,
    nid: u32,
    path: &str,
    depth: usize,
    seen: &mut HashSet<u32>,
    walk: &mut Walk,
    visit: Visit,
) -> Result<()> {
    if !seen.insert(nid) || depth > MAX_DEPTH {
        walk.warnings.push(format!(
            "{path}: folder {nid:#x} is inside itself or too deep"
        ));
        return Ok(());
    }
    walk.folders += 1;
    let mut names = Names::default();
    let folders = keep(children(ndb, nid), path, walk)?.unwrap_or_default();
    for child in folders {
        // Search folders (type 3) list messages that are in other folders.
        if child & 0x1F != 2 {
            continue;
        }
        let name = keep(
            open(ndb, child).and_then(|mut p| p.text(ndb, 0x3001, 1251)),
            path,
            walk,
        )?;
        let name = names.take(
            &name
                .flatten()
                .unwrap_or_else(|| format!("Folder {child:#x}")),
        );
        folder(
            ndb,
            child,
            &format!("{path}{name}/"),
            depth + 1,
            seen,
            walk,
            visit,
        )?;
    }
    let messages = match ndb.node(nid & !0x1F | 0x0E)? {
        Some(table) => keep(row_ids(ndb, table, MAX_ROWS), path, walk)?.unwrap_or_default(),
        None => Vec::new(),
    };
    for (number, nid) in messages.into_iter().enumerate() {
        walk.messages += 1;
        let opened = open(ndb, nid);
        let Some(mut props) = keep(opened, &format!("{path}{:04}", number + 1), walk)? else {
            continue;
        };
        let title = subject(ndb, &mut props)?;
        let title = names.take(format!("{:04} {title}", number + 1).trim_end());
        let path = format!("{path}{title}/");
        message(
            ndb,
            props,
            &format!("{nid:#x}"),
            &path,
            depth + 1,
            walk,
            visit,
        )?;
    }
    Ok(())
}

fn code_page(props: &Properties) -> u32 {
    props.int(0x3FFD).unwrap_or(1252)
}

/// 2.5.3.1.1.1: a subject that starts with 1 has the length of its prefix
/// in the second character.
pub fn subject(ndb: &mut Ndb, props: &mut Properties) -> Result<String> {
    let text = props.text(ndb, 0x37, code_page(props))?.unwrap_or_default();
    Ok(match text.strip_prefix('\u{1}') {
        Some(rest) => rest.chars().skip(1).collect(),
        None => text,
    })
}

fn message(
    ndb: &mut Ndb,
    mut props: Properties,
    id: &str,
    path: &str,
    depth: usize,
    walk: &mut Walk,
    visit: Visit,
) -> Result<()> {
    let page = code_page(&props);
    let mut names = Names::default();
    let parts = [
        (0x7D, "Headers.txt", Form::Text),
        (0x1000, "Message.txt", Form::Text),
        (0x1013, "Message.html", Form::Stored),
        (0x1009, "Message.rtf", Form::Rtf),
    ];
    for (property, name, form) in parts {
        let Some((kind, place)) = props.place(property) else {
            continue;
        };
        let form = if kind == STRING8 || kind == ltp::STRING {
            Form::Text
        } else {
            form
        };
        walk.entries += 1;
        let entry_id = format!("{id}/{property:#06x}");
        let path = format!("{path}{}", names.take(name));
        let what = path.clone();
        let entry = Entry {
            ndb,
            id: entry_id,
            path,
            form,
            page,
            kind,
            place,
            props: &mut props,
        };
        keep(visit(entry), &what, walk)?;
    }
    for nid in attachment_ids(ndb, &props, path, walk)? {
        let opened = props
            .heap
            .subnode(nid)
            .and_then(|node| Properties::open(ndb, node));
        let Some(mut file) = keep(opened, path, walk)? else {
            continue;
        };
        let name = match file.text(ndb, 0x3707, page)? {
            Some(name) if !name.is_empty() => name,
            _ => file
                .text(ndb, 0x3704, page)?
                .unwrap_or_else(|| format!("Part {nid:#x}")),
        };
        let name = names.take(&name);
        let (entry_id, path) = (format!("{id}/{nid:#x}"), format!("{path}{name}"));
        if file.int(0x3705) == Some(5) {
            let node = keep(file.object(ndb, 0x3701), &path, walk)?.flatten();
            let Some(node) = node else { continue };
            if depth > MAX_DEPTH {
                walk.warnings
                    .push(format!("{path}: attached messages are too deep"));
                continue;
            }
            let Some(inner) = keep(Properties::open(ndb, node), &path, walk)? else {
                continue;
            };
            message(
                ndb,
                inner,
                &entry_id,
                &format!("{path}/"),
                depth + 1,
                walk,
                visit,
            )?;
            continue;
        }
        let Some((kind, mut place)) = file.place(0x3701) else {
            walk.warnings.push(format!(
                "{path}: the store has a link to this file, not its data"
            ));
            continue;
        };
        if kind == ltp::OBJECT {
            // Method 6: an OLE object, stored as a compound file in a subnode.
            let Some(object) = keep(file.heap.small(ndb, place, 8), &path, walk)? else {
                continue;
            };
            place = Place::Node(u32_at(&object, 0)?);
        }
        walk.entries += 1;
        let what = path.clone();
        let entry = Entry {
            ndb,
            id: entry_id,
            path,
            form: Form::Stored,
            page,
            kind,
            place,
            props: &mut file,
        };
        keep(visit(entry), &what, walk)?;
    }
    Ok(())
}

fn attachment_ids(
    ndb: &mut Ndb,
    props: &Properties,
    path: &str,
    walk: &mut Walk,
) -> Result<Vec<u32>> {
    match props.heap.subnodes.get(&ATTACHMENTS) {
        Some(&table) => Ok(keep(row_ids(ndb, table, MAX_ROWS), path, walk)?.unwrap_or_default()),
        None => Ok(Vec::new()),
    }
}

/// The names docs/mail.md describes: no path, no reserved character, and a
/// number for a name that is taken, ignoring case.
#[derive(Default)]
struct Names(HashSet<String>);

impl Names {
    fn take(&mut self, name: &str) -> String {
        let name: String = name
            .chars()
            .take(200)
            .map(|c| {
                if c.is_control() || "<>:\"/\\|?*".contains(c) {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        let name = match name.trim_end_matches(['.', ' ']) {
            "" => "_",
            name => name,
        };
        let (stem, ext) = match name.rfind('.') {
            Some(dot) if dot > 0 => name.split_at(dot),
            _ => (name, ""),
        };
        let mut chosen = name.to_owned();
        let mut number = 2;
        while !self.0.insert(chosen.to_lowercase()) {
            chosen = format!("{stem} ({number}){ext}");
            number += 1;
        }
        chosen
    }
}

/// [MS-OXRTFCP]: LZFu with a 4 KiB dictionary that starts with RTF keywords.
fn decompress_rtf(data: &[u8]) -> Result<Vec<u8>> {
    const PREFIX: &[u8] = b"{\\rtf1\\ansi\\mac\\deff0\\deftab720{\\fonttbl;}{\\f0\\fnil \\froman \\fswiss \
\\fmodern \\fscript \\fdecor MS Sans SerifSymbolArialTimes New RomanCourier{\\colortbl\\red0\\green0\
\\blue0\r\n\\par \\pard\\plain\\f0\\fs20\\b\\i\\u\\tab\\tx";
    let (stored, full) = (u32_at(data, 0)? as usize, u32_at(data, 4)? as usize);
    let body = match data.get(16..stored.saturating_add(4)) {
        Some(body) => body,
        None => return bad("compressed RTF ends early"),
    };
    match data.get(8..12) {
        Some(b"MELA") => return Ok(body[..full.min(body.len())].to_vec()),
        Some(b"LZFu") if crc(body) == u32_at(data, 12)? => {}
        _ => return bad("compressed RTF has a wrong signature or checksum"),
    }
    let mut ring = [b' '; 4096];
    ring[..PREFIX.len()].copy_from_slice(PREFIX);
    let (mut at, mut out, mut input) = (PREFIX.len(), Vec::new(), body.iter().copied());
    let mut next = || {
        input
            .next()
            .ok_or_else(|| Error::Bad("compressed RTF ends early".into()))
    };
    loop {
        let control = next()?;
        for bit in 0..8 {
            if control >> bit & 1 == 0 {
                let byte = next()?;
                out.push(byte);
                ring[at] = byte;
                at = (at + 1) % 4096;
                continue;
            }
            let pair = u16::from_be_bytes([next()?, next()?]);
            let (offset, length) = (usize::from(pair >> 4), usize::from(pair & 15) + 2);
            if offset == at {
                // RAWSIZE covers the text; some writers add a final NUL.
                out.truncate(full);
                return if out.len() == full {
                    Ok(out)
                } else {
                    bad("compressed RTF has another length")
                };
            }
            for n in 0..length {
                let byte = ring[(offset + n) % 4096];
                out.push(byte);
                ring[at] = byte;
                at = (at + 1) % 4096;
            }
        }
    }
}

/// Rebuilds message `nid` as an EML file. This is a new message made from
/// properties, not the one that was received: see "Raw and rebuilt" in
/// docs/research/mailboxes.md for what it loses.
pub fn rebuild(ndb: &mut Ndb, nid: u32, out: &mut dyn Write) -> Result<Vec<String>> {
    let props = open(ndb, nid)?;
    let mut lost = Vec::new();
    rebuild_message(ndb, props, &format!("{nid:x}"), 0, out, &mut lost)?;
    Ok(lost)
}

fn rebuild_message(
    ndb: &mut Ndb,
    mut props: Properties,
    id: &str,
    depth: usize,
    out: &mut dyn Write,
    lost: &mut Vec<String>,
) -> Result<()> {
    let page = code_page(&props);
    match props.text(ndb, 0x7D, page)? {
        Some(headers) => {
            lost.push(
                "the MIME structure and the transfer encodings of the received message".into(),
            );
            let mut skip = false;
            for line in headers.lines().filter(|line| !line.is_empty()) {
                if !line.starts_with([' ', '\t']) {
                    let name = line
                        .split(':')
                        .next()
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    skip = name.starts_with("content-") || name == "mime-version";
                }
                if !skip {
                    write!(out, "{line}\r\n")?;
                }
            }
        }
        None => {
            lost.push(
                "the transport headers: the store has none, they are made from properties".into(),
            );
            let name = props.text(ndb, 0x0C1A, page)?.unwrap_or_default();
            let address = props.text(ndb, 0x0C1F, page)?.unwrap_or_default();
            write!(
                out,
                "From: {} <{}>\r\n",
                word(&name),
                address.replace(['\r', '\n'], "")
            )?;
            write!(out, "Subject: {}\r\n", word(&subject(ndb, &mut props)?))?;
            if let Some(time) = props.long(ndb, 0x39)? {
                write!(out, "Date: {}\r\n", date(time))?;
            }
            if props.heap.subnodes.contains_key(&RECIPIENTS) {
                lost.push("the recipients: this prototype does not read their table".into());
            }
        }
    }
    let boundary = format!("=_{id}");
    write!(
        out,
        "MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"{boundary}\"\r\n\r\n"
    )?;
    let bodies = [
        (0x1000, "text/plain; charset=utf-8", Form::Text),
        (0x1013, "text/html", Form::Stored),
        (0x1009, "application/rtf; name=\"Message.rtf\"", Form::Rtf),
    ];
    for (property, media, form) in bodies {
        let Some((kind, place)) = props.place(property) else {
            continue;
        };
        write!(
            out,
            "--{boundary}\r\nContent-Type: {media}\r\nContent-Transfer-Encoding: base64\r\n\r\n"
        )?;
        let mut encoder = Base64::new(out);
        Entry {
            ndb,
            id: String::new(),
            path: String::new(),
            form,
            page,
            kind,
            place,
            props: &mut props,
        }
        .copy(&mut encoder)?;
        encoder.finish()?;
    }
    let mut walk = Walk::default();
    for nid in attachment_ids(ndb, &props, "", &mut walk)? {
        let mut file = Properties::open(ndb, props.heap.subnode(nid)?)?;
        let name = file.text(ndb, 0x3707, page)?.unwrap_or_default();
        if let Some(inner) = file.object(ndb, 0x3701)? {
            if depth > MAX_DEPTH {
                return bad("attached messages are too deep");
            }
            write!(out, "--{boundary}\r\nContent-Type: message/rfc822\r\n\r\n")?;
            let inner = Properties::open(ndb, inner)?;
            rebuild_message(ndb, inner, &format!("{id}.{nid:x}"), depth + 1, out, lost)?;
            write!(out, "\r\n")?;
            continue;
        }
        let Some((_, place)) = file.place(0x3701) else {
            lost.push(format!(
                "{name}: the store has a link to this file, not its data"
            ));
            continue;
        };
        write!(
            out,
            "--{boundary}\r\nContent-Type: application/octet-stream\r\n"
        )?;
        write!(
            out,
            "Content-Disposition: attachment;\r\n filename*=utf-8''"
        )?;
        for byte in name.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._".contains(&byte) {
                write!(out, "{}", byte as char)?;
            } else {
                write!(out, "%{byte:02X}")?;
            }
        }
        write!(out, "\r\nContent-Transfer-Encoding: base64\r\n\r\n")?;
        let mut encoder = Base64::new(out);
        file.heap
            .stream(ndb, place, &mut |part| Ok(encoder.write_all(part)?))?;
        encoder.finish()?;
    }
    lost.extend(walk.warnings);
    write!(out, "--{boundary}--\r\n")?;
    Ok(())
}

/// RFC 2047: an encoded word for a text that is not printable ASCII.
fn word(text: &str) -> String {
    if text.bytes().all(|b| (0x20..0x7F).contains(&b)) && !text.contains("=?") {
        return text.to_owned();
    }
    let mut encoded = Vec::new();
    // 42 bytes of text stay under the 75 characters of an encoded word.
    let mut chunk = String::new();
    let mut words = Vec::new();
    for c in text.chars().chain(['\0']) {
        if c == '\0' || chunk.len() + c.len_utf8() > 42 {
            encoded.clear();
            let mut encoder = Base64 {
                out: &mut encoded,
                held: Vec::new(),
                column: None,
            };
            let done = encoder
                .write_all(chunk.as_bytes())
                .and_then(|()| encoder.finish());
            debug_assert!(done.is_ok(), "writes to memory");
            words.push(format!("=?utf-8?B?{}?=", String::from_utf8_lossy(&encoded)));
            chunk.clear();
        }
        chunk.push(c);
    }
    words.join("\r\n ")
}

/// A FILETIME as an RFC 5322 date, in UTC.
fn date(time: u64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let seconds = time / 10_000_000;
    let (days, rest) = (seconds / 86400, seconds % 86400);
    // Civil date from days, counted from 0000-03-01.
    let z = days + 584_694;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (
        doy - (153 * mp + 2) / 5 + 1,
        if mp < 10 { mp + 2 } else { mp - 10 },
    );
    let year = yoe + era * 400 + u64::from(month < 2);
    let name = MONTHS[month as usize];
    format!(
        "{day} {name} {year} {:02}:{:02}:{:02} +0000",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

struct Base64<'a> {
    out: &'a mut dyn Write,
    held: Vec<u8>,
    column: Option<usize>,
}

impl<'a> Base64<'a> {
    fn new(out: &'a mut dyn Write) -> Self {
        Self {
            out,
            held: Vec::new(),
            column: Some(0),
        }
    }

    fn group(&mut self, bytes: &[u8]) -> io::Result<()> {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let x = bytes
            .iter()
            .chain(&[0, 0])
            .take(3)
            .fold(0, |x, &b| x << 8 | usize::from(b));
        let mut four = [b'='; 4];
        for (n, c) in four.iter_mut().take(bytes.len() + 1).enumerate() {
            *c = ALPHABET[x >> (18 - 6 * n) & 63];
        }
        self.out.write_all(&four)?;
        if let Some(column) = &mut self.column {
            *column += 4;
            if *column == 76 {
                *column = 0;
                self.out.write_all(b"\r\n")?;
            }
        }
        Ok(())
    }

    fn finish(mut self) -> io::Result<()> {
        let held = std::mem::take(&mut self.held);
        if !held.is_empty() {
            self.group(&held)?;
        }
        match self.column {
            Some(column) if column > 0 => self.out.write_all(b"\r\n"),
            _ => Ok(()),
        }
    }
}

impl Write for Base64<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.held.extend_from_slice(data);
        let whole = self.held.len() / 3 * 3;
        let rest = self.held.split_off(whole);
        let held = std::mem::replace(&mut self.held, rest);
        for group in held.as_chunks::<3>().0 {
            self.group(group)?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// A node's data for the tests, which damage it.
#[cfg(test)]
pub fn node(ndb: &mut Ndb, nid: u32) -> crate::ndb::Node {
    ndb.node(nid).unwrap().unwrap()
}
