//! Declared changes that turn a reference fixture into a negative case, so
//! a negative case never needs a writer of its own. A change that the
//! format's header checks would catch first can be followed by `reseal`,
//! which recomputes those checks and leaves only the intended damage.

use std::io::Read as _;

use serde::Deserialize;

use super::manifest::decode_hex;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::archive) enum Mutation {
    /// Keep this many bytes; a negative number drops that many from the end.
    Truncate(i64),
    /// Drop this many bytes from the start, as in a later part of a split.
    DropFirst(usize),
    /// Unpack the raw DEFLATE that `split-zip-sets.hex` keeps its files in.
    Inflate,
    /// Cut the file where the first, or with `last` the last, occurrence of
    /// these bytes starts.
    CutAt {
        hex: String,
        #[serde(default)]
        last: bool,
    },
    /// Exclusive-or one byte; a negative offset counts from the end.
    Flip { offset: i64, xor: u8 },
    /// Overwrite bytes at an offset.
    Set { offset: i64, hex: String },
    /// Insert bytes before an offset.
    Insert { offset: i64, hex: String },
    /// Replace every occurrence of a name with another of the same length,
    /// in UTF-8 or UTF-16LE; `count` is how many there must be.
    Replace {
        from: String,
        to: String,
        #[serde(default)]
        utf16: bool,
        count: usize,
    },
    /// Recompute the header checks of `tar`, `7z`, `rar5`, `deb`, whose
    /// stored members are TAR archives, `lha` with level 0 and 1 headers, `arj`,
    /// or `wim` with metadata that is not compressed.
    Reseal(String),
}

pub(super) fn apply(what: &str, mut bytes: Vec<u8>, mutations: &[Mutation]) -> Vec<u8> {
    for mutation in mutations {
        match mutation {
            Mutation::Truncate(keep) => {
                let keep = position(what, bytes.len(), *keep);
                bytes.truncate(keep);
            }
            Mutation::DropFirst(count) => {
                assert!(*count < bytes.len(), "{what}: nothing is left");
                bytes.drain(..count);
            }
            Mutation::Inflate => {
                let mut unpacked = Vec::new();
                flate2::read::DeflateDecoder::new(bytes.as_slice())
                    .read_to_end(&mut unpacked)
                    .unwrap_or_else(|error| panic!("{what}: inflate: {error}"));
                bytes = unpacked;
            }
            Mutation::CutAt { hex, last } => {
                let needle = decode_hex(what, hex);
                let at = find(&bytes, &needle, *last)
                    .unwrap_or_else(|| panic!("{what}: cut_at {hex} is not in the fixture"));
                bytes.truncate(at);
            }
            Mutation::Flip { offset, xor } => {
                let at = position(what, bytes.len(), *offset);
                assert!(at < bytes.len(), "{what}: flip past the end");
                bytes[at] ^= xor;
            }
            Mutation::Set { offset, hex } => {
                let at = position(what, bytes.len(), *offset);
                let value = decode_hex(what, hex);
                assert!(at + value.len() <= bytes.len(), "{what}: set past the end");
                bytes[at..at + value.len()].copy_from_slice(&value);
            }
            Mutation::Insert { offset, hex } => {
                let at = position(what, bytes.len(), *offset);
                let value = decode_hex(what, hex);
                bytes.splice(at..at, value);
            }
            Mutation::Replace {
                from,
                to,
                utf16,
                count,
            } => {
                let encode = |text: &str| -> Vec<u8> {
                    if *utf16 {
                        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
                    } else {
                        text.as_bytes().to_vec()
                    }
                };
                let (from, to) = (encode(from), encode(to));
                assert_eq!(from.len(), to.len(), "{what}: replace keeps the length");
                let mut found = 0;
                let mut at = 0;
                while let Some(next) = find(&bytes[at..], &from, false) {
                    let start = at + next;
                    bytes[start..start + to.len()].copy_from_slice(&to);
                    at = start + to.len();
                    found += 1;
                }
                assert_eq!(found, *count, "{what}: replace found {found} occurrences");
            }
            Mutation::Reseal(format) => match format.as_str() {
                "tar" => reseal_tar(what, &mut bytes),
                "7z" => reseal_7z(what, &mut bytes),
                "rar5" => reseal_rar5(what, &mut bytes),
                "deb" => reseal_deb(what, &mut bytes),
                "lha" => reseal_lha(what, &mut bytes),
                "arj" => reseal_arj(what, &mut bytes),
                "wim" => reseal_wim(what, &mut bytes),
                other => panic!("{what}: cannot reseal {other}"),
            },
        }
    }
    bytes
}

fn position(what: &str, length: usize, offset: i64) -> usize {
    let at = if offset < 0 {
        length.checked_sub(offset.unsigned_abs() as usize)
    } else {
        Some(offset as usize)
    };
    at.filter(|&at| at <= length)
        .unwrap_or_else(|| panic!("{what}: offset {offset} is outside {length} bytes"))
}

fn find(haystack: &[u8], needle: &[u8], last: bool) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    let mut windows = haystack.windows(needle.len());
    if last {
        windows.rposition(|window| window == needle)
    } else {
        windows.position(|window| window == needle)
    }
}

/// Every image's metadata gets its SHA-1 again, in the table at the end.
fn reseal_wim(what: &str, bytes: &mut [u8]) {
    use sha1::Digest as _;
    let number = |bytes: &[u8], at: usize, width: usize| -> usize {
        let mut value = [0; 8];
        value[..width].copy_from_slice(&bytes[at..at + width]);
        usize::try_from(u64::from_le_bytes(value)).unwrap()
    };
    let (table, length) = (number(bytes, 56, 8), number(bytes, 48, 7));
    let mut images = 0;
    for record in (table..table + length).step_by(50) {
        let (stored, flags) = (number(bytes, record, 7), bytes[record + 7]);
        if flags & 2 == 0 {
            continue;
        }
        assert_eq!(flags & 4, 0, "{what}: the metadata is compressed");
        let start = number(bytes, record + 8, 8);
        let hash = sha1::Sha1::digest(&bytes[start..start + stored]);
        bytes[record + 30..record + 50].copy_from_slice(&hash);
        images += 1;
    }
    assert!(images > 0, "{what}: no image to reseal");
}

/// Every header of a raw TAR gets its checksum again.
fn reseal_tar(what: &str, bytes: &mut [u8]) {
    let mut at = 0;
    let mut headers = 0;
    while at + 512 <= bytes.len() {
        let block = &mut bytes[at..at + 512];
        if block.iter().all(|&byte| byte == 0) {
            break;
        }
        let size = tar_number(&block[124..136]);
        block[148..156].fill(b' ');
        let sum: u32 = block.iter().map(|&byte| u32::from(byte)).sum();
        let field = format!("{sum:06o}\0 ");
        block[148..156].copy_from_slice(field.as_bytes());
        headers += 1;
        at += 512 + size.div_ceil(512) * 512;
    }
    assert!(headers > 0, "{what}: no TAR header to reseal");
}

/// Recompute the header checksum of each LHA member: the sum of the
/// header's bytes after the first two, at offset 1. Only levels 0 and 1
/// carry one, and a level-1 member's compressed size counts its extended
/// headers, so the next member starts after it.
fn reseal_lha(what: &str, bytes: &mut [u8]) {
    let mut at = 0;
    while at < bytes.len() && bytes[at] != 0 {
        let size = usize::from(bytes[at]);
        let level = bytes[at + 20];
        assert!(
            level <= 1,
            "{what}: cannot reseal an LHA header of level {level}"
        );
        let header = &bytes[at + 2..at + 2 + size];
        bytes[at + 1] = header.iter().fold(0u8, |sum, &byte| sum.wrapping_add(byte));
        let packed = u32::from_le_bytes(bytes[at + 7..at + 11].try_into().unwrap());
        at += size + 2 + packed as usize;
    }
}

/// Recompute the CRC-32 of each ARJ header. It follows the header, whose
/// size is at offset 2; the main header has no data after it.
fn reseal_arj(what: &str, bytes: &mut [u8]) {
    let mut at = 0;
    loop {
        assert_eq!(bytes[at..at + 2], [0x60, 0xea], "{what}: no ARJ header");
        let size = usize::from(u16::from_le_bytes([bytes[at + 2], bytes[at + 3]]));
        if size == 0 {
            return;
        }
        let end = at + 4 + size;
        let header = &bytes[at + 4..end];
        let packed = u32::from_le_bytes(header[12..16].try_into().unwrap());
        let crc = crc32fast::hash(header);
        bytes[end..end + 4].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(bytes[end + 4..end + 6], [0, 0], "{what}: extended header");
        let data = if at == 0 { 0 } else { packed as usize };
        at = end + 6 + data;
    }
}

/// Every TAR member of an `ar` archive gets its checksums again.
fn reseal_deb(what: &str, bytes: &mut [u8]) {
    let mut at = 8;
    while at + 60 <= bytes.len() {
        let field = |range: std::ops::Range<usize>| {
            String::from_utf8_lossy(&bytes[range]).trim().to_owned()
        };
        let name = field(at..at + 16);
        let size: usize = field(at + 48..at + 58)
            .parse()
            .unwrap_or_else(|_| panic!("{what}: no ar member at {at}"));
        let data = at + 60;
        if name.trim_end_matches('/').ends_with(".tar") {
            reseal_tar(what, &mut bytes[data..data + size]);
        }
        at = data + size.next_multiple_of(2);
    }
}

fn tar_number(field: &[u8]) -> usize {
    if field[0] & 0x80 != 0 {
        return field[1..]
            .iter()
            .fold(0_usize, |value, &byte| (value << 8) | usize::from(byte));
    }
    let text: String = field
        .iter()
        .take_while(|&&byte| byte != 0)
        .map(|&byte| char::from(byte))
        .collect();
    usize::from_str_radix(text.trim(), 8).unwrap_or(0)
}

/// The 7z start header's checks: the next header's CRC and its own.
fn reseal_7z(what: &str, bytes: &mut [u8]) {
    assert!(bytes.len() >= 32, "{what}: no 7z start header");
    let number = |range: std::ops::Range<usize>| {
        u64::from_le_bytes(bytes[range].try_into().unwrap()) as usize
    };
    let offset = number(12..20);
    let size = number(20..28);
    let start = 32 + offset;
    assert!(
        start + size <= bytes.len(),
        "{what}: the 7z next header is cut"
    );
    let next = crc32fast::hash(&bytes[start..start + size]);
    bytes[28..32].copy_from_slice(&next.to_le_bytes());
    let own = crc32fast::hash(&bytes[12..32]);
    bytes[8..12].copy_from_slice(&own.to_le_bytes());
}

fn vint(bytes: &[u8], at: &mut usize) -> u64 {
    let mut value = 0_u64;
    for shift in (0..64).step_by(7) {
        let byte = bytes[*at];
        *at += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            break;
        }
    }
    value
}

/// Every RAR 5 header gets its CRC32 again.
fn reseal_rar5(what: &str, bytes: &mut [u8]) {
    const SIGNATURE: &[u8] = b"Rar!\x1a\x07\x01\x00";
    assert!(bytes.starts_with(SIGNATURE), "{what}: not a RAR 5 archive");
    let mut at = SIGNATURE.len();
    let mut headers = 0;
    while at + 6 < bytes.len() {
        let crc_at = at;
        let mut cursor = at + 4;
        let size = vint(bytes, &mut cursor) as usize;
        let body = cursor;
        let end = body + size;
        assert!(end <= bytes.len(), "{what}: a RAR 5 header is cut");
        let kind = vint(bytes, &mut cursor);
        let flags = vint(bytes, &mut cursor);
        if flags & 1 != 0 {
            vint(bytes, &mut cursor);
        }
        let data = if flags & 2 != 0 {
            vint(bytes, &mut cursor) as usize
        } else {
            0
        };
        let crc = crc32fast::hash(&bytes[crc_at + 4..end]);
        bytes[crc_at..crc_at + 4].copy_from_slice(&crc.to_le_bytes());
        headers += 1;
        at = end + data;
        if kind == 5 {
            break;
        }
    }
    assert!(headers > 0, "{what}: no RAR 5 header to reseal");
}
