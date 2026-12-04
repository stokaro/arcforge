//! Layouts of several files that ArcForge recognizes and does not read
//! (#84): a split ZIP and a RAR recovery volume. Recognizing one gives the
//! refusal its reason instead of "not an archive"; nothing here reads an
//! archive, and nothing here makes one of these files open as another
//! layout.

use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

use super::super::{ArchiveError, UnsupportedLayout};
use super::{ReadSource, SourceCursor, TraversalBudget};

/// The spanning signature that starts the first file of a split ZIP
/// (APPNOTE 8.5.3).
pub(in crate::archive) const SPANNING_SIGNATURE: &[u8; 4] = b"PK\x07\x08";
/// The start of a RAR 5 recovery volume.
const RAR5_RECOVERY_SIGNATURE: &[u8; 8] = b"Rar!\x1aRev";
/// A ZIP end record is in the last 22 bytes plus at most a 64 KiB comment.
pub(in crate::archive) const ZIP_TAIL: u64 = 22 + u16::MAX as u64;

/// The layout of `source`, named `name`, which no format claims: a split
/// ZIP's file or a RAR recovery volume, or `None`. Reads its first bytes
/// and at most its last 64 KiB.
pub(in crate::archive) fn recognize(
    source: &Arc<dyn ReadSource>,
    name: &str,
    budget: &TraversalBudget,
) -> Result<Option<UnsupportedLayout>, ArchiveError> {
    let length = source.len();
    let mut cursor = SourceCursor::new(Arc::clone(source), budget);
    let mut head = vec![0; usize::try_from(length.min(8)).unwrap_or(8)];
    cursor.read_exact(&mut head)?;
    if head == RAR5_RECOVERY_SIGNATURE {
        return Ok(Some(UnsupportedLayout::RarRecoveryVolume));
    }
    let tail_length = length.min(ZIP_TAIL);
    let _memory = budget.reserve_memory(tail_length)?;
    let mut tail = vec![0; usize::try_from(tail_length).unwrap_or(0)];
    cursor.seek(SeekFrom::Start(length - tail_length))?;
    cursor.read_exact(&mut tail)?;
    if split_zip(&head, &tail) {
        return Ok(Some(UnsupportedLayout::SplitZip));
    }
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    if extension.len() >= 3
        && extension.starts_with('z')
        && extension[1..].bytes().all(|byte| byte.is_ascii_digit())
    {
        return Ok(Some(UnsupportedLayout::SplitZip));
    }
    if extension == "rev" && (rar3_trailer(&tail) || rar3_old_style_name(name)) {
        return Ok(Some(UnsupportedLayout::RarRecoveryVolume));
    }
    Ok(None)
}

/// Whether a file that starts with `head` and ends with `tail` is a file
/// of a split ZIP: its end record names another disk, or it starts with
/// the spanning signature and no end record ends it, as a split ZIP's first
/// file does. A file that starts so and ends with an end record naming
/// only its own disk is a ZIP of one file, which 7-Zip opens too.
pub(in crate::archive) fn split_zip(head: &[u8], tail: &[u8]) -> bool {
    match end_record(tail) {
        Some(end) => names_another_disk_at(tail, end),
        None => head.starts_with(SPANNING_SIGNATURE),
    }
}

/// Where the ZIP end record that ends `tail`, the end of a file, starts.
fn end_record(tail: &[u8]) -> Option<usize> {
    tail.len().checked_sub(22).and_then(|last| {
        (0..=last).rev().find(|&at| {
            tail[at..at + 4] == *b"PK\x05\x06"
                && at + 22 + usize::from(u16_at(tail, at + 20)) == tail.len()
        })
    })
}

/// Whether `tail`, the end of a file, ends with a ZIP end record that
/// names a disk other than the first, itself or through its ZIP64
/// locator: the last file of a split ZIP, or its files joined.
#[cfg(test)]
fn names_another_disk(tail: &[u8]) -> bool {
    end_record(tail).is_some_and(|end| names_another_disk_at(tail, end))
}

/// Whether the end record at `end` of `tail` names another disk.
fn names_another_disk_at(tail: &[u8], end: usize) -> bool {
    another_disk(u16_at(tail, end + 4).into())
        || another_disk(u16_at(tail, end + 6).into())
        || (end >= 20
            && tail[end - 20..end - 16] == *b"PK\x06\x07"
            && locator_names_another_disk(&tail[end - 20..end]))
}

/// Whether a disk number of a ZIP end record names a disk other than the
/// file's own. 0 is the file's own disk. 0xFFFF stands for a value in the
/// ZIP64 end record, and in a ZIP64 field it, or 0xFFFFFFFF, is damage:
/// neither makes the file part of a split ZIP.
pub(in crate::archive) fn another_disk(number: u32) -> bool {
    !matches!(number, 0 | 0xFFFF | u32::MAX)
}

/// Whether a ZIP64 end-of-central-directory locator names another disk:
/// as the one with the ZIP64 end record, or with more than one disk in
/// all. A total of 0 disks, which some writers store and Python's zipfile
/// and 7-Zip accept, is one file.
pub(in crate::archive) fn locator_names_another_disk(locator: &[u8]) -> bool {
    let disks = u32_at(locator, 16);
    another_disk(u32_at(locator, 4)) || (disks > 1 && another_disk(disks))
}

/// Whether `tail` ends as a RAR 3 recovery volume does: the count of data
/// volumes less one, of recovery volumes less one, this volume's index and
/// a CRC-32. The CRC covers the whole volume, which is not read; the
/// counts must be ones RAR writes.
fn rar3_trailer(tail: &[u8]) -> bool {
    let Some(trailer) = tail.len().checked_sub(7).map(|at| &tail[at..]) else {
        return false;
    };
    let data = usize::from(trailer[0]) + 1;
    let recovery = usize::from(trailer[1]) + 1;
    let index = usize::from(trailer[2]);
    index < recovery && data + recovery <= 255
}

/// Whether `name` is an old-style RAR 3 recovery volume's,
/// `name_V_R_F.rev`: three numbers from 1 to 255 before the extension.
fn rar3_old_style_name(name: &str) -> bool {
    let Some(stem) = name.rsplit_once('.').map(|(stem, _)| stem) else {
        return false;
    };
    let numbers: Vec<&str> = stem.rsplitn(4, '_').take(3).collect();
    numbers.len() == 3
        && numbers.iter().all(|number| {
            !number.is_empty()
                && number.bytes().all(|byte| byte.is_ascii_digit())
                && number
                    .parse::<u16>()
                    .is_ok_and(|value| (1..=255).contains(&value))
        })
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end_record(this_disk: u16, directory_disk: u16) -> Vec<u8> {
        let mut record = b"PK\x05\x06".to_vec();
        record.extend_from_slice(&this_disk.to_le_bytes());
        record.extend_from_slice(&directory_disk.to_le_bytes());
        record.extend_from_slice(&[0; 14]);
        record
    }

    #[test]
    fn an_end_record_or_zip64_locator_naming_another_disk_is_a_split_zip() {
        assert!(!names_another_disk(&end_record(0, 0)));
        assert!(names_another_disk(&end_record(2, 2)));
        assert!(names_another_disk(&end_record(0, 1)));
        let locator = |disk: u32, disks: u32| {
            let mut bytes = b"PK\x06\x07".to_vec();
            bytes.extend_from_slice(&disk.to_le_bytes());
            bytes.extend_from_slice(&[0; 8]);
            bytes.extend_from_slice(&disks.to_le_bytes());
            bytes.extend_from_slice(&end_record(u16::MAX, u16::MAX));
            bytes
        };
        assert!(!names_another_disk(&locator(0, 1)));
        assert!(!names_another_disk(&locator(0, 0)));
        // Placeholders where a disk number belongs are damage, not disks.
        assert!(!names_another_disk(&locator(u32::MAX, 0xFFFF)));
        assert!(!names_another_disk(&end_record(0xFFFF, 0)));
        assert!(names_another_disk(&locator(0, 3)));
        assert!(names_another_disk(&locator(2, 3)));
        // A comment that does not end the file leaves no end record.
        let mut trailing = end_record(2, 2);
        trailing.push(0);
        assert!(!names_another_disk(&trailing));
        assert!(!names_another_disk(b"PK\x05\x06"));
    }

    #[test]
    fn the_spanning_signature_marks_a_split_zip_only_without_an_end_record_of_one_disk() {
        let marked = |tail: &[u8]| split_zip(SPANNING_SIGNATURE, tail);
        assert!(marked(b"local headers, and no end record"));
        assert!(marked(&end_record(2, 2)));
        assert!(!marked(&end_record(0, 0)));
        assert!(!split_zip(b"PK\x03\x04", b"no end record"));
        assert!(split_zip(b"PK\x03\x04", &end_record(1, 0)));
    }

    #[test]
    fn recovery_volume_names_and_trailers() {
        assert!(rar3_old_style_name("backup_1_2_3.rev"));
        assert!(!rar3_old_style_name("backup_0_2_3.rev"));
        assert!(!rar3_old_style_name("backup_1_2.rev"));
        assert!(!rar3_old_style_name("backup.rev"));
        // Four data volumes, two recovery volumes, the first of them.
        assert!(rar3_trailer(&[0xaa, 3, 1, 0, 1, 2, 3, 4]));
        assert!(!rar3_trailer(&[3, 1, 2, 1, 2, 3, 4]));
        assert!(!rar3_trailer(&[200, 100, 0, 1, 2, 3, 4]));
        assert!(!rar3_trailer(&[1, 2]));
    }
}
