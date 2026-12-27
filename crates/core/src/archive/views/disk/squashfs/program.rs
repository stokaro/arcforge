//! An image behind a program that mounts it, as in an AppImage. The runtime
//! of an AppImage looks for it where its own ELF file ends.
use super::super::super::objects::Order;
use super::{HEADER, le16, le32, le64};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{ProgramArchive, ProgramSearch};
use crate::archive::source::SourceWindow;
use crate::archive::{ArchiveError, ArchiveLimits, CancellationToken};
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};

/// Some programs align what follows them. The search ends this far behind.
const NEAR: u64 = 64 * 1024;
/// The most headers that a program is read for.
const HEADERS: u64 = 4096;

pub(in crate::archive::views::disk) fn is_program(prefix: &[u8]) -> bool {
    Order::elf(prefix).is_some()
}

pub(in crate::archive::views::disk) fn locate(
    file: &File,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<ProgramSearch, ArchiveError> {
    let length = file.metadata()?.len();
    let window = SourceWindow::whole(length);
    let mut reader = BudgetReader::windowed(file.try_clone()?, window, None, limits, cancel);
    let found = find(&mut reader, length)?;
    Ok(ProgramSearch {
        bytes_read: reader.bytes_read(),
        archive: found.map_or(ProgramArchive::None, |start| ProgramArchive::Volume {
            format: super::super::SQUASHFS,
            start,
        }),
    })
}

/// Up to `len` bytes at `at`, fewer at the end of the file.
fn read(reader: &mut BudgetReader, at: u64, len: u64) -> Result<Vec<u8>, ArchiveError> {
    let mut bytes = Vec::new();
    reader.seek(SeekFrom::Start(at))?;
    reader.by_ref().take(len).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn find(reader: &mut BudgetReader, length: u64) -> Result<Option<u64>, ArchiveError> {
    let Some(end) = end(reader)?.filter(|end| *end < length) else {
        return Ok(None);
    };
    let bytes = read(reader, end, NEAR + HEADER)?;
    let found = bytes
        .windows(HEADER as usize)
        .position(|b| superblock(b, length - end));
    Ok(found.map(|at| end + at as u64))
}

/// Whether an image of at most `room` bytes starts here.
fn superblock(b: &[u8], room: u64) -> bool {
    let page = le32(b, 12);
    b.starts_with(b"hsqs")
        && le16(b, 28) == 4
        && page.is_power_of_two()
        && le16(b, 22) == u64::from(page.ilog2())
        && (HEADER..=room).contains(&le64(b, 40))
}

/// Where the ELF file at the start ends: behind its last segment, section and
/// table.
fn end(reader: &mut BudgetReader) -> Result<Option<u64>, ArchiveError> {
    let head = read(reader, 0, 64)?;
    let Some(order) = Order::elf(&head).filter(|_| head.len() == 64) else {
        return Ok(None);
    };
    let half = |at| order.half(&head, at);
    let mut end = half(order.choose(40, 52));
    for (table, width, count, at, len, sections) in [
        (
            order.address(&head, order.choose(28, 32)),
            half(order.choose(42, 54)),
            half(order.choose(44, 56)),
            order.choose(4, 8),
            order.choose(16, 32),
            false,
        ),
        (
            order.address(&head, order.choose(32, 40)),
            half(order.choose(46, 58)),
            half(order.choose(48, 60)),
            order.choose(16, 24),
            order.choose(20, 32),
            true,
        ),
    ] {
        if count == 0 || width < order.choose(32, 56) as u64 || count > HEADERS {
            continue;
        }
        let rows = read(reader, table, width * count)?;
        end = end.max(table.saturating_add(width * count));
        for row in rows.chunks_exact(width as usize) {
            // The section that only takes memory has no bytes in the file.
            if !sections || order.word(row, 4) != 8 {
                let last = order
                    .address(row, at)
                    .saturating_add(order.address(row, len));
                end = end.max(last);
            }
        }
    }
    Ok(Some(end))
}
