//! Can ArcForge keep its own placement and read only what it extracts?
//!
//! The archive is opened from a file handle the caller owns, a member comes
//! back as a `Read`, and the caller copies it in 64 KiB chunks to a file it
//! created itself. A counting handle measures how much of the archive each
//! step reads.

use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rars::{ArchiveReadOptions, ArchiveReader, ArchiveVersion, Builder};
use serde::Serialize;

use crate::source::Noise;
use crate::util::{Result, fresh_dir, sha256_bytes, sha256_file};

struct Counting {
    file: fs::File,
    read: Arc<AtomicU64>,
}

impl Read for Counting {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let read = self.file.read(bytes)?;
        self.read.fetch_add(read as u64, Ordering::Relaxed);
        Ok(read)
    }
}

impl Seek for Counting {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.file.seek(position)
    }
}

#[derive(Serialize)]
pub struct Row {
    pub archive: &'static str,
    pub archive_bytes: u64,
    pub members: usize,
    /// Read while opening and listing.
    pub listing_read: u64,
    /// Read while extracting only the last member.
    pub last_member_read: u64,
    pub last_member_bytes: u64,
    pub bytes_match: bool,
}

pub fn run(out: &Path) -> Result<Vec<Row>> {
    let work = fresh_dir(&out.join("adapter"))?;
    let mut rows = Vec::new();
    // 64 members of 64 KiB, solid and not, then 512 of 128 KiB to see how
    // the listing's reads grow with the archive.
    for (name, solid, count, size) in [
        ("non-solid", false, 64, 64 * 1024),
        ("solid", true, 64, 64 * 1024),
        ("non-solid-64-mib", false, 512, 128 * 1024),
    ] {
        let mut members = Vec::new();
        let mut noise = Noise::new(99);
        for index in 0..count {
            let mut bytes = vec![0; size];
            noise.fill(&mut bytes);
            members.push((format!("file-{index:03}.bin"), bytes));
        }
        let mut builder = Builder::new(ArchiveVersion::Rar50)
            .solid(solid)
            .compression_level(Some(1));
        for (member, bytes) in &members {
            builder.add_bytes(member.clone().into_bytes(), bytes.clone(), None, None)?;
        }
        let path = work.join(format!("{name}.rar"));
        builder.write_to_path(&path, None)?;
        let counter = Arc::new(AtomicU64::new(0));
        let handle = Counting {
            file: fs::File::open(&path)?,
            read: counter.clone(),
        };
        let archive = ArchiveReader::read_reader_with_options(handle, ArchiveReadOptions::new())?;
        let count = archive.members().count();
        let listing_read = counter.load(Ordering::Relaxed);
        // The caller decides where the bytes go: here a file it created.
        let destination = work.join(format!("{name}-last.bin"));
        let mut file = fs::File::create(&destination)?;
        let mut reader = archive.open_member(count - 1, ArchiveReadOptions::new())?;
        let mut buffer = vec![0; 64 * 1024];
        let mut written = 0u64;
        loop {
            let read = reader.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            file.write_all(&buffer[..read])?;
            written += read as u64;
        }
        drop(file);
        let last_member_read = counter.load(Ordering::Relaxed) - listing_read;
        let bytes_match = sha256_file(&destination)? == sha256_bytes(&members[count - 1].1);
        let row = Row {
            archive: name,
            archive_bytes: fs::metadata(&path)?.len(),
            members: count,
            listing_read,
            last_member_read,
            last_member_bytes: written,
            bytes_match,
        };
        println!(
            "{name:<10} archive {} B, listing read {} B, last member read {} B for {} B",
            row.archive_bytes, row.listing_read, row.last_member_read, row.last_member_bytes
        );
        rows.push(row);
    }
    Ok(rows)
}
