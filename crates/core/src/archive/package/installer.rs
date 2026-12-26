//! Installer archives are data at a PE boundary. A string in program
//! resources, a file name or an occurrence inside another payload is not
//! evidence of an installer.
mod resources;
use std::fs::File;
use std::time::Instant;

use super::super::program::{pe_header, pe_offset};
use super::super::registry::{ProgramArchive, ProgramSearch};
use super::super::source::read_file_at;
use super::super::{
    ArchiveError, ArchiveLimits, CancellationToken, OpenPhase, OpenProgress, OpenProgressSink,
};
use super::input::Window;
use super::model::Contents;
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
    // The program of an NSIS installer is filled up to a multiple of 512.
    let sector = end.next_multiple_of(512);
    if read(sector, &mut marker)? && marker[4..] == *nsis::MAGIC {
        result.search.archive = ProgramArchive::Contents {
            format: PackageFormat::Nsis.id(),
            start: sector,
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

/// The certificate table of a signed program: where it starts in the file,
/// and its size. The security directory of the PE header gives both.
fn certificate_table(opening: &Opening<'_>) -> Result<Option<(u64, u64)>, ArchiveError> {
    let Some(offset) = pe_offset(&opening.head) else {
        return Ok(None);
    };
    let Some(header) = Window::new(offset, 26, opening.length) else {
        return Ok(None);
    };
    let header = opening.read(header)?;
    if !pe_header(&header) {
        return Ok(None);
    }
    let directory = if u16::from_le_bytes([header[24], header[25]]) == 0x20b {
        112u16
    } else {
        96
    };
    if u16::from_le_bytes([header[20], header[21]]) < directory + 40 {
        return Ok(None);
    }
    // NumberOfRvaAndSizes followed by the first five data directories.
    let Some(fields) = Window::new(offset + 24 + u64::from(directory) - 4, 44, opening.length)
    else {
        return Ok(None);
    };
    let fields = opening.read(fields)?;
    let table = (
        u64::from(u32_at(&fields, 36)),
        u64::from(u32_at(&fields, 40)),
    );
    Ok((u32_at(&fields, 0) >= 5 && table.1 != 0).then_some(table))
}

/// The digital signature that the program of an installer names.
pub(super) enum Signature {
    None,
    /// The size of its certificate table. The certificate is not checked.
    Present(u64),
    /// The program was copied from a signed file, with the place that the
    /// table has there.
    Elsewhere,
}

/// What follows the data of an installer in its file.
pub(super) struct Trailer {
    pub signature: Signature,
    /// Bytes that are neither the certificate table nor the zeros before it.
    pub other: u64,
    /// The table starts at a multiple of eight, where signing puts it.
    aligned: bool,
}

/// What is behind installer data that ends at `end`. A certificate table that
/// cannot be there is an error, unless the program is `copied` from another
/// file.
pub(super) fn trailer(
    opening: &Opening<'_>,
    end: u64,
    copied: bool,
    bad: fn(&str) -> ArchiveError,
) -> Result<Trailer, ArchiveError> {
    let without = |signature| {
        Ok(Trailer {
            signature,
            other: opening.length - end,
            aligned: true,
        })
    };
    let Some((start, size)) = certificate_table(opening)? else {
        return without(Signature::None);
    };
    if copied && (start < end || start + size > opening.length) {
        return without(Signature::Elsewhere);
    }
    if start < end {
        return Err(bad("the certificate table overlaps the installer data"));
    }
    if start + size > opening.length {
        return Err(bad("the certificate table ends outside the file"));
    }
    let mut other = opening.length - start - size;
    let padding = Window::new(end, start - end, start).ok_or_else(|| bad("incorrect length"))?;
    let aligned = end.checked_next_multiple_of(8) == Some(start);
    if !aligned || opening.read(padding)?.iter().any(|byte| *byte != 0) {
        other += padding.length;
    }
    Ok(Trailer {
        signature: Signature::Present(size),
        other,
        aligned,
    })
}

/// The digital signature behind installer data that ends at `end`, where
/// nothing else may follow.
pub(super) fn signature(
    opening: &Opening<'_>,
    end: u64,
    bad: fn(&str) -> ArchiveError,
) -> Result<Signature, ArchiveError> {
    let trailer = trailer(opening, end, false, bad)?;
    if trailer.other > 0 || !trailer.aligned {
        return Err(bad("unexpected trailing data"));
    }
    Ok(trailer.signature)
}

/// What Info and a test say about the signature of an installer.
pub(super) fn describe_signature(contents: &mut Contents, signature: Signature) {
    let size = match signature {
        Signature::Present(size) => size,
        Signature::None => {
            contents.fact("Authenticode signature", "None");
            return;
        }
        Signature::Elsewhere => {
            contents.fact(
                "Authenticode signature",
                "None. The program is a copy of that of a signed installer, and the signature it names is not in this file.",
            );
            return;
        }
    };
    contents.fact(
        "Authenticode signature",
        format!("Present, not checked ({size} bytes after the installer data)"),
    );
    contents.checks.push(
        "The Authenticode signature is present and not checked: neither opening nor testing says who signed the installer."
            .into(),
    );
}
