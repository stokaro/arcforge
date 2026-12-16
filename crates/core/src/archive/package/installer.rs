//! Installer archives are data at a PE boundary. A string in program
//! resources, a file name or an occurrence inside another payload is not
//! evidence of an installer.
mod resources;
use std::fs::File;
use std::time::Instant;

use super::super::registry::{ProgramArchive, ProgramSearch};
use super::super::source::read_file_at;
use super::super::views::{pe_header, pe_offset};
use super::super::{
    ArchiveError, ArchiveLimits, CancellationToken, OpenPhase, OpenProgress, OpenProgressSink,
};
use super::input::Window;
use super::opening::Opening;
use super::{PackageFormat, nsis};

pub(super) fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("fixed record field"))
}

#[derive(Default)]
pub(super) struct Located {
    pub search: ProgramSearch,
    pub loader: Option<u64>,
}

pub(super) fn locate(
    file: &File,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<Located, ArchiveError> {
    let length = file.metadata()?.len();
    let mut result = Located::default();
    let deadline = limits.deadline(Instant::now());
    let mut read = |offset: u64, bytes: &mut [u8]| -> Result<bool, ArchiveError> {
        if bytes.len() as u64 > length.saturating_sub(offset) {
            return Ok(false);
        }
        if bytes.len() as u64
            > limits
                .max_read_bytes
                .saturating_sub(result.search.bytes_read)
        {
            return Err(ArchiveError::LimitExceeded("installer header bytes".into()));
        }
        let mut done = 0;
        while done < bytes.len() {
            cancel.check()?;
            if deadline.is_some_and(|end| Instant::now() >= end) {
                return Err(ArchiveError::LimitExceeded(
                    "installer detection time".into(),
                ));
            }
            let n = read_file_at(file, length, offset + done as u64, &mut bytes[done..])?;
            if n == 0 {
                return Err(ArchiveError::SourceChanged);
            }
            done += n;
            result.search.bytes_read += n as u64;
            if result.search.bytes_read >= 1024 * 1024 {
                progress.report(OpenProgress::bytes(
                    OpenPhase::Detecting,
                    result.search.bytes_read,
                    None,
                ));
            }
        }
        Ok(true)
    };
    let mut header = [0; 64];
    if !read(0, &mut header)? {
        return Ok(result);
    }
    let Some(offset) = pe_offset(&header) else {
        return Ok(result);
    };
    // Include SizeOfHeaders, at byte 60 of the optional header.
    let mut image = [0; 88];
    if !read(offset, &mut image)? || !pe_header(&image) {
        return Ok(result);
    }
    let count = u16::from_le_bytes([image[6], image[7]]) as u64;
    let table = offset + 24 + u16::from_le_bytes([image[20], image[21]]) as u64;
    let mut end = u64::from(u32_at(&image, 84));
    if table + 40 * count > end || end > length {
        return Ok(result);
    }
    let directory = resources::directory(&mut read, offset, &image)?;
    let mut resources = None;
    for index in 0..count {
        let mut section = [0; 12];
        if !read(table + 40 * index + 12, &mut section)? {
            return Ok(result);
        }
        let size = u64::from(u32_at(&section, 4));
        if size != 0 {
            end = end.max(u64::from(u32_at(&section, 8)) + size);
            if let Some(found) = directory.and_then(|d| resources::Resources::at(&section, d)) {
                if resources.is_some() {
                    return Ok(result);
                }
                resources = Some(found);
            }
        }
    }
    let mut marker = [0; 20];
    if end.is_multiple_of(512) && read(end, &mut marker)? && marker[4..] == *nsis::MAGIC {
        result.search.archive = ProgramArchive::Contents {
            format: PackageFormat::Nsis.id(),
            start: end,
        };
    } else if let Some(resources) = resources
        && let Some(loader) = resources.offset_table(&mut read)?
    {
        result.search.archive = ProgramArchive::Contents {
            format: PackageFormat::Inno.id(),
            start: end,
        };
        result.loader = Some(loader);
    }
    Ok(result)
}

/// Recognize the envelope only. We do not authenticate the certificate or
/// count arbitrary bytes after an installer as part of the archive.
pub(super) fn certificate_trailer(opening: &Opening<'_>, end: u64) -> Result<bool, ArchiveError> {
    let Some(offset) = pe_offset(&opening.head) else {
        return Ok(false);
    };
    let Some(header) = Window::new(offset, 26, end) else {
        return Ok(false);
    };
    let header = opening.read(header)?;
    if !pe_header(&header) {
        return Ok(false);
    }
    let directory = if u16::from_le_bytes([header[24], header[25]]) == 0x20b {
        112u16
    } else {
        96
    };
    if u16::from_le_bytes([header[20], header[21]]) < directory + 40 {
        return Ok(false);
    }
    // NumberOfRvaAndSizes followed by the first five data directories.
    let Some(fields) = Window::new(offset + 24 + u64::from(directory) - 4, 44, end) else {
        return Ok(false);
    };
    let fields = opening.read(fields)?;
    let start = u64::from(u32_at(&fields, 36));
    let size = u64::from(u32_at(&fields, 40));
    Ok(u32_at(&fields, 0) >= 5
        && end.checked_next_multiple_of(8) == Some(start)
        && size >= 8
        && size.is_multiple_of(8)
        && start + size == opening.length)
}
