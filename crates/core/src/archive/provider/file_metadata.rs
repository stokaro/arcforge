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

use super::super::{RewriteAttribute, RewriteAttributeAction, RewriteDownloadMark};

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
const MAX_REVIEW_ATTRIBUTE_BYTES: usize = 64 * 1024;

/// Inventory only what can be observed on the file being copied or replaced.
/// A destination's ability to carry attributes is verified on its stage.
pub(super) fn review_attributes(file: &File, replacing: bool) -> Option<Vec<RewriteAttribute>> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let mut names = list_attributes_bounded(file, MAX_REVIEW_ATTRIBUTE_BYTES).ok()?;
        names.sort_unstable();
        Some(
            names
                .into_iter()
                .filter(|name| {
                    #[cfg(target_os = "macos")]
                    return name != QUARANTINE;
                    #[cfg(not(target_os = "macos"))]
                    {
                        let _ = name;
                        true
                    }
                })
                .map(|name| RewriteAttribute {
                    action: if system_managed(&name) {
                        RewriteAttributeAction::SystemManaged
                    } else if replacing {
                        RewriteAttributeAction::PreserveIfSupported
                    } else {
                        RewriteAttributeAction::LeaveOnSource
                    },
                    name: String::from_utf8_lossy(&name).into_owned(),
                    raw_name_hex: std::str::from_utf8(&name)
                        .is_err()
                        .then(|| super::hex(&name)),
                })
                .collect(),
        )
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (file, replacing, RewriteAttributeAction::LeaveOnSource);
        None
    }
}

pub(super) fn review_download_mark(
    source: (&File, &Path),
    replaced: Option<(&File, &Path)>,
    replaces_source: bool,
) -> RewriteDownloadMark {
    if !replaces_source {
        match download_mark_present(source) {
            Some(true) => return RewriteDownloadMark::CarryFromSource,
            None => return RewriteDownloadMark::Unverified,
            Some(false) => {}
        }
    }
    match replaced.map_or(Some(false), download_mark_present) {
        Some(true) => RewriteDownloadMark::CarryFromReplacedFile,
        Some(false) => RewriteDownloadMark::NotPresent,
        None => RewriteDownloadMark::Unverified,
    }
}

fn download_mark_present(file: (&File, &Path)) -> Option<bool> {
    #[cfg(target_os = "macos")]
    {
        match rustix::fs::fgetxattr_query(file.0, QUARANTINE) {
            Ok(_) => Some(true),
            Err(error) if error.raw_os_error() == no_attribute() || cannot_store(error) => {
                Some(false)
            }
            Err(_) => None,
        }
    }
    #[cfg(windows)]
    {
        match windows_mark(file.1) {
            WindowsMark::Present(_) => Some(true),
            WindowsMark::Absent => Some(false),
            WindowsMark::Unverified => None,
        }
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = file;
        Some(false)
    }
}

#[derive(Eq, PartialEq, serde::Serialize)]
pub(in crate::archive) struct RewriteFileStamp {
    #[cfg(unix)]
    change_time: (i64, i64),
    #[cfg(unix)]
    owner_and_mode: (u32, u32, u32),
    #[cfg(windows)]
    attributes: u32,
    #[cfg(windows)]
    change_time: i64,
    #[cfg(windows)]
    mark: WindowsMark,
}

impl RewriteFileStamp {
    pub(in crate::archive) fn read(file: &File, path: &Path) -> io::Result<Self> {
        let metadata = file.metadata()?;
        let _ = (path, &metadata);
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        #[cfg(windows)]
        use std::os::windows::fs::MetadataExt;
        Ok(Self {
            #[cfg(unix)]
            change_time: (metadata.ctime(), metadata.ctime_nsec()),
            #[cfg(unix)]
            owner_and_mode: (metadata.uid(), metadata.gid(), metadata.mode()),
            #[cfg(windows)]
            attributes: metadata.file_attributes(),
            #[cfg(windows)]
            change_time: arcforge_platform_fs::file_change_time(file)?,
            #[cfg(windows)]
            mark: windows_mark(path),
        })
    }

    #[cfg(unix)]
    pub(super) fn matches_owner_and_mode(&self, uid: u32, gid: u32, mode: u32) -> bool {
        self.owner_and_mode == (uid, gid, mode)
    }
}

#[cfg(windows)]
#[derive(Eq, PartialEq, serde::Serialize)]
enum WindowsMark {
    Present([u8; 32]),
    Absent,
    Unverified,
}

#[cfg(windows)]
fn windows_mark(path: &Path) -> WindowsMark {
    use sha2::{Digest, Sha256};

    match read_zone_identifier(path) {
        Ok(Some(bytes)) => WindowsMark::Present(Sha256::digest(bytes).into()),
        Ok(None) => WindowsMark::Absent,
        Err(_) => WindowsMark::Unverified,
    }
}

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

/// The "downloaded from the internet" mark of a source archive, carried to
/// what extraction creates from it.
///
/// On macOS it is the `com.apple.quarantine` attribute, set on every created
/// file and folder, as Archive Utility does. On Windows it is the
/// `Zone.Identifier` stream, set on created files, as Explorer does. Other
/// systems have no such mark, so no value exists there.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DownloadMark {
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    value: Vec<u8>,
}

impl DownloadMark {
    /// Read the mark of the open source archive. A file system without
    /// extended attributes or streams has no mark to read.
    pub(in crate::archive) fn read(source: &File, source_path: &Path) -> io::Result<Option<Self>> {
        #[cfg(target_os = "macos")]
        {
            let _ = source_path;
            match read_attribute(source, QUARANTINE) {
                Ok(value) => Ok(Some(Self { value })),
                Err(error)
                    if error.raw_os_error() == Some(no_attribute())
                        || error.raw_os_error().is_some_and(|code| {
                            cannot_store(rustix::io::Errno::from_raw_os_error(code))
                        }) =>
                {
                    Ok(None)
                }
                Err(error) => Err(error),
            }
        }
        #[cfg(windows)]
        {
            let _ = source;
            Ok(read_zone_identifier(source_path)?.map(|value| Self { value }))
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            let _ = (source, source_path);
            Ok(None)
        }
    }

    /// Mark a file that extraction just created, before its contents are
    /// written. `relative` is its path below `root`, with `/` between
    /// components, or `None` when it is outside the destination. Returns
    /// `false` when the mark cannot be stored.
    pub(in crate::archive) fn set_on_file(
        &self,
        file: &cap_std::fs::File,
        root: &Path,
        relative: Option<&str>,
    ) -> io::Result<bool> {
        #[cfg(target_os = "macos")]
        {
            let _ = (root, relative);
            self.set_attribute(file)
        }
        #[cfg(windows)]
        {
            // A Windows stage is always in the destination folder.
            let Some(relative) = relative else {
                return Ok(false);
            };
            // The file was just created by this process, so a failure means
            // the volume (FAT, exFAT, some shares) has no streams.
            let path = relative
                .split('/')
                .fold(root.to_path_buf(), |path, part| path.join(part));
            // The stream is written through the path, which can pass existing
            // folders when extracting into one. Check that the path still
            // names the file this job created, so a folder swapped for a
            // junction cannot send the write outside the destination. A swap
            // between this check and the write is not detected.
            let ours = same_file::Handle::from_file(file.try_clone()?.into_std())?;
            if same_file::Handle::from_path(&path)? != ours {
                return Err(io::Error::other(
                    crate::archive::ArchiveError::DestinationChanged,
                ));
            }
            Ok(std::fs::write(zone_identifier(&path), &self.value).is_ok())
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            let _ = (file, root, relative);
            Ok(true)
        }
    }

    /// Mark an export's owned stage before saving its payload. The directory
    /// and file handles stay open for the entire export.
    pub(in crate::archive) fn set_on_export_stage(
        &self,
        _file: &cap_std::fs::File,
        _directory: &cap_std::fs::Dir,
        _leaf: &str,
    ) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        if !self.set_attribute(_file)? {
            return Err(io::Error::other(
                "the destination cannot store the download quarantine attribute",
            ));
        }
        #[cfg(windows)]
        {
            use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
            use cap_std::fs::OpenOptions;
            use std::io::Write;
            let mut options = OpenOptions::new();
            options
                .write(true)
                .create_new(true)
                .follow(FollowSymlinks::No);
            // Sharing applies per stream. The default sharing includes delete,
            // which is required by the live handle to the unnamed stream.
            let mut mark = _directory
                .open_with(format!("{_leaf}:Zone.Identifier"), &options)
                .map_err(|error| {
                    io::Error::other(format!(
                        "could not create the staged download mark: {error}"
                    ))
                })?;
            mark.write_all(&self.value)?;
            crate::durable::sync_all(&mark)?;
        }
        Ok(())
    }

    /// Apply a mark to the held host placeholder without replacing its own mark.
    #[cfg(target_os = "macos")]
    pub(in crate::archive) fn commit_to_host_temporary(
        &self,
        file: &cap_std::fs::File,
    ) -> io::Result<()> {
        match rustix::fs::fsetxattr(
            file,
            QUARANTINE,
            &self.value,
            rustix::fs::XattrFlags::CREATE,
        ) {
            Ok(()) => Ok(()),
            Err(rustix::io::Errno::EXIST) => {
                if read_attribute(&file.try_clone()?.into_std(), QUARANTINE)? == self.value {
                    Ok(())
                } else {
                    Err(io::Error::other(
                        "the MC placeholder already has a different download mark",
                    ))
                }
            }
            Err(error) => Err(io::Error::other(format!(
                "could not keep the MC download mark: {error}"
            ))),
        }
    }

    /// Mark a folder that extraction just created. Only macOS marks folders.
    pub(in crate::archive) fn set_on_directory(
        &self,
        directory: &cap_std::fs::Dir,
    ) -> io::Result<bool> {
        #[cfg(target_os = "macos")]
        {
            self.set_attribute(directory)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = directory;
            Ok(true)
        }
    }

    #[cfg(target_os = "macos")]
    fn set_attribute(&self, target: impl rustix::fd::AsFd) -> io::Result<bool> {
        match rustix::fs::fsetxattr(
            target,
            QUARANTINE,
            &self.value,
            rustix::fs::XattrFlags::empty(),
        ) {
            Ok(()) => Ok(true),
            Err(error) if cannot_store(error) => Ok(false),
            Err(error) => Err(io::Error::other(format!(
                "the download quarantine attribute could not be set: {error}"
            ))),
        }
    }
}

/// The extraction report's warning when the destination cannot store the mark.
pub(in crate::archive) const EXTRACTED_MARK_NOT_KEPT: &str = "the destination cannot store the downloaded-from-the-internet mark, so the extracted files have none; Gatekeeper or SmartScreen will not check them";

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
            mark: !copy_zone_identifier(replaced_path, staged_path)?,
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
        copy_zone_identifier(source_path, staged_path)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (source, source_path, staged, staged_path);
        Ok(true)
    }
}

/// Give a published copy of a staged file the staged file's extended
/// attributes, such as its download mark, which a hard link or a rename
/// keeps with the file. The same file system already stored them for the
/// staged file, so nothing it cannot store is reported again.
pub(super) fn carry_to_copy(staged: &File, copy: &File) -> io::Result<()> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        copy_extended_attributes(staged, copy, None).map(|_| ())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (staged, copy);
        Ok(())
    }
}

/// True when the error says the file system cannot store extended
/// attributes at all, rather than that this write failed.
#[cfg(target_os = "macos")]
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
    list_attributes_bounded(file, usize::MAX)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn list_attributes_bounded(file: &File, max_bytes: usize) -> io::Result<Vec<Vec<u8>>> {
    for _ in 0..4 {
        let size = rustix::fs::flistxattr_query(file)?;
        if size > max_bytes {
            return Err(io::Error::other(
                "extended attribute inventory limit exceeded",
            ));
        }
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
        #[cfg(target_os = "macos")]
        if name == QUARANTINE && size > MAX_REVIEW_ATTRIBUTE_BYTES {
            return Err(io::Error::other(
                "the download mark exceeds the metadata limit",
            ));
        }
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
fn copy_zone_identifier(from: &Path, to: &Path) -> io::Result<bool> {
    let Some(mark) = read_zone_identifier(from)? else {
        return Ok(true);
    };
    match std::fs::write(zone_identifier(to), &mark) {
        Ok(()) => {}
        Err(error) if streams_unsupported(&error) && read_zone_identifier(to)?.is_none() => {
            return Ok(false);
        }
        Err(error) => return Err(error),
    }
    if read_zone_identifier(to)?.as_deref() != Some(mark.as_slice()) {
        return Err(io::Error::other(
            "the staged download mark could not be verified",
        ));
    }
    Ok(true)
}

#[cfg(windows)]
fn streams_unsupported(error: &io::Error) -> bool {
    // Invalid function, not supported, or invalid stream name on a
    // filesystem that does not expose alternate data streams.
    matches!(error.raw_os_error(), Some(1 | 50 | 123))
}

#[cfg(windows)]
fn read_zone_identifier(path: &Path) -> io::Result<Option<Vec<u8>>> {
    use std::io::Read as _;

    let file = match File::open(zone_identifier(path)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) if streams_unsupported(&error) => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    let length = file
        .take(MAX_REVIEW_ATTRIBUTE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if length > MAX_REVIEW_ATTRIBUTE_BYTES {
        return Err(io::Error::other(
            "the download mark exceeds the metadata limit",
        ));
    }
    Ok(Some(bytes))
}

/// The path of a file's Mark of the Web stream.
#[cfg(windows)]
fn zone_identifier(path: &Path) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(ZONE_IDENTIFIER);
    std::path::PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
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
