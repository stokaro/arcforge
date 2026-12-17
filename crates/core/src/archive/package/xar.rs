//! XAR: a header, a compressed XML table of contents and a heap that holds
//! each member's data on its own.
//!
//! From `xar.h` and the format description of the xar project
//! (docs/packages.md).

use std::collections::HashMap;
use std::io::{self, Read};

use super::super::stream::StreamFormat;
use super::super::{ArchiveError, FormatDetail};
use super::digest::{Algorithm, Check, Hasher, Recorded};
use super::input::{Layer, Part, PartInput, Window};
use super::model::{Body, Contents, Encoding, Item, Kind, MAX_NAME, Owner, Section};
use super::opening::Opening;
use super::xml::{self, Step};

pub(super) const MAGIC: &[u8; 4] = b"xar!";

/// A member of the table of contents.
#[derive(Debug, Default)]
pub(super) struct File {
    parent: Option<usize>,
    id: String,
    name: Vec<u8>,
    /// The table gives the name more than once, and not the same.
    renamed: bool,
    /// The path in the archive, once the table is complete.
    pub path: Vec<u8>,
    kind: String,
    /// The `link` of a hard link's type: another member's ID, or `original`.
    original: Option<String>,
    target: Vec<u8>,
    pub mode: Option<u32>,
    uid: Option<u64>,
    gid: Option<u64>,
    user: Option<String>,
    group: Option<String>,
    modified: Option<i64>,
    device: (u32, u32),
    pub data: Option<Data>,
    attributes: Vec<String>,
}

/// Where and how a member's data is stored.
#[derive(Debug, Default)]
pub(super) struct Data {
    /// The offset in the heap and the size there.
    offset: u64,
    length: u64,
    /// The size of the decoded data.
    pub size: u64,
    style: Option<String>,
    /// The digest of the stored bytes and of the decoded ones.
    archived: Option<(String, String)>,
    extracted: Option<(String, String)>,
}

impl Data {
    pub(super) fn encoding(&self) -> Encoding {
        match self.style.as_deref() {
            None | Some("application/octet-stream" | "") => Encoding::Stored,
            Some("application/x-gzip" | "application/zlib") => Encoding::Gzip,
            Some("application/x-bzip2") => Encoding::Bzip2,
            Some("application/x-lzma") => Encoding::Lzma,
            Some("application/x-xz") => Encoding::Xz,
            Some(other) => Encoding::Other(other.into()),
        }
    }

    /// The digest of the bytes the file stores.
    pub(super) fn stored_digest(&self) -> Option<Recorded> {
        recorded(self.archived.as_ref())
    }

    pub(super) fn extracted_digest(&self) -> Option<Recorded> {
        recorded(self.extracted.as_ref())
    }
}

fn recorded(digest: Option<&(String, String)>) -> Option<Recorded> {
    let (style, value) = digest?;
    Recorded::from_hex(Algorithm::from_style(style)?, value)
}

/// The table of contents.
#[derive(Debug, Default)]
pub(super) struct Toc {
    pub files: Vec<File>,
    created: Option<String>,
    /// The styles of the signatures, which are not checked.
    signatures: Vec<String>,
    checksum: Option<Sum>,
    /// Where the heap starts in the file.
    pub heap: u64,
}

#[derive(Debug, Default)]
struct Sum {
    style: String,
    offset: u64,
    size: u64,
}

fn invalid(message: impl Into<String>) -> ArchiveError {
    ArchiveError::InvalidArchive(message.into())
}

/// The fields of the file's header.
struct Header {
    size: u64,
    /// The stored and the decoded size of the table of contents.
    stored: u64,
    decoded: u64,
    /// The checksum algorithm: 0 for none, 1 for SHA-1 and 2 for MD5. The
    /// original format has 3 for one that the rest of the header names;
    /// Apple's has no name there, 3 for SHA-256 and 4 for SHA-512.
    algorithm: u32,
    named: String,
}

impl Header {
    fn read(prefix: &[u8], length: u64) -> Result<Self, ArchiveError> {
        if !prefix.starts_with(MAGIC) {
            return Err(invalid("not a XAR archive"));
        }
        let cut = || invalid("the XAR header is cut off");
        let bytes = prefix.get(..28).ok_or_else(cut)?;
        let size = u16::from_be_bytes([bytes[4], bytes[5]]);
        let version = u16::from_be_bytes([bytes[6], bytes[7]]);
        let long = |at: usize| u64::from_be_bytes(bytes[at..at + 8].try_into().expect("eight"));
        if version != 1 {
            return Err(ArchiveError::Unsupported(format!(
                "the XAR archive is of version {version}; ArcForge reads version 1"
            )));
        }
        if size < 28 {
            return Err(invalid("the XAR header declares an impossible size"));
        }
        let header = Self {
            size: size.into(),
            stored: long(8),
            decoded: long(16),
            algorithm: u32::from_be_bytes(bytes[24..28].try_into().expect("four")),
            named: prefix
                .get(28..size.into())
                .map(|name| {
                    let end = name.iter().position(|&byte| byte == 0);
                    String::from_utf8_lossy(&name[..end.unwrap_or(name.len())]).into_owned()
                })
                .unwrap_or_default(),
        };
        if Window::new(header.size, header.stored, length).is_none() {
            return Err(invalid("the file ends inside its table of contents"));
        }
        Ok(header)
    }

    /// The checksum's name, as the table's `style` should have it.
    fn style(&self) -> Option<&str> {
        match self.algorithm {
            0 => Some("none"),
            1 => Some("sha1"),
            2 => Some("md5"),
            3 if self.named.is_empty() => Some("sha256"),
            3 => Some(&self.named),
            4 => Some("sha512"),
            _ => None,
        }
    }
}

/// The decoded table of contents, which must have the size the header says.
struct TableReader<'a> {
    input: &'a mut PartInput,
    opening: &'a Opening<'a>,
    left: u64,
}

impl Read for TableReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        // One byte more than declared shows that there are more.
        let most =
            usize::try_from(self.left.max(1)).map_or(buffer.len(), |left| left.min(buffer.len()));
        let input = self.input.input();
        let count = input.read(&mut buffer[..most]).map_err(io::Error::other)?;
        if count as u64 > self.left || (count == 0 && self.left > 0) {
            return Err(io::Error::other(invalid(
                "the table of contents does not have the size the header declares",
            )));
        }
        self.left -= count as u64;
        self.opening.report(&*input, true);
        Ok(count)
    }
}

/// Read the table of contents and check it against its digest.
pub(super) fn table(opening: &Opening<'_>) -> Result<Toc, ArchiveError> {
    let header = Header::read(&opening.head, opening.length)?;
    let window = Window {
        start: header.size,
        length: header.stored,
    };
    let part = Part::encoded(window, vec![Layer::Stream(StreamFormat::Zlib)]);
    let mut input = opening.open(&part)?;
    let mut toc = read_table(
        TableReader {
            input: &mut input,
            opening,
            left: header.decoded,
        },
        Some(opening),
    )?;
    if let PartInput::Decoded(input) = &mut input {
        input.finish(&opening.file)?.decoded?;
    }
    toc.heap = window.end();
    check_table(opening, &header, &toc, window)?;
    Ok(toc)
}

/// Compare the stored table of contents with the digest at the place in the
/// heap that the table itself names.
fn check_table(
    opening: &Opening<'_>,
    header: &Header,
    toc: &Toc,
    window: Window,
) -> Result<(), ArchiveError> {
    let Some(sum) = &toc.checksum else {
        return Ok(());
    };
    // Two names for the algorithm that differ let a changed table pass in
    // one reader and not in another.
    if header
        .style()
        .is_none_or(|style| !style.eq_ignore_ascii_case(&sum.style))
    {
        return Err(invalid(
            "the header and the table of contents name different checksums",
        ));
    }
    let Some(algorithm) = Algorithm::from_style(&sum.style) else {
        return Ok(());
    };
    let at = toc
        .heap
        .checked_add(sum.offset)
        .and_then(|start| Window::new(start, sum.size, opening.length))
        .ok_or_else(|| invalid("the checksum of the table of contents is outside the file"))?;
    let recorded = opening.read(Window {
        length: at.length.min(64),
        ..at
    })?;
    let recorded = Recorded::from_bytes(algorithm, &recorded)
        .ok_or_else(|| invalid("the checksum of the table of contents has the wrong size"))?;
    let mut hasher = Hasher::new(algorithm);
    let mut input = opening.open(&Part::stored(window))?;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let count = input.input().read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    if hasher.matches(&recorded) {
        Ok(())
    } else {
        Err(invalid(format!(
            "the table of contents does not match its {} checksum",
            algorithm.label()
        )))
    }
}

/// Read the XML of a table of contents. `opening` takes the charge for what
/// it holds, when there is one.
fn read_table(input: impl Read, opening: Option<&Opening<'_>>) -> Result<Toc, ArchiveError> {
    let mut toc = Toc::default();
    // The members whose elements are open, and the elements open in the last
    // one of them (or in the table itself).
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut path: Vec<String> = Vec::new();
    let mut base64 = false;
    let mut style: Option<String> = None;
    let mut seen = false;
    xml::read(input, "the table of contents", &mut |step| {
        match step {
            Step::Open(name, attributes) => {
                if path.is_empty() && name != "xar" {
                    return Err(invalid("the table of contents is not one of a XAR archive"));
                }
                seen = true;
                let inside = open.last().map_or(0, |&(_, depth)| depth);
                let here = path.len() - inside;
                let member = match open.is_empty() {
                    true => path == ["xar", "toc"],
                    false => here == 0,
                };
                if name == "file" && member {
                    if let Some(opening) = opening {
                        opening.member()?;
                        opening.charge(size_of::<File>() as u64)?;
                    }
                    toc.files.push(File {
                        parent: open.last().map(|&(file, _)| file),
                        id: attributes.get("id").unwrap_or_default().to_owned(),
                        ..File::default()
                    });
                    path.push(name.to_owned());
                    open.push((toc.files.len() - 1, path.len()));
                    return Ok(());
                }
                match name {
                    "name" => base64 = attributes.get("enctype") == Some("base64"),
                    "type" => {
                        if let (Some(&(file, _)), 0) = (open.last(), here) {
                            toc.files[file].original =
                                attributes.get("link").map(ToOwned::to_owned);
                        }
                    }
                    "encoding" => {
                        style = attributes.get("style").map(ToOwned::to_owned);
                    }
                    "signature" | "x-signature" if open.is_empty() => {
                        toc.signatures
                            .push(attributes.get("style").unwrap_or("unnamed").to_owned());
                    }
                    "checksum" if open.is_empty() => {
                        toc.checksum = Some(Sum {
                            style: attributes.get("style").unwrap_or_default().to_owned(),
                            ..Sum::default()
                        });
                    }
                    "extracted-checksum" | "unarchived-checksum" | "archived-checksum" => {
                        style = attributes.get("style").map(ToOwned::to_owned);
                    }
                    _ => {}
                }
                path.push(name.to_owned());
            }
            Step::Close(name, text) => {
                path.pop();
                let Some(&(file, inside)) = open.last() else {
                    return close_in_table(&mut toc, &path, name, text);
                };
                if path.len() < inside {
                    open.pop();
                    return Ok(());
                }
                let parents: Vec<&str> = path[inside..].iter().map(String::as_str).collect();
                let file = &mut toc.files[file];
                if let Some(opening) = opening {
                    opening.charge(text.len() as u64)?;
                }
                close_in_file(file, &parents, name, text, base64, &mut style)?;
            }
        }
        Ok(())
    })?;
    if !seen {
        return Err(invalid("the table of contents is empty"));
    }
    name_paths(&mut toc, opening)?;
    Ok(toc)
}

fn number(text: &str, what: &str) -> Result<u64, ArchiveError> {
    text.parse()
        .map_err(|_| invalid(format!("the table of contents has a malformed {what}")))
}

fn close_in_table(
    toc: &mut Toc,
    path: &[String],
    name: &str,
    text: &str,
) -> Result<(), ArchiveError> {
    let parent = path.last().map(String::as_str);
    match (parent, name) {
        (Some("toc"), "creation-time") => toc.created = Some(text.to_owned()),
        (Some("checksum"), "offset" | "size") => {
            let value = number(text, "checksum place")?;
            if let Some(sum) = &mut toc.checksum {
                *(if name == "offset" {
                    &mut sum.offset
                } else {
                    &mut sum.size
                }) = value;
            }
        }
        _ => {}
    }
    Ok(())
}

fn close_in_file(
    file: &mut File,
    parents: &[&str],
    name: &str,
    text: &str,
    base64: bool,
    style: &mut Option<String>,
) -> Result<(), ArchiveError> {
    match (parents, name) {
        ([], "name") => {
            let name = if base64 {
                decode_base64(text)
                    .ok_or_else(|| invalid("the table of contents has a malformed name"))?
            } else {
                text.as_bytes().to_vec()
            };
            if name.len() as u64 > MAX_NAME {
                return Err(invalid("the table of contents has a name that is too long"));
            }
            // Apple's packages give some names twice.
            if file.name.is_empty() {
                file.name = name;
            } else if file.name != name {
                file.renamed = true;
            }
        }
        ([], "type") => text.clone_into(&mut file.kind),
        ([], "link") => file.target = text.as_bytes().to_vec(),
        ([], "mode") => {
            file.mode = u32::from_str_radix(text, 8).ok().map(|mode| mode & 0o7777);
        }
        ([], "uid") => file.uid = text.parse().ok(),
        ([], "gid") => file.gid = text.parse().ok(),
        ([], "user") => file.user = Some(text.to_owned()),
        ([], "group") => file.group = Some(text.to_owned()),
        ([], "mtime") => file.modified = seconds(text),
        ([], "data") => {
            file.data.get_or_insert_default();
        }
        (["device"], "major") => file.device.0 = text.parse().unwrap_or(0),
        (["device"], "minor") => file.device.1 = text.parse().unwrap_or(0),
        (["ea"], "name") => file.attributes.push(text.to_owned()),
        (["data"], _) => {
            let data = file.data.get_or_insert_default();
            match name {
                "offset" => data.offset = number(text, "data offset")?,
                "length" => data.length = number(text, "data length")?,
                "size" => data.size = number(text, "data size")?,
                "encoding" => data.style = style.take(),
                "archived-checksum" => {
                    data.archived = style.take().map(|style| (style, text.to_owned()));
                }
                "extracted-checksum" | "unarchived-checksum" => {
                    data.extracted = style.take().map(|style| (style, text.to_owned()));
                }
                _ => {}
            }
        }
        _ => {}
    }
    Ok(())
}

/// Join each name to its folder's path.
fn name_paths(toc: &mut Toc, opening: Option<&Opening<'_>>) -> Result<(), ArchiveError> {
    for index in 0..toc.files.len() {
        let name = std::mem::take(&mut toc.files[index].name);
        if name.is_empty() {
            return Err(invalid("the table of contents has a member without a name"));
        }
        // A folder comes before its members, so its path is complete.
        let path = match toc.files[index].parent {
            None => name,
            Some(parent) => {
                let folder = &toc.files[parent].path;
                if (folder.len() + name.len()) as u64 >= MAX_NAME {
                    return Err(invalid("the table of contents has a path that is too long"));
                }
                [folder, &b"/"[..], &name].concat()
            }
        };
        if let Some(opening) = opening {
            opening.charge(path.len() as u64)?;
        }
        toc.files[index].path = path;
    }
    Ok(())
}

/// The time of `2026-12-11T10:00:00Z`; some writers leave out the zone,
/// which is UTC.
fn seconds(text: &str) -> Option<i64> {
    let time = text
        .parse::<jiff::Timestamp>()
        .or_else(|_| format!("{text}Z").parse())
        .ok()?;
    Some(time.as_second())
}

pub(in crate::archive) fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0_u32, 0);
    for byte in text.bytes().filter(|byte| !byte.is_ascii_whitespace()) {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => continue,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    Some(bytes)
}

impl File {
    pub(super) fn kind(&self) -> Kind {
        match self.kind.as_str() {
            "file" | "hardlink" => Kind::File,
            "directory" => Kind::Directory,
            "symlink" => Kind::Symlink,
            "fifo" => Kind::Fifo,
            "character special" => Kind::CharDevice,
            "block special" => Kind::BlockDevice,
            "socket" => Kind::Socket,
            "" => Kind::Other("No type".into()),
            other => Kind::Other(other.into()),
        }
    }

    /// Where the data is in the file; `None` when that is outside of it.
    pub(super) fn window(&self, heap: u64, length: u64) -> Option<Window> {
        let data = self.data.as_ref()?;
        Window::new(heap.checked_add(data.offset)?, data.length, length)
    }

    /// The decoders around the data.
    pub(super) fn layers(
        &self,
        opening: &Opening<'_>,
        window: Window,
    ) -> Result<Vec<Layer>, ArchiveError> {
        let encoding = self.data.as_ref().map_or(Encoding::Stored, Data::encoding);
        let head = opening.read(Window {
            length: window.length.min(6),
            ..window
        })?;
        encoding.layers(&head)
    }
}

impl Toc {
    /// The members as entries. A member whose data is outside the file is
    /// listed as damaged.
    pub(super) fn items(
        &self,
        opening: &Opening<'_>,
        contents: &mut Contents,
        wanted: &dyn Fn(usize) -> bool,
    ) -> Vec<Item> {
        let mut items: Vec<Item> = Vec::new();
        let mut by_id: HashMap<&str, usize> = HashMap::new();
        let mut linked = Vec::new();
        let mut cut = 0_u64;
        for (_, file) in self.files.iter().enumerate().filter(|(at, _)| wanted(*at)) {
            let kind = file.kind();
            let mut item = Item::new(part_name(&file.path), kind.clone());
            item.utf8 = std::str::from_utf8(&file.path).is_ok();
            item.mode = file.mode;
            item.modified = file.modified;
            item.owner = owner(file.uid, file.user.as_deref());
            item.group = owner(file.gid, file.group.as_deref());
            item.attested = self.checksum.is_some();
            match kind {
                Kind::File => {
                    let link = file
                        .original
                        .as_deref()
                        .filter(|link| file.kind == "hardlink" && *link != "original");
                    match (&file.data, link) {
                        (None, Some(link)) => linked.push((items.len(), link)),
                        (None, None) => {}
                        (Some(data), _) => {
                            item.size = data.size;
                            item.offset = self.heap.saturating_add(data.offset);
                            item.body = match file.window(self.heap, opening.length) {
                                Some(window) => Body::Alone {
                                    window,
                                    encoding: data.encoding(),
                                },
                                None => {
                                    cut += 1;
                                    Body::Missing("its data is outside the file".into())
                                }
                            };
                            item.check = recorded(data.extracted.as_ref()).map(Check::Digest);
                            if item.check.is_none()
                                && let Some((style, _)) = &data.extracted
                            {
                                item.facts
                                    .push(("Recorded check", format!("{style}, not checked")));
                            }
                            if let Some(style) = &data.style {
                                item.facts.push(("Encoding", style.clone()));
                            }
                        }
                    }
                    by_id.entry(&file.id).or_insert(items.len());
                }
                Kind::Symlink => item.target.clone_from(&file.target),
                Kind::CharDevice | Kind::BlockDevice => item.device = Some(file.device),
                _ => {}
            }
            if !file.attributes.is_empty() {
                item.facts.push((
                    "Extended attributes",
                    format!("{} (not restored)", file.attributes.join(", ")),
                ));
            }
            if file.renamed {
                item.warnings.push(
                    "The table of contents gives this member several names; this is the first."
                        .into(),
                );
            }
            items.push(item);
        }
        for (item, link) in linked {
            match by_id.get(link) {
                Some(&source) if source != item && items[source].shares.is_none() => {
                    items[item].shares = Some(source);
                }
                _ => {
                    items[item].body =
                        Body::Missing("the member this hard link names is not there".into());
                }
            }
        }
        if cut > 0 {
            contents.damaged(format!(
                "the file is cut off: the data of {cut} members is outside of it"
            ));
        }
        items
    }

    /// What Info shows for the archive.
    pub(super) fn describe(&self, contents: &mut Contents) {
        if let Some(created) = &self.created {
            contents.fact("Created", created.clone());
        }
        contents.fact(
            "Table of contents checksum",
            match self.digest() {
                Some(label) => format!("{label}, matches"),
                None => match &self.checksum {
                    Some(sum) if sum.style != "none" => format!("{}, not checked", sum.style),
                    _ => "None".to_owned(),
                },
            },
        );
        contents.facts.push(FormatDetail::new(
            "Signature",
            if self.signatures.is_empty() {
                "None in the file".to_owned()
            } else {
                format!("Present, not checked ({})", self.signatures.join(", "))
            },
        ));
        contents.checks.push(match self.digest() {
            Some(label) => format!(
                "The table of contents matched its {label} checksum when the archive was opened."
            ),
            None => "The table of contents has no checksum that ArcForge compares.".into(),
        });
        contents.checks.push(
            "Each member is compared with the digest the table of contents lists for it, when it has one."
                .into(),
        );
        contents
            .checks
            .push("Signatures are reported, never checked.".into());
    }

    fn digest(&self) -> Option<&'static str> {
        self.checksum
            .as_ref()
            .and_then(|sum| Algorithm::from_style(&sum.style))
            .map(Algorithm::label)
    }
}

/// A path of the table, without what names the folder itself.
fn part_name(path: &[u8]) -> Vec<u8> {
    super::super::tar::part::trim_current(path).to_vec()
}

fn owner(id: Option<u64>, name: Option<&str>) -> Owner {
    Owner {
        id,
        name: name.map(Into::into),
    }
}

/// Where the stored table of contents is, of a file that starts with
/// `prefix`.
pub(super) fn table_window(prefix: &[u8]) -> Option<Window> {
    let header = Header::read(prefix, u64::MAX).ok()?;
    Some(Window {
        start: header.size,
        length: header.stored,
    })
}

/// Whether the members in the first bytes of a table of contents make the
/// archive a macOS package. `table` is the table's first decoded bytes,
/// which may end anywhere.
pub(super) fn names_package(table: impl Read) -> Result<bool, ArchiveError> {
    let mut depth = 0_usize;
    let mut found = false;
    // The error is how this stops early; a table cut short fails as well.
    let stop = || Err(invalid("the question is answered"));
    let read = xml::read(table, "the table of contents", &mut |step| match step {
        Step::Open(name, _) => {
            if depth == 0 && name != "xar" {
                return stop();
            }
            depth += 1;
            Ok(())
        }
        Step::Close(name, text) => {
            depth -= 1;
            // The name of a member at the top: `xar`, `toc` and `file` are
            // still open.
            if depth == 3 && name == "name" && super::pkg::marks_package(text) {
                found = true;
                return stop();
            }
            Ok(())
        }
    });
    match read {
        Ok(()) | Err(ArchiveError::InvalidArchive(_)) => Ok(found),
        Err(error) => Err(error),
    }
}

pub(super) fn open(opening: &Opening<'_>) -> Result<Contents, ArchiveError> {
    let toc = table(opening)?;
    let mut contents = Contents::default();
    toc.describe(&mut contents);
    let items = toc.items(opening, &mut contents, &|_| true);
    contents.sections.push(Section::Items(items));
    Ok(contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_times_are_read_as_the_writers_store_them() {
        assert_eq!(decode_base64("0J/RgNC4"), Some("При".as_bytes().to_vec()));
        assert_eq!(decode_base64("YQ=="), Some(b"a".to_vec()));
        assert_eq!(decode_base64("Y*"), None);
        assert_eq!(seconds("1970-01-02T00:00:00Z"), Some(86_400));
        assert_eq!(seconds("1970-01-02T00:00:00"), Some(86_400));
        assert_eq!(seconds("yesterday"), None);
    }

    #[test]
    fn a_table_gives_paths_and_data() {
        let toc = read_table(
            &br#"<?xml version="1.0"?><xar><toc>
                <checksum style="sha1"><offset>0</offset><size>20</size></checksum>
                <signature style="RSA"><offset>20</offset></signature>
                <file id="1"><name>a</name><type>directory</type>
                  <file id="2"><data><length>3</length><offset>20</offset><size>5</size>
                    <encoding style="application/x-gzip"/>
                    <extracted-checksum style="md5">00</extracted-checksum></data>
                    <ea id="0"><name>com.example</name><offset>9</offset></ea>
                    <name enctype="base64">0J/RgNC4</name><type>file</type></file>
                </file></toc></xar>"#[..],
            None,
        )
        .unwrap();
        assert_eq!(toc.files[0].path, b"a");
        assert_eq!(toc.files[1].path, "a/При".as_bytes());
        assert_eq!(toc.signatures, ["RSA"]);
        assert_eq!(toc.checksum.as_ref().unwrap().size, 20);
        let file = &toc.files[1];
        assert_eq!(file.attributes, ["com.example"]);
        let data = file.data.as_ref().unwrap();
        assert_eq!((data.length, data.offset, data.size), (3, 20, 5));
        assert_eq!(data.encoding(), Encoding::Gzip);
        assert_eq!(recorded(data.extracted.as_ref()), None);
    }

    #[test]
    fn tables_that_are_none_are_refused() {
        for table in [
            "<other/>",
            "<xar><toc><file><type>file</type></file></toc></xar>",
            "<xar><toc><file><name>a</name><data><offset>-1</offset></data></file></toc></xar>",
            "<xar><toc><file><name enctype=\"base64\">*</name></file></toc></xar>",
            "",
        ] {
            assert!(
                matches!(
                    read_table(table.as_bytes(), None),
                    Err(ArchiveError::InvalidArchive(_))
                ),
                "{table}"
            );
        }
    }
}
