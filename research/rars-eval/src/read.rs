//! Reading a case with rars the way an ArcForge adapter would: the archive is
//! opened from a handle the caller owns, and each member is streamed through
//! a `Read` the caller copies from.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::rc::Rc;

use rars::{ArchiveReadOptions, ArchiveReader};
use sha2::{Digest, Sha256};

use crate::Outcome;
use crate::corpus::Case;
use crate::util::{Entry, hex, sha256_reader};

pub fn describe(error: &rars::Error) -> String {
    format!("{:?}: {error}", error.kind())
}

/// The member path below an output directory, with `/` separators.
pub fn member_path(name: &[u8]) -> Result<String, rars::Error> {
    let path = rars::entry_relative_path(name)?;
    Ok(path
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/"))
}

pub fn rars_outcome(case: &Case) -> Outcome {
    rars_read(&case.paths(), case.password.as_deref().map(str::as_bytes))
}

/// Read a single archive or a volume set given in order.
pub fn rars_read(paths: &[std::path::PathBuf], password: Option<&[u8]>) -> Outcome {
    let mut entries = BTreeMap::new();
    let result = if paths.len() == 1 {
        read_single(&paths[0], password, &mut entries)
    } else {
        read_volumes(paths, password, &mut entries)
    };
    add_parents(&mut entries);
    Outcome {
        ok: result.is_ok(),
        error: result.err().map(|error| describe(&error)),
        entries,
    }
}

/// A link member as rars reports it.
enum Link {
    /// Unix or Windows symbolic link, or junction: compared by target.
    Symbolic(String),
    /// Hard link or file copy: extraction gives the target's bytes.
    Copy(String),
}

fn link_entry(kind: u64, target: &[u8]) -> Result<Link, rars::Error> {
    let text = String::from_utf8_lossy(target).replace('\\', "/");
    Ok(match kind {
        4 | 5 => Link::Copy(member_path(target)?),
        _ => Link::Symbolic(text),
    })
}

/// Hard links and file copies become the bytes of their targets, as an
/// extraction leaves them on disk.
fn resolve(entries: &mut BTreeMap<String, Entry>, links: Vec<(String, Link)>) {
    for (name, link) in links {
        let entry = match link {
            Link::Symbolic(target) => Entry::Link { target },
            Link::Copy(target) => match entries.get(&target) {
                Some(entry) => entry.clone(),
                None => continue,
            },
        };
        entries.insert(name, entry);
    }
}

fn read_single(
    path: &Path,
    password: Option<&[u8]>,
    entries: &mut BTreeMap<String, Entry>,
) -> Result<(), rars::Error> {
    let options = || ArchiveReadOptions::with_optional_password(password);
    let file = fs::File::open(path)?;
    let archive = ArchiveReader::read_reader_with_options(file, options())?;
    let members: Vec<rars::ArchiveMember> = archive.members().collect();
    let mut first_error = None;
    let mut links = Vec::new();
    for (index, member) in members.iter().enumerate() {
        let name = member.decoded_name(None)?;
        let name = member_path(&name)?;
        let entry = if member.meta.is_directory {
            Ok(Entry::Dir)
        } else if let Some(redirection) = member.supported_redirection() {
            links.push((
                name,
                link_entry(redirection.redirection_type, &redirection.target_name)?,
            ));
            continue;
        } else if member.is_legacy_unix_symlink() {
            archive
                .legacy_symlink_target_at(index, password)
                .map(|target| Entry::Link {
                    target: String::from_utf8_lossy(&target.unwrap_or_default()).into_owned(),
                })
        } else if member.meta.is_redirection {
            // A redirection kind rars does not support.
            first_error.get_or_insert(rars::Error::InvalidHeader("unsupported redirection"));
            continue;
        } else {
            archive
                .open_member(index, options())
                .and_then(|mut reader| sha256_reader(&mut reader).map_err(rars::Error::from))
                .map(|(size, sha256)| Entry::File { size, sha256 })
        };
        match entry {
            Ok(entry) => {
                entries.insert(name, entry);
            }
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    resolve(entries, links);
    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// A volume set goes through the callback API, which is what rars offers
/// for members that continue across volumes.
fn read_volumes(
    paths: &[std::path::PathBuf],
    password: Option<&[u8]>,
    entries: &mut BTreeMap<String, Entry>,
) -> Result<(), rars::Error> {
    let options = || ArchiveReadOptions::with_optional_password(password);
    let archives = paths
        .iter()
        .map(|path| ArchiveReader::read_path_with_options(path, options()))
        .collect::<Result<Vec<_>, _>>()?;
    let found: Rc<RefCell<BTreeMap<String, Entry>>> = Rc::default();
    let links: RefCell<Vec<(String, Link)>> = RefCell::default();
    let result = rars::extract_volumes_with_links(
        &archives,
        options(),
        |meta| {
            let name = member_path(&meta.name)?;
            if meta.is_directory {
                found.borrow_mut().insert(name, Entry::Dir);
                return Ok(Box::new(io::sink()));
            }
            Ok(Box::new(HashingWriter {
                name,
                hasher: Sha256::new(),
                size: 0,
                found: found.clone(),
            }))
        },
        |meta, link| {
            let name = member_path(&meta.name)?;
            let kind = match link {
                rars::ExtractedLink::HardLink { .. } => 4,
                rars::ExtractedLink::FileCopy { .. } => 5,
                _ => 1,
            };
            links
                .borrow_mut()
                .push((name, link_entry(kind, link.target())?));
            Ok(())
        },
    );
    entries.extend(found.take());
    resolve(entries, links.take());
    result
}

/// Records a file once rars flushes it, which it does only after the
/// member's checksum passed.
struct HashingWriter {
    name: String,
    hasher: Sha256,
    size: u64,
    found: Rc<RefCell<BTreeMap<String, Entry>>>,
}

impl Write for HashingWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.hasher.update(bytes);
        self.size += bytes.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.found.borrow_mut().insert(
            self.name.clone(),
            Entry::File {
                size: self.size,
                sha256: hex(&self.hasher.clone().finalize()),
            },
        );
        Ok(())
    }
}

/// Extraction creates the parent directories of every member, listed or
/// not; the comparison does the same.
pub fn add_parents(entries: &mut BTreeMap<String, Entry>) {
    let names: Vec<String> = entries.keys().cloned().collect();
    for name in names {
        let mut parent = name.as_str();
        while let Some((head, _)) = parent.rsplit_once('/') {
            entries.entry(head.to_string()).or_insert(Entry::Dir);
            parent = head;
        }
    }
}
