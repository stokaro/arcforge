//! Archives made byte by byte, so that a test can write what no tool does.

use std::io::Write as _;

use sha1::{Digest as _, Sha1};
use sha2::Digest as _;

pub(super) fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

pub(super) fn zlib(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

/// One `ar` header; `name` fills the field as it is.
pub(super) fn ar_header(name: &str, size: &str) -> Vec<u8> {
    format!(
        "{name:<16}{:<12}{:<6}{:<6}{:<8}{size:<10}`\n",
        0, 0, 0, 100_644
    )
    .into_bytes()
}

pub(super) fn ar(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut bytes = b"!<arch>\n".to_vec();
    for (name, data) in members {
        bytes.extend(ar_header(name, &data.len().to_string()));
        bytes.extend_from_slice(data);
        if data.len() % 2 == 1 {
            bytes.push(b'\n');
        }
    }
    bytes
}

/// The fields of a `newc` header a test sets.
#[derive(Clone)]
pub(super) struct Newc<'a> {
    pub magic: &'a str,
    pub name: &'a str,
    pub mode: u32,
    pub inode: u32,
    pub links: u32,
    pub data: &'a [u8],
    /// The size the header declares, when it is not the data's.
    pub size: Option<u32>,
    pub sum: u32,
}

impl Default for Newc<'_> {
    fn default() -> Self {
        Self {
            magic: "070701",
            name: "file",
            mode: 0o100_644,
            inode: 1,
            links: 1,
            data: b"",
            size: None,
            sum: 0,
        }
    }
}

impl Newc<'_> {
    pub(super) fn bytes(&self) -> Vec<u8> {
        let size = self.size.unwrap_or(self.data.len() as u32);
        let mut bytes = self.magic.as_bytes().to_vec();
        for field in [
            self.inode,
            self.mode,
            0,
            0,
            self.links,
            0,
            size,
            0,
            0,
            0,
            0,
            self.name.len() as u32 + 1,
            self.sum,
        ] {
            bytes.extend(format!("{field:08X}").into_bytes());
        }
        bytes.extend_from_slice(self.name.as_bytes());
        bytes.push(0);
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        bytes.extend_from_slice(self.data);
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        bytes
    }
}

pub(super) fn cpio(members: &[Newc<'_>]) -> Vec<u8> {
    let mut bytes: Vec<u8> = members.iter().flat_map(Newc::bytes).collect();
    bytes.extend(
        Newc {
            name: "TRAILER!!!",
            mode: 0,
            ..Newc::default()
        }
        .bytes(),
    );
    bytes
}

/// A XAR whose table of contents is `files` inside `<toc>`, with the SHA-1
/// checksum of the table at the start of the heap and `heap` after it.
pub(super) fn xar(files: &str, heap: &[u8]) -> Vec<u8> {
    let toc = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><xar><toc><checksum style=\"sha1\"><offset>0</offset><size>20</size></checksum>{files}</toc></xar>"
    );
    let stored = zlib(toc.as_bytes());
    let mut bytes = b"xar!\x00\x1c\x00\x01".to_vec();
    bytes.extend((stored.len() as u64).to_be_bytes());
    bytes.extend((toc.len() as u64).to_be_bytes());
    bytes.extend(1_u32.to_be_bytes());
    bytes.extend_from_slice(&stored);
    bytes.extend_from_slice(&Sha1::digest(&stored));
    bytes.extend_from_slice(heap);
    bytes
}

/// One file of a XAR table, stored at `offset` of the heap after the digest.
pub(super) fn xar_file(name: &str, offset: u64, length: u64, size: u64, style: &str) -> String {
    format!(
        "<file id=\"{offset}\"><name>{name}</name><type>file</type><data><offset>{}</offset><length>{length}</length><size>{size}</size><encoding style=\"{style}\"/></data></file>",
        offset + 20
    )
}

/// A value of an RPM header.
pub(super) enum Value<'a> {
    Short(&'a [u16]),
    Long(&'a [u32]),
    Text(&'a str),
    Texts(&'a [&'a str]),
    /// An entry as it is: type, offset and count.
    Raw(u32, u32, u32),
}

/// An RPM header structure.
pub(super) fn rpm_header(tags: &[(u32, Value<'_>)]) -> Vec<u8> {
    let mut index = Vec::new();
    let mut store: Vec<u8> = Vec::new();
    for (tag, value) in tags {
        let align = match value {
            Value::Short(_) => 2,
            Value::Long(_) => 4,
            _ => 1,
        };
        store.resize(store.len().next_multiple_of(align), 0);
        let at = store.len() as u32;
        let entry = match value {
            Value::Short(values) => {
                store.extend(values.iter().flat_map(|value| value.to_be_bytes()));
                (3, at, values.len() as u32)
            }
            Value::Long(values) => {
                store.extend(values.iter().flat_map(|value| value.to_be_bytes()));
                (4, at, values.len() as u32)
            }
            Value::Text(text) => {
                store.extend_from_slice(text.as_bytes());
                store.push(0);
                (6, at, 1)
            }
            Value::Texts(texts) => {
                for text in *texts {
                    store.extend_from_slice(text.as_bytes());
                    store.push(0);
                }
                (8, at, texts.len() as u32)
            }
            Value::Raw(kind, offset, count) => (*kind, *offset, *count),
        };
        for field in [*tag, entry.0, entry.1, entry.2] {
            index.extend(field.to_be_bytes());
        }
    }
    let mut bytes = vec![0x8e, 0xad, 0xe8, 0x01, 0, 0, 0, 0];
    bytes.extend((tags.len() as u32).to_be_bytes());
    bytes.extend((store.len() as u32).to_be_bytes());
    bytes.extend(index);
    bytes.extend(store);
    bytes
}

/// An RPM with a SHA-256 digest of `header` in its signature header.
pub(super) fn rpm(header: &[u8], payload: &[u8]) -> Vec<u8> {
    let digest: String = sha2::Sha256::digest(header)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let mut bytes = vec![0xed, 0xab, 0xee, 0xdb, 3, 0];
    bytes.resize(96, 0);
    bytes[79] = 5;
    bytes.extend(rpm_header(&[(273, Value::Text(&digest))]));
    bytes.resize(bytes.len().next_multiple_of(8), 0);
    bytes.extend_from_slice(header);
    bytes.extend_from_slice(payload);
    bytes
}

/// The tags of a package with these files, each a path in `/`, its mode and
/// the size of its data.
pub(super) fn rpm_files(files: &[(&str, u16, u32)], extra: Vec<(u32, Value<'_>)>) -> Vec<u8> {
    let names: Vec<&str> = files.iter().map(|file| file.0).collect();
    let modes: Vec<u16> = files.iter().map(|file| file.1).collect();
    let sizes: Vec<u32> = files.iter().map(|file| file.2).collect();
    let folders = vec![0_u32; files.len()];
    let mut tags = vec![
        (1000, Value::Text("made")),
        (1001, Value::Text("1")),
        (1002, Value::Text("2")),
        (1028, Value::Long(&sizes)),
        (1030, Value::Short(&modes)),
        (1116, Value::Long(&folders)),
        (1117, Value::Texts(&names)),
        (1118, Value::Texts(&["/"])),
    ];
    tags.extend(extra);
    rpm_header(&tags)
}
