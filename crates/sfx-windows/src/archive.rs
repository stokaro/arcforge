//! List, test and extract the archive after the program.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};

use sevenz_rust2::{ArchiveEntry, ArchiveReader, Password};

use crate::names;
use crate::payload::{self, PayloadError, Window};

/// `FILE_ATTRIBUTE_REPARSE_POINT`: a link or another reparse point.
const REPARSE_POINT: u32 = 0x400;
/// 7-Zip's mark that the high 16 bits of the attributes hold a Unix mode.
const UNIX_EXTENSION: u32 = 0x8000;
const UNIX_TYPE: u32 = 0o170_000;
const UNIX_DIRECTORY: u32 = 0o040_000;
const UNIX_FILE: u32 = 0o100_000;

/// Why a run fails, and the program's exit code for it.
#[derive(Debug)]
pub enum Failure {
    /// The command line is wrong, or the program holds no archive. Exit 2.
    Usage(String),
    /// The archive is damaged, or holds something this program does not
    /// extract. Exit 1.
    Archive(String),
    /// The files cannot be written. Exit 3.
    Output(String),
}

impl Failure {
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Archive(_) => 1,
            Self::Usage(_) => 2,
            Self::Output(_) => 3,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Usage(message) | Self::Archive(message) | Self::Output(message) => message,
        }
    }
}

/// What a run did.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Summary {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    /// The new folder an extraction created.
    pub folder: Option<PathBuf>,
}

/// The archive of a self-extracting program, every entry checked.
pub struct Archive<R: Read + Seek> {
    reader: ArchiveReader<Window<R>>,
}

fn archive_error(error: impl std::fmt::Display) -> Failure {
    Failure::Archive(format!("the archive cannot be read: {error}"))
}

/// Why `entry` is not a regular file or folder this program writes.
fn refusal(entry: &ArchiveEntry) -> Option<String> {
    let name = &entry.name;
    if entry.is_anti_item {
        return Some(format!(
            "'{name}' marks a file for deletion, which this program does not do"
        ));
    }
    if entry.has_windows_attributes {
        let attributes = entry.windows_attributes;
        let unix = attributes & UNIX_EXTENSION != 0;
        let mode = (attributes >> 16) & UNIX_TYPE;
        if attributes & REPARSE_POINT != 0
            || (unix && mode != 0 && mode != UNIX_DIRECTORY && mode != UNIX_FILE)
        {
            return Some(format!(
                "'{name}' is a link or a special file; this program extracts only files and folders"
            ));
        }
    }
    if entry.is_directory && entry.has_stream {
        return Some(format!("'{name}' is a folder with data"));
    }
    if entry.has_stream && entry.size > 0 && !entry.has_crc {
        return Some(format!("'{name}' has no checksum to verify"));
    }
    None
}

impl<R: Read + Seek> Archive<R> {
    /// Find the archive after the program in `file` and check every entry
    /// before anything is written: each must be a file or a folder with a
    /// name Windows creates as it is, and no two may name one file.
    pub fn open(mut file: R) -> Result<Self, Failure> {
        let found = payload::locate(&mut file).map_err(|error| match error {
            PayloadError::NoArchive => Failure::Usage(
                "this program holds no archive; ArcForge adds one when it creates a self-extracting archive"
                    .into(),
            ),
            other => Failure::Archive(other.to_string()),
        })?;
        let window = Window::new(file, found.start, found.len).map_err(archive_error)?;
        let reader = ArchiveReader::new(window, Password::empty()).map_err(archive_error)?;
        let mut names = HashSet::new();
        let mut files = HashSet::new();
        for entry in &reader.archive().files {
            if let Some(reason) = refusal(entry) {
                return Err(Failure::Archive(reason));
            }
            let parts = names::components(&entry.name).map_err(|error| {
                Failure::Archive(format!("the name '{}' is refused: {error}", entry.name))
            })?;
            let key = names::folded(&parts);
            if !names.insert(key.clone()) {
                return Err(Failure::Archive(format!(
                    "two entries are named '{}'",
                    entry.name
                )));
            }
            if !entry.is_directory {
                files.insert(key);
            }
        }
        // A file cannot be the folder of another entry, wherever it is
        // listed.
        for entry in &reader.archive().files {
            let parts = names::components(&entry.name).expect("checked above");
            for depth in 1..parts.len() {
                if files.contains(&names::folded(&parts[..depth])) {
                    return Err(Failure::Archive(format!(
                        "'{}' is inside a file",
                        entry.name
                    )));
                }
            }
        }
        Ok(Self { reader })
    }

    /// The archive's entries, in its order.
    pub fn entries(&self) -> &[ArchiveEntry] {
        &self.reader.archive().files
    }

    /// Write the list of entries to `out`.
    pub fn list(&self, out: &mut dyn Write) -> Result<Summary, Failure> {
        let mut summary = Summary::default();
        let write = |error: io::Error| Failure::Output(error.to_string());
        for entry in self.entries() {
            let name = names::components(&entry.name)
                .expect("checked when opened")
                .join("\\");
            if entry.is_directory {
                summary.folders += 1;
                writeln!(out, "{:>15}  {name}\\", "folder").map_err(write)?;
            } else {
                summary.files += 1;
                summary.bytes += entry.size;
                writeln!(out, "{:>15}  {name}", grouped(entry.size)).map_err(write)?;
            }
        }
        Ok(summary)
    }

    /// Decode every file and check its size and checksum, writing nothing.
    pub fn test(&mut self) -> Result<Summary, Failure> {
        let mut summary = Summary::default();
        let mut failure = None;
        let result = self.reader.for_each_entries(|entry, data| {
            if entry.is_directory {
                summary.folders += 1;
                return Ok(true);
            }
            match copy_checked(entry, data, &mut io::sink()) {
                Ok(count) => {
                    summary.files += 1;
                    summary.bytes += count;
                    Ok(true)
                }
                Err(error) => Err(stop(&mut failure, error)),
            }
        });
        finish(result, failure)?;
        Ok(summary)
    }

    /// Extract every entry into a new folder named `stem` inside `parent`,
    /// or the next free name after it, such as "stem (2)". Each file is
    /// created anew and checked as it is written; a file that fails its
    /// check is removed, and the extraction stops there.
    pub fn extract(&mut self, parent: &Path, stem: &str) -> Result<Summary, Failure> {
        fs::create_dir_all(parent).map_err(|error| {
            Failure::Output(format!(
                "the folder {} cannot be created: {error}",
                parent.display()
            ))
        })?;
        let folder = new_folder(parent, stem)?;
        let mut summary = Summary {
            folder: Some(folder.clone()),
            ..Summary::default()
        };
        let mut failure = None;
        let result = self.reader.for_each_entries(|entry, data| {
            let parts = names::components(&entry.name).expect("checked when opened");
            let path: PathBuf = parts
                .iter()
                .fold(folder.clone(), |path, part| path.join(part));
            match write_entry(entry, data, &path) {
                Ok(count) => {
                    if entry.is_directory {
                        summary.folders += 1;
                    } else {
                        summary.files += 1;
                        summary.bytes += count;
                    }
                    Ok(true)
                }
                Err(error) => Err(stop(&mut failure, error)),
            }
        });
        finish(result, failure)?;
        Ok(summary)
    }
}

/// Keep `failure` for the run's result, and stop the archive's iteration.
fn stop(kept: &mut Option<Failure>, failure: Failure) -> sevenz_rust2::Error {
    *kept = Some(failure);
    sevenz_rust2::Error::Other("stopped".into())
}

fn finish(result: Result<(), sevenz_rust2::Error>, kept: Option<Failure>) -> Result<(), Failure> {
    match (result, kept) {
        (_, Some(failure)) => Err(failure),
        (Err(error), None) => Err(archive_error(error)),
        (Ok(()), None) => Ok(()),
    }
}

/// Write `entry` at `path`: a folder, or a new file with `data`. A file
/// that cannot be written whole and checked is removed.
fn write_entry(entry: &ArchiveEntry, data: &mut dyn Read, path: &Path) -> Result<u64, Failure> {
    let output = |error: io::Error| {
        Failure::Output(format!("{} cannot be written: {error}", path.display()))
    };
    if entry.is_directory {
        fs::create_dir_all(path).map_err(output)?;
        return Ok(0);
    }
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(output)?;
    }
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(output)?;
    let written = copy_checked(entry, data, &mut file).and_then(|count| {
        file.sync_all().map_err(output)?;
        Ok(count)
    });
    match written {
        Ok(count) => {
            if entry.has_last_modified_date {
                // The time is a convenience; the data is what is checked.
                let _ = file.set_modified(entry.last_modified_date.into());
            }
            Ok(count)
        }
        Err(failure) => {
            drop(file);
            let _ = fs::remove_file(path);
            Err(failure)
        }
    }
}

/// Copy `entry`'s `data` to `out`, and check that its size and checksum are
/// the ones the archive records.
fn copy_checked(
    entry: &ArchiveEntry,
    data: &mut dyn Read,
    out: &mut dyn Write,
) -> Result<u64, Failure> {
    let name = &entry.name;
    let mut hasher = crc32fast::Hasher::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut count = 0_u64;
    loop {
        let read = match data.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                return Err(Failure::Archive(format!("'{name}' is damaged: {error}")));
            }
        };
        hasher.update(&buffer[..read]);
        out.write_all(&buffer[..read])
            .map_err(|error| Failure::Output(format!("'{name}' cannot be written: {error}")))?;
        count += read as u64;
    }
    if count != entry.size {
        return Err(Failure::Archive(format!(
            "'{name}' decodes to {count} bytes instead of {}",
            entry.size
        )));
    }
    if entry.has_crc && hasher.finalize() != entry.crc as u32 {
        return Err(Failure::Archive(format!("'{name}' fails its checksum")));
    }
    Ok(count)
}

/// Create the folder `stem` in `parent`, or the first free one of
/// "stem (2)" to "stem (99)". An existing folder is never used.
fn new_folder(parent: &Path, stem: &str) -> Result<PathBuf, Failure> {
    for number in 1..=99 {
        let name = if number == 1 {
            stem.to_owned()
        } else {
            format!("{stem} ({number})")
        };
        let path = parent.join(name);
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => {
                return Err(Failure::Output(format!(
                    "{} cannot be created: {error}",
                    path.display()
                )));
            }
        }
    }
    Err(Failure::Output(format!(
        "\"{stem}\" and the names up to \"{stem} (99)\" are all taken in {}",
        parent.display()
    )))
}

/// The name of the folder an extraction creates for a program named
/// `stem`: the stem itself when Windows can name a folder so.
pub fn folder_name(stem: &str) -> &str {
    match names::components(stem) {
        Ok(parts) if parts.len() == 1 => stem,
        _ => "Extracted files",
    }
}

/// `value` with its digits in groups of three.
pub fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}
