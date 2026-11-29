//! File-system metadata outside the ZIP bytes that a save carries to the
//! staged archive before it is published.
//!
//! A replacement keeps the replaced file's group, permission bits and
//! extended attributes. Every save keeps the "downloaded from the internet"
//! mark of its source or target: dropping it would let files extracted later
//! skip Gatekeeper or SmartScreen. Only a destination file system that cannot
//! store the mark at all (FAT or exFAT on Windows, a share without extended
//! attributes on macOS) gets the archive without it, with a warning, as
//! Explorer does when it copies such a file.

use std::fs::File;
use std::io;
use std::path::Path;

/// macOS download quarantine. A save that cannot keep it is refused.
#[cfg(target_os = "macos")]
const QUARANTINE: &[u8] = b"com.apple.quarantine";

/// Windows Mark of the Web, stored as an alternate data stream.
#[cfg(windows)]
const ZONE_IDENTIFIER: &str = ":Zone.Identifier";

/// Attributes the system manages or that this process may not set.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn system_managed(name: &[u8]) -> bool {
    #[cfg(target_os = "macos")]
    let managed: &[&[u8]] = &[
        b"com.apple.provenance",
        b"com.apple.rootless",
        b"com.apple.macl",
    ];
    #[cfg(target_os = "linux")]
    let managed: &[&[u8]] = &[b"security.", b"trusted."];
    managed.iter().any(|prefix| name.starts_with(prefix))
}

/// What could not be carried to the staged archive, for the report.
#[derive(Debug, Default)]
pub(super) struct NotKept {
    /// Extended attributes other than the download mark.
    pub attributes: Vec<String>,
    /// The destination file system cannot store the download mark.
    pub mark: bool,
}

impl NotKept {
    pub(super) fn warnings(&self, attributes_of: &str) -> Vec<String> {
        let mut warnings = Vec::new();
        if !self.attributes.is_empty() {
            warnings.push(format!(
                "these extended attributes of {attributes_of} were not kept: {}",
                self.attributes.join(", ")
            ));
        }
        if self.mark {
            warnings.push(MARK_NOT_KEPT.into());
        }
        warnings
    }
}

pub(super) const MARK_NOT_KEPT: &str = "the destination cannot store the downloaded-from-the-internet mark, so the saved archive has none; files extracted from it will not be checked by Gatekeeper or SmartScreen";

/// Copy the extended attributes and download mark of the file being
/// replaced to the staged archive.
pub(super) fn copy_from_replaced(
    replaced: &File,
    replaced_path: &Path,
    staged: &File,
    staged_path: &Path,
) -> io::Result<NotKept> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let _ = (replaced_path, staged_path);
        copy_extended_attributes(replaced, staged, None)
    }
    #[cfg(windows)]
    {
        let _ = (replaced, staged);
        Ok(NotKept {
            attributes: Vec::new(),
            mark: !copy_zone_identifier(replaced_path, staged_path),
        })
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        let _ = (replaced, replaced_path, staged, staged_path);
        Ok(NotKept::default())
    }
}

/// Carry the source's download mark, when it has one, to an archive written
/// from it. Returns `false` when the destination cannot store the mark.
pub(super) fn copy_download_mark(
    source: &File,
    source_path: &Path,
    staged: &File,
    staged_path: &Path,
) -> io::Result<bool> {
    #[cfg(target_os = "macos")]
    {
        let _ = (source_path, staged_path);
        copy_extended_attributes(source, staged, Some(QUARANTINE)).map(|not_kept| !not_kept.mark)
    }
    #[cfg(windows)]
    {
        let _ = (source, staged);
        Ok(copy_zone_identifier(source_path, staged_path))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (source, source_path, staged, staged_path);
        Ok(true)
    }
}

/// True when the error says the file system cannot store extended
/// attributes at all, rather than that this write failed.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn cannot_store(error: rustix::io::Errno) -> bool {
    error == rustix::io::Errno::NOTSUP || error == rustix::io::Errno::OPNOTSUPP
}

/// Copy extended attributes from `from` to `to`, or only `only` when given.
/// Failing to copy the quarantine attribute is an error unless the file
/// system cannot store it; other failures are returned as names not kept.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn copy_extended_attributes(from: &File, to: &File, only: Option<&[u8]>) -> io::Result<NotKept> {
    let mut not_kept = NotKept::default();
    let names = match only {
        Some(name) => vec![name.to_vec()],
        None => list_attributes(from)?,
    };
    for name in names {
        if name.is_empty() || (only.is_none() && system_managed(&name)) {
            continue;
        }
        let value = match read_attribute(from, &name) {
            Ok(value) => value,
            // Removed since it was listed, or absent when asked for by name.
            Err(error) if error.raw_os_error() == Some(no_attribute()) => continue,
            Err(error) => return Err(error),
        };
        if let Err(error) =
            rustix::fs::fsetxattr(to, &name[..], &value, rustix::fs::XattrFlags::empty())
        {
            #[cfg(target_os = "macos")]
            if name == QUARANTINE {
                if cannot_store(error) {
                    not_kept.mark = true;
                    continue;
                }
                return Err(io::Error::other(format!(
                    "the download quarantine attribute could not be kept: {error}"
                )));
            }
            let _ = error;
            not_kept
                .attributes
                .push(String::from_utf8_lossy(&name).into_owned());
        }
    }
    Ok(not_kept)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn no_attribute() -> i32 {
    #[cfg(target_os = "macos")]
    return rustix::io::Errno::NOATTR.raw_os_error();
    #[cfg(target_os = "linux")]
    return rustix::io::Errno::NODATA.raw_os_error();
}

/// Attribute names, retrying when another process changes the list between
/// the size query and the read.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn list_attributes(file: &File) -> io::Result<Vec<Vec<u8>>> {
    for _ in 0..4 {
        let size = rustix::fs::flistxattr_query(file)?;
        if size == 0 {
            return Ok(Vec::new());
        }
        let mut list = vec![0_u8; size];
        match rustix::fs::flistxattr(file, &mut list[..]) {
            Ok(length) => {
                list.truncate(length);
                return Ok(list
                    .split(|&byte| byte == 0)
                    .filter(|name| !name.is_empty())
                    .map(<[u8]>::to_vec)
                    .collect());
            }
            Err(rustix::io::Errno::RANGE) => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(io::Error::other(
        "the file's extended attributes kept changing while they were read",
    ))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn read_attribute(file: &File, name: &[u8]) -> io::Result<Vec<u8>> {
    for _ in 0..4 {
        let size = rustix::fs::fgetxattr_query(file, name)?;
        if size == 0 {
            return Ok(Vec::new());
        }
        let mut value = vec![0_u8; size];
        match rustix::fs::fgetxattr(file, name, &mut value[..]) {
            Ok(length) => {
                value.truncate(length);
                return Ok(value);
            }
            Err(rustix::io::Errno::RANGE) => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(io::Error::other(
        "an extended attribute kept changing while it was read",
    ))
}

/// Copy the Mark of the Web stream. A source without the stream has no mark
/// to keep. Returns `false` when the stream could not be written: the staged
/// archive was just created by this process, so a failure means its volume
/// (FAT, exFAT, some shares) has no alternate data streams.
#[cfg(windows)]
fn copy_zone_identifier(from: &Path, to: &Path) -> bool {
    let stream = |path: &Path| {
        let mut name = path.as_os_str().to_owned();
        name.push(ZONE_IDENTIFIER);
        std::path::PathBuf::from(name)
    };
    let Ok(mark) = std::fs::read(stream(from)) else {
        return true;
    };
    std::fs::write(stream(to), mark).is_ok()
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;

    #[test]
    fn only_a_file_system_without_attributes_drops_the_mark() {
        assert!(cannot_store(rustix::io::Errno::NOTSUP));
        assert!(cannot_store(rustix::io::Errno::OPNOTSUPP));
        for error in [
            rustix::io::Errno::ACCESS,
            rustix::io::Errno::PERM,
            rustix::io::Errno::NOSPC,
            rustix::io::Errno::IO,
            rustix::io::Errno::TOOBIG,
        ] {
            assert!(!cannot_store(error), "{error}");
        }
    }

    #[test]
    fn warnings_name_what_was_lost() {
        let not_kept = NotKept {
            attributes: vec!["user.a".into()],
            mark: true,
        };
        let warnings = not_kept.warnings("the replaced file");
        assert_eq!(warnings.len(), 2);
        assert!(warnings[0].contains("user.a"));
        assert!(warnings[1].contains("Gatekeeper or SmartScreen"));
    }
}
