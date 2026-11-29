//! File-system metadata outside the ZIP bytes that a save carries to the
//! staged archive before it is published.
//!
//! A replacement keeps the replaced file's group, permission bits and
//! extended attributes. Every save keeps the "downloaded from the internet"
//! mark of its source or target: dropping it would let files extracted later
//! skip Gatekeeper or SmartScreen.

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

/// The outcome of carrying metadata: names that could not be kept, for the
/// report. A mark-of-the-web failure is an error instead.
pub(super) type NotKept = Vec<String>;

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
        copy_zone_identifier(replaced_path, staged_path)?;
        Ok(Vec::new())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        let _ = (replaced, replaced_path, staged, staged_path);
        Ok(Vec::new())
    }
}

/// Keep only the source's download mark on a new file written from it.
pub(super) fn copy_download_mark(
    source: &File,
    source_path: &Path,
    staged: &File,
    staged_path: &Path,
) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let _ = (source_path, staged_path);
        copy_extended_attributes(source, staged, Some(QUARANTINE)).map(drop)
    }
    #[cfg(windows)]
    {
        let _ = (source, staged);
        copy_zone_identifier(source_path, staged_path)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (source, source_path, staged, staged_path);
        Ok(())
    }
}

/// Copy extended attributes from `from` to `to`, or only `only` when given.
/// Failing to copy the quarantine attribute is an error; other failures are
/// returned as names that were not kept.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn copy_extended_attributes(from: &File, to: &File, only: Option<&[u8]>) -> io::Result<NotKept> {
    let mut not_kept = Vec::new();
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
                return Err(io::Error::other(format!(
                    "the download quarantine attribute could not be kept: {error}"
                )));
            }
            let _ = error;
            not_kept.push(String::from_utf8_lossy(&name).into_owned());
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

/// Copy the Mark of the Web stream. A volume without alternate streams has
/// no mark to keep.
#[cfg(windows)]
fn copy_zone_identifier(from: &Path, to: &Path) -> io::Result<()> {
    let stream = |path: &Path| {
        let mut name = path.as_os_str().to_owned();
        name.push(ZONE_IDENTIFIER);
        std::path::PathBuf::from(name)
    };
    let Ok(mark) = std::fs::read(stream(from)) else {
        return Ok(());
    };
    std::fs::write(stream(to), mark).map_err(|error| {
        io::Error::other(format!(
            "the downloaded-file mark (Zone.Identifier) could not be kept: {error}"
        ))
    })
}
