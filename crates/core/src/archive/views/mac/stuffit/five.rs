//! The container of StuffIt 5 to 7. The entries of a folder are linked by
//! their offsets, and a folder counts its entries.
use super::super::super::index::{Index, Span};
use super::super::{MacFile, be16, be32, mac_roman, shown_name};
use super::fork::{Record, crc16};
use super::{Item, Listing, MAX_DEPTH, dates};
use crate::archive::ArchiveError;
use std::collections::BTreeSet;

const BANNER: &[u8] = b"StuffIt (c)1997-";
const BANNER_END: &[u8] = b" Aladdin Systems, Inc., http://www.aladdinsys.com/StuffIt/\r\n";
/// The header of an archive from Windows. One from a Mac has 14 more bytes.
const HEADER: u64 = 100;
const MAC_HEADER: u64 = 114;

const ENTRY: &[u8] = &[0xa5; 4];
/// An entry up to its name.
const FIXED: u64 = 48;
/// What the header of a file adds for its resource fork.
const RESOURCE: u64 = 14;
const NO_ENTRY: u64 = 0xffff_ffff;
/// Some programs store the first offset combined with this value.
const MASK: u64 = 0xa5a5_a5a5;

const FOLDER: u8 = 0x40;
const ENCRYPTED: u8 = 0x20;

pub(super) fn recognizes(prefix: &[u8]) -> bool {
    prefix.len() >= HEADER as usize
        && prefix.starts_with(BANNER)
        && prefix[16..20].iter().all(u8::is_ascii_digit)
        && &prefix[20..80] == BANNER_END
        && prefix[82] == 5
}

/// The checksum of `bytes`, with the two at `field`, where it is stored,
/// taken as zero.
fn matches(bytes: &[u8], field: usize) -> bool {
    let crc = crc16(crc16(0, &bytes[..field]), &[0, 0]);
    u64::from(crc16(crc, &bytes[field + 2..])) == be16(bytes, field)
}

/// StuffIt 5 on Mac OS X writes UTF-8, and older versions Mac OS Roman.
fn text(raw: &[u8]) -> String {
    std::str::from_utf8(raw).map_or_else(|_| mac_roman(raw), str::to_owned)
}

/// An entry that is where a link says.
struct Entry {
    /// The mark at the end of a folder.
    end: bool,
    next: u64,
    first_child: u64,
    children: u64,
    /// The bytes of the archive that only this entry uses.
    extent: u64,
    item: Item,
}

/// The entry at `at`, or `None` when no entry can be there.
fn read(ix: &mut Index<'_>, whole: Span, at: u64) -> Result<Option<Entry>, ArchiveError> {
    let Ok(fixed) = whole.part(at, FIXED) else {
        return Ok(None);
    };
    if at < HEADER {
        return Ok(None);
    }
    let fixed = ix.read(fixed)?;
    let length = be16(&fixed, 6);
    if !fixed.starts_with(ENTRY) || length < FIXED {
        return Ok(None);
    }
    let Ok(rest) = whole.part(at + FIXED, length - FIXED) else {
        return Ok(None);
    };
    let (version, flags) = (fixed[4], fixed[9]);
    let folder = flags & FOLDER != 0;
    let encrypted = !folder && flags & ENCRYPTED != 0;
    let name_length = be16(&fixed, 30);
    // The size of the data of a file, or the first entry of a folder.
    let first = be32(&fixed, 34);
    let mut entry = Entry {
        end: false,
        next: be32(&fixed, 22),
        first_child: 0,
        children: 0,
        extent: length,
        item: Item {
            at,
            ..Item::default()
        },
    };
    if folder && name_length == 0 && first == NO_ENTRY {
        entry.end = true;
        return Ok(Some(entry));
    }
    let key = if encrypted { u64::from(fixed[47]) } else { 0 };
    let Some(room) = (length - FIXED).checked_sub(key + name_length) else {
        return Ok(None);
    };
    let header = [fixed, ix.read(rest)?].concat();
    let name_at = (FIXED + key) as usize;
    let comment_at = name_at + name_length as usize;
    let comment = match room {
        0 => &[][..],
        1..=3 => return Ok(None),
        _ => {
            let length = be16(&header, comment_at) as usize;
            match header.get(comment_at + 4..comment_at + 4 + length) {
                Some(comment) => comment,
                None => return Ok(None),
            }
        }
    };
    let raw_name = header[name_at..comment_at].to_vec();
    let mut file = MacFile {
        name: Some(shown_name(text(&raw_name))),
        raw_name,
        directory: folder,
        ..MacFile::default()
    };
    dates(&mut file, be32(&header, 10), be32(&header, 14));
    if !comment.is_empty() {
        file.detail("Comment", text(comment));
    }

    // The Finder information follows, shorter in archives from Windows.
    let mut body = at + length;
    let block_length = if version == 1 { 36 } else { 32 };
    let Ok(block) = whole.part(body, block_length) else {
        return Ok(None);
    };
    let block = ix.read(block)?;
    body += block_length;
    entry.extent += block_length;
    file.finder_info[8..10].copy_from_slice(&block[12..14]);
    let mut checked = block.clone();
    if folder {
        // The fields for type and creator hold where its window was.
        entry.first_child = first;
        entry.children = be16(&header, 46);
    } else {
        if version != 1 && block[4..7] == [0; 3] && block[8..12] == [0; 4] {
            // Windows has no types. It stores the attributes of the file.
            if block[7] != 0 {
                file.detail("Windows attributes", format!("0x{:02X}", block[7]));
            }
        } else {
            file.finder_info[..8].copy_from_slice(&block[4..12]);
        }
        if block[1] & 1 != 0 {
            let Ok(fork) = whole.part(body, RESOURCE) else {
                return Ok(None);
            };
            let fork = ix.read(fork)?;
            let key = if encrypted { u64::from(fork[13]) } else { 0 };
            body += RESOURCE + key;
            entry.extent += RESOURCE + key;
            entry.item.resource = Record {
                resource: true,
                at: body,
                packed: be32(&fork, 4),
                unpacked: be32(&fork, 0),
                method: fork[12],
                crc: be16(&fork, 8) as u16,
                encrypted,
            };
            checked.extend_from_slice(&fork);
        }
        let resource_length = entry.item.resource.packed;
        entry.item.data = Record {
            resource: false,
            at: body + resource_length,
            packed: be32(&header, 38),
            unpacked: first,
            method: header[46],
            crc: be16(&header, 42) as u16,
            encrypted,
        };
        // A fork that is cut off uses no bytes that another entry could.
        for (at, length) in [
            (body, resource_length),
            (body + resource_length, entry.item.data.packed),
        ] {
            if whole.part(at, length).is_ok() {
                entry.extent += length;
            }
        }
    }
    // It is not known what the second checksum covers with a password.
    entry.item.damaged_header = !matches(&header, 32) || (!encrypted && !matches(&checked, 2));
    entry.item.file = file;
    Ok(Some(entry))
}

/// The first entry, where the header says it is. Archives from a Mac have it
/// at 114 and those from Windows at 100.
fn first_entry(
    ix: &mut Index<'_>,
    whole: Span,
    header: &[u8],
) -> Result<Option<u64>, ArchiveError> {
    let stored = [be32(header, 94), be32(header, 88)];
    let masked = if header[83] & 0x10 == 0 {
        [stored[1] ^ MASK, stored[0] ^ MASK]
    } else {
        stored
    };
    for at in stored.into_iter().chain(masked).chain([MAC_HEADER]) {
        if read(ix, whole, at)?.is_some() {
            return Ok(Some(at));
        }
    }
    Ok(None)
}

/// A folder whose entries are being listed, or the top of the archive.
struct Open {
    /// Its path with a slash at the end, and its name for a message.
    path: String,
    next: u64,
    /// Entries still to come by its count.
    left: u64,
}

pub(super) fn list(
    ix: &mut Index<'_>,
    whole: Span,
    header: &[u8],
    listing: &mut Listing,
) -> Result<(), ArchiveError> {
    let declared = be32(header, 84);
    if declared > whole.len {
        listing.incomplete(format!(
            "The archive is cut off. It should have {declared} bytes and has {}.",
            whole.len
        ));
    }
    if !matches(&header[..HEADER as usize], 98)
        && !header
            .get(..MAC_HEADER as usize)
            .is_some_and(|header| matches(header, 98))
    {
        listing.incomplete("The header of the archive does not match its checksum.".into());
    }
    let count = be16(header, 92);
    if count == 0 {
        return Ok(());
    }
    let Some(first) = first_entry(ix, whole, header)? else {
        listing.incomplete("The first entry of the archive was not found.".into());
        return Ok(());
    };
    // Links can lead anywhere. No entry is listed twice, and all entries
    // together may not use more bytes than there are, so none overlap for
    // long and the list ends.
    let mut seen = BTreeSet::new();
    let mut unused = whole.len - HEADER;
    let mut open = vec![Open {
        path: String::new(),
        next: first,
        left: count,
    }];
    while let Some(folder) = open.last_mut() {
        let at = folder.next;
        let place = if folder.path.is_empty() {
            "the archive".to_owned()
        } else {
            format!("“{}”", folder.path.trim_end_matches('/'))
        };
        let entry = match at {
            0 => None,
            _ if seen.contains(&at) => {
                listing.incomplete(format!(
                    "A link in {place} leads back to byte {at}. Files may be missing."
                ));
                open.pop();
                continue;
            }
            _ => {
                let entry = read(ix, whole, at)?;
                if entry.is_none() {
                    listing.incomplete(format!(
                        "A link in {place} leads to byte {at}, where no entry is. Files may be missing."
                    ));
                    open.pop();
                    continue;
                }
                entry.filter(|entry| !entry.end)
            }
        };
        let Some(entry) = entry else {
            if folder.left > 0 {
                listing.incomplete(format!("{} entries of {place} are missing.", folder.left));
            }
            open.pop();
            continue;
        };
        if folder.left == 0 {
            listing.incomplete(format!(
                "There are more entries in {place} than it counts. They are not listed."
            ));
            open.pop();
            continue;
        }
        let Some(rest) = unused.checked_sub(entry.extent) else {
            listing.incomplete(format!(
                "The entry at byte {at} overlaps another one. Nothing is listed from there on."
            ));
            return Ok(());
        };
        unused = rest;
        ix.retain(size_of::<[u64; 4]>() as u64)?;
        seen.insert(at);
        folder.left -= 1;
        folder.next = entry.next;
        let parent = folder.path.clone();
        let directory = entry.item.file.directory;
        let path = entry.item.publish(ix, whole, &parent)?;
        if !directory {
            continue;
        }
        // The end of an empty folder may be marked where its first entry
        // would be.
        if entry.children == 0 {
            if entry.first_child != 0
                && read(ix, whole, entry.first_child)?.is_some_and(|child| !child.end)
            {
                listing.incomplete(format!(
                    "“{}” counts no entries, but it has some. They are not listed.",
                    path.trim_end_matches('/')
                ));
            }
        } else if open.len() > MAX_DEPTH {
            listing.incomplete(format!(
                "Folders are more than {MAX_DEPTH} deep. ArcForge does not list what is in them."
            ));
        } else {
            open.push(Open {
                path,
                next: entry.first_child,
                left: entry.children,
            });
        }
    }
    Ok(())
}
