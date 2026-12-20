//! `afc mount` owns one read-only Linux FUSE session in the foreground.

mod activity;
mod connection;
pub(crate) use connection::detach;
mod decoder;
mod filesystem;
#[cfg(test)]
mod tests;
mod volume;

use std::fs::{self, DirBuilder, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use arcforge_core::archive::{ArchiveError, CancellationToken};
use fuser::{Config, MountOption};
use rustix::process::geteuid;

use self::activity::Activity;
use self::filesystem::Folder;
use self::volume::Volume;
use crate::cli::commands::Mount;
use crate::{Output, archive_error_with_warnings, interrupt};

struct MountPoint {
    path: PathBuf,
    identity: (u64, u64),
}

fn private_directory(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir()
        || metadata.uid() != geteuid().as_raw()
        || metadata.mode() & 0o777 != 0o700
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "expected a private directory owned by the current user (mode 0700)",
        ));
    }
    Ok(())
}

impl MountPoint {
    fn new(runtime: &Path) -> io::Result<Self> {
        if !runtime.is_absolute() {
            return Err(io::Error::other("XDG_RUNTIME_DIR must be an absolute path"));
        }
        private_directory(runtime)?;
        let holder = runtime.canonicalize()?.join("arcforge");
        if holder
            .as_os_str()
            .as_encoded_bytes()
            .iter()
            .any(u8::is_ascii_control)
        {
            return Err(io::Error::other(
                "XDG_RUNTIME_DIR contains a control character",
            ));
        }
        match DirBuilder::new().mode(0o700).create(&holder) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
            _ => {}
        }
        private_directory(&holder)?;
        let dir = tempfile::Builder::new()
            .prefix("archive-")
            .permissions(Permissions::from_mode(0o700))
            .tempdir_in(&holder)?;
        let metadata = fs::symlink_metadata(dir.path())?;
        // Never let TempDir recursively delete a folder that might still
        // be mounted, or an unexpected file put in its place.
        Ok(Self {
            path: dir.keep(),
            identity: (metadata.dev(), metadata.ino()),
        })
    }
}

impl Drop for MountPoint {
    fn drop(&mut self) {
        if let Ok(meta) = fs::symlink_metadata(&self.path)
            && meta.is_dir()
            && (meta.dev(), meta.ino()) == self.identity
        {
            let _ = fs::remove_dir(&self.path);
        }
    }
}

fn options() -> Config {
    let mut config = Config::default();
    config.acl = fuser::SessionACL::Owner;
    config.mount_options = vec![
        MountOption::RO,
        MountOption::NoExec,
        MountOption::NoSuid,
        MountOption::NoDev,
        MountOption::NoAtime,
        MountOption::DefaultPermissions,
        MountOption::FSName("arcforge".into()),
        MountOption::Subtype("arcforge".into()),
    ];
    // Keep directory listings and interrupts responsive during a decode.
    config.n_threads = Some(4);
    config
}

pub(super) fn run(args: Mount, stdout: &mut dyn Write) -> Output {
    let mut warnings = Vec::new();
    match serve(&args, stdout, &interrupt::cancellation(), &mut warnings) {
        Ok(()) => Output::silent(),
        Err(error) => archive_error_with_warnings(error, args.json.json, &warnings),
    }
}

fn ready_line(path: &Path, omitted: usize, json: bool) -> Result<Vec<u8>, ArchiveError> {
    if json {
        let path = path
            .to_str()
            .ok_or_else(|| ArchiveError::Io("The runtime path must be UTF-8 for --json.".into()))?;
        let data = serde_json::json!({"path": path, "omitted": omitted, "read_only": true});
        Ok(crate::envelope::json_line("mount", data).into_bytes())
    } else {
        let mut bytes = path.as_os_str().as_encoded_bytes().to_vec();
        bytes.push(b'\n');
        Ok(bytes)
    }
}

fn serve(
    args: &Mount,
    stdout: &mut dyn Write,
    cancel: &CancellationToken,
    warnings: &mut Vec<String>,
) -> Result<(), ArchiveError> {
    let source = Arc::new(Volume::open(&args.archive, cancel)?);
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or_else(|| {
        ArchiveError::Io("Set XDG_RUNTIME_DIR to your private session directory.".into())
    })?;
    let point = MountPoint::new(Path::new(&runtime)).map_err(|error| {
        ArchiveError::Io(format!(
            "Cannot make a mount point under XDG_RUNTIME_DIR. {error}"
        ))
    })?;
    let activity = Arc::new(Activity::default());
    let folder = Folder::new(Arc::clone(&source), Arc::clone(&activity))
        .map_err(|error| ArchiveError::Io(error.to_string()))?;
    if cancel.is_cancelled() {
        return Err(ArchiveError::Cancelled);
    }
    let ready = ready_line(&point.path, source.omitted(), args.json.json)?;
    let session = connection::Connection::start(folder, point).map_err(|error| {
        ArchiveError::Io(format!(
            "Cannot mount this archive. Check that FUSE 3 is installed and /dev/fuse is available. {error}"
        ))
    })?;
    if cancel.is_cancelled() {
        return Err(ArchiveError::Cancelled);
    }
    source
        .check_source()
        .map_err(|_| ArchiveError::SourceChanged)?;
    if let Some(ended) = session.wait(Duration::ZERO) {
        return Err(ArchiveError::Io(ended.err().map_or_else(
            || "The folder was unmounted during startup.".into(),
            |e| e.to_string(),
        )));
    }
    if source.omitted() != 0 && !args.json.json {
        let _ = writeln!(
            io::stderr(),
            "afc: {} entries omitted from the folder.",
            source.omitted()
        );
    }
    // A client may open the folder the moment it sees this line.
    stdout
        .write_all(&ready)
        .and_then(|()| stdout.flush())
        .map_err(|error| ArchiveError::Io(error.to_string()))?;
    activity
        .touch()
        .map_err(|_| ArchiveError::Io("The folder was unmounted during startup.".into()))?;
    let idle = Duration::from_secs(args.idle_seconds);
    let result = loop {
        if let Some(result) = session.wait(Duration::from_millis(250)) {
            return result.map_err(|error| ArchiveError::Io(error.to_string()));
        }
        if cancel.is_cancelled() {
            break Err(ArchiveError::Cancelled);
        }
        if source.check_source().is_err() {
            break Err(ArchiveError::SourceChanged);
        }
        if activity.expire_if_idle(Instant::now(), idle) {
            break Ok(());
        }
    };
    activity.stop();
    finish(result, session.finish(), warnings)
}

// A busy viewer can keep a detached volume alive. Preserve the reason for
// stopping and the exit code even if teardown reports another error.
fn finish(
    result: Result<(), ArchiveError>,
    teardown: io::Result<()>,
    warnings: &mut Vec<String>,
) -> Result<(), ArchiveError> {
    if let Err(error) = teardown {
        let message = format!("Cannot finish unmounting the archive. {error}");
        if result.is_ok() {
            return Err(ArchiveError::Io(message));
        }
        warnings.push(message);
    }
    result
}
