//! The container of StuffIt 1.5 to 4.5: a header of 22 bytes, then one record
//! after another. A record is a header of 112 bytes and its two forks. A
//! folder is a record that starts it and one that ends it.
use super::super::super::index::{Index, Span};
use super::super::{MacFile, be16, be32, mac_roman, shown_name};
use super::fork::{Record, crc16};
use super::{Item, Listing, MAX_DEPTH, dates};
use crate::archive::ArchiveError;

const HEADER: u64 = 22;
const RECORD: u64 = 112;
const MAX_NAME: usize = 31;

const STARTS_FOLDER: u8 = 0x20;
const ENDS_FOLDER: u8 = 0x21;
const ENCRYPTED: u8 = 0x80;

/// StuffIt wrote `SIT!`, and other programs had signatures of their own.
pub(super) fn recognizes(prefix: &[u8]) -> bool {
    prefix.len() >= HEADER as usize
        && &prefix[10..14] == b"rLau"
        && match &prefix[..4] {
            b"SIT!" | b"STin" => true,
            [b'S', b'T', b'i', last] => last.is_ascii_digit(),
            [b'S', b'T', first, last] => first.is_ascii_digit() && last.is_ascii_digit(),
            _ => false,
        }
}

pub(super) fn list(
    ix: &mut Index<'_>,
    whole: Span,
    header: &[u8],
    listing: &mut Listing,
) -> Result<(), ArchiveError> {
    let declared = be32(header, 6);
    if declared > whole.len {
        listing.incomplete(format!(
            "The archive is cut off. It should have {declared} bytes and has {}.",
            whole.len
        ));
    } else if declared < HEADER {
        listing.incomplete("The header of the archive has a wrong length.".into());
    }
    let end = declared.min(whole.len);
    // The paths of the folders that are open, each with a slash at its end.
    let mut folders: Vec<String> = Vec::new();
    let mut at = HEADER;
    while end.saturating_sub(at) >= RECORD {
        let record = ix.read(whole.part(at, RECORD)?)?;
        if u64::from(crc16(0, &record[..110])) != be16(&record, 110) {
            // Its sizes say where the next record is.
            listing.incomplete(format!(
                "The header at byte {at} is damaged. ArcForge cannot find what comes after it."
            ));
            return Ok(());
        }
        if record.iter().all(|&byte| byte == 0) {
            if !ix.is_empty_space(whole.part(at, end - at)?)? {
                listing.incomplete(format!(
                    "The header at byte {at} is empty. ArcForge cannot find what comes after it."
                ));
                return Ok(());
            }
            break;
        }
        // The other flags of a method do not change what the record is.
        let kinds = [record[0], record[1]].map(|method| method & !0x90);
        let body = at + RECORD;
        if !kinds.contains(&STARTS_FOLDER) && kinds.contains(&ENDS_FOLDER) {
            if folders.pop().is_none() {
                listing.note("A folder ends that never started.".into());
            }
            at = body;
            continue;
        }
        let folder = kinds.contains(&STARTS_FOLDER);
        if folder && folders.len() == MAX_DEPTH {
            listing.incomplete(format!(
                "Folders are more than {MAX_DEPTH} deep. ArcForge lists nothing from there on."
            ));
            return Ok(());
        }
        let raw_name = record[3..3 + usize::from(record[2]).min(MAX_NAME)].to_vec();
        let mut file = MacFile {
            name: Some(shown_name(mac_roman(&raw_name))),
            raw_name,
            directory: folder,
            ..MacFile::default()
        };
        file.finder_info[8..10].copy_from_slice(&record[74..76]);
        dates(&mut file, be32(&record, 76), be32(&record, 80));
        let parent = folders.last().map_or("", String::as_str);
        if folder {
            // The fields for type and creator hold how its window looked.
            let item = Item {
                at,
                file,
                ..Item::default()
            };
            folders.push(item.publish(ix, whole, parent)?);
            at = body;
            continue;
        }
        file.finder_info[..8].copy_from_slice(&record[66..74]);
        let fork = |index: usize, at: u64| {
            let packed = be32(&record, 92 + 4 * index);
            Record {
                resource: index == 0,
                at,
                packed,
                unpacked: be32(&record, 84 + 4 * index),
                method: record[index] & 0x0f,
                crc: be16(&record, 100 + 2 * index) as u16,
                encrypted: record[index] & ENCRYPTED != 0 && packed > 0,
            }
        };
        let resource = fork(0, body);
        let data = fork(1, body + resource.packed);
        let next = data.at + data.packed;
        let item = Item {
            at,
            file,
            data,
            resource,
            damaged_header: false,
        };
        item.publish(ix, whole, parent)?;
        if next > end {
            listing.incomplete(
                "The last file ends after the archive does. More files may be missing.".into(),
            );
            return Ok(());
        }
        at = next;
    }
    if !folders.is_empty() {
        listing.incomplete("The archive ends inside a folder. Files may be missing.".into());
    }
    Ok(())
}
