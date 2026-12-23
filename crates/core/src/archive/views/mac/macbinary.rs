//! MacBinary: a 128-byte header, then the data fork and the resource fork,
//! each padded to 128 bytes, and an optional comment. Versions II and III
//! have a checksum over the header. Version I has none, so its header must
//! follow every rule of that version and both forks must fit the file.
use super::super::index::{Index, Span};
use super::{Fork, MAX_NAME, MacFile, be16, be32, crc16, local_time, mac_roman, shown_name};
use crate::archive::ArchiveError;

const HEADER: u64 = 128;
/// The version byte that MacBinary III writes; II writes 129.
const VERSION_3: u8 = 130;
/// The most bytes a fork can have on classic Mac OS.
const MAX_FORK: u64 = i32::MAX as u64;

fn padded(length: u64) -> u64 {
    length.div_ceil(HEADER) * HEADER
}

/// The parts of the header that every version shares. macOS writes an empty
/// name for a name outside ASCII, so only the checksum decides about one.
fn plausible(header: &[u8]) -> bool {
    header.len() >= HEADER as usize
        && header[0] == 0
        && header[74] == 0
        && header[1] <= 63
        && be32(header, 83) <= MAX_FORK
        && be32(header, 87) <= MAX_FORK
}

/// Whether `prefix` starts with a header of version II or III.
pub(super) fn checked(prefix: &[u8]) -> bool {
    plausible(prefix)
        && prefix[122] > 128
        && be16(prefix, 124) == u64::from(crc16(0, &prefix[..124]))
}

/// Where the forks of a version I file end, when `prefix` starts with a
/// header that follows all of that version's rules.
pub(super) fn first_version_end(prefix: &[u8]) -> Option<u64> {
    if !plausible(prefix) || prefix[1] == 0 {
        return None;
    }
    let printable = |raw: &[u8]| raw.iter().all(|&b| b >= 0x20 && b != 0x7f);
    let name = &prefix[2..2 + usize::from(prefix[1])];
    let (kind, creator) = (&prefix[65..69], &prefix[69..73]);
    let (data, resource) = (be32(prefix, 83), be32(prefix, 87));
    let follows = printable(name)
        && printable(kind)
        && (creator == [0; 4] || printable(creator))
        && prefix[82] == 0
        && prefix[99..128].iter().all(|&b| b == 0)
        && data + resource > 0;
    follows.then(|| {
        if resource == 0 {
            HEADER + data
        } else {
            HEADER + padded(data) + resource
        }
    })
}

pub(super) fn read(
    ix: &mut Index<'_>,
    whole: Span,
    header: &[u8],
) -> Result<MacFile, ArchiveError> {
    let checked = checked(header);
    if checked && header[123] > VERSION_3 {
        return Err(ArchiveError::Unsupported(format!(
            "This MacBinary file needs a reader for version {} of the format. ArcForge reads versions I to III.",
            header[123]
        )));
    }
    let third = checked && &header[102..106] == b"mBIN";
    let version = match (checked, third) {
        (false, _) => "MacBinary I",
        (true, false) => "MacBinary II",
        (true, true) => "MacBinary III",
    };
    ix.fact("Envelope", version);
    let raw_name = header[2..2 + usize::from(header[1])].to_vec();
    debug_assert!(raw_name.len() as u64 <= MAX_NAME);
    let mut finder_info = [0; 32];
    finder_info[..9].copy_from_slice(&header[65..74]);
    finder_info[10..16].copy_from_slice(&header[75..81]);
    if checked {
        finder_info[9] = header[101];
    }
    if third {
        // The name's script and the extended Finder flags.
        finder_info[24..26].copy_from_slice(&header[106..108]);
    }
    let (data, resource) = (be32(header, 83), be32(header, 87));
    let second_header = if checked { be16(header, 120) } else { 0 };
    let data_at = HEADER + padded(second_header);
    let resource_at = data_at + padded(data);
    let mut file = MacFile {
        name: Some(shown_name(mac_roman(&raw_name))),
        raw_name,
        finder_info,
        data: Some(Fork::stored(whole, data_at, data, "data fork")),
        resource: Some(Fork::stored(whole, resource_at, resource, "resource fork")),
        modified: Some(local_time(be32(header, 95))),
        ..MacFile::default()
    };
    if let (_, Some(created)) = local_time(be32(header, 91)) {
        file.detail("Created", created);
    }
    if header[81] & 1 != 0 {
        file.detail("Protected", "Yes");
    }
    let comment = if checked { be16(header, 99) } else { 0 };
    if comment > 0 {
        match whole.part(resource_at + padded(resource), comment) {
            Ok(span) => {
                let text = mac_roman(&ix.read(span)?);
                file.detail("Comment", text);
            }
            Err(_) => ix
                .warnings
                .push("The file ends before its Finder comment.".into()),
        }
    }
    Ok(file)
}
