//! `afc mount` owns one read-only Linux FUSE session in the foreground.

mod activity;
mod connection;
pub(crate) use connection::detach;
mod decoder;
mod filesystem;
mod stream;
#[cfg(test)]
mod tests;
mod volume;

use std::ffi::OsStr;
use std::fs::{self, DirBuilder, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{
    DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use arcforge_core::archive::temporary::{Session, process_session, use_process_root};
use arcforge_core::archive::{ArchiveError, CancellationToken};
use arcforge_platform_fs::archive_folders::{
    MountRestriction, check_private_directory, label_path, mount_directory, mounted_archives,
};
use fuser::{Config, MountOption};

use self::activity::Activity;
use self::filesystem::Folder;
use self::volume::Volume;
use crate::cli::commands::Mount;
use crate::{Output, archive_error_with_warnings, interrupt, password};

struct MountPoint {
    path: PathBuf,
    identity: (u64, u64),
    label: Option<(u64, u64)>,
}

impl MountPoint {
    fn new(runtime: &Path) -> io::Result<Self> {
        let holder = mount_directory(runtime)?;
        match DirBuilder::new().mode(0o700).create(&holder) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
            _ => {}
        }
        check_private_directory(&holder)?;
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
            label: None,
        })
    }

    // Never store the full archive path or any member name. A missing
    // label only affects presentation, so a failed write cannot stop a mount.
    fn label(&mut self, archive: &Path) -> io::Result<Label> {
        let path = label_path(&self.path);
        let file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)?;
        let metadata = file.metadata()?;
        self.label = Some((metadata.dev(), metadata.ino()));
        let label = Label { path, file };
        label.update(archive)?;
        Ok(label)
    }
}

// A confirmed move may change the display name. Keep the original file
// open and never write through a path supplied after startup.
struct Label {
    path: PathBuf,
    file: fs::File,
}

impl Label {
    fn update(&self, archive: &Path) -> io::Result<()> {
        use std::os::unix::fs::FileExt as _;

        let Some(name) = archive.file_name() else {
            return Ok(());
        };
        let held = self.file.metadata()?;
        let named = fs::symlink_metadata(&self.path)?;
        if (held.dev(), held.ino()) != (named.dev(), named.ino())
            || held.nlink() != 1
            || held.mode() & 0o077 != 0
        {
            return Ok(());
        }
        self.file.set_len(0)?;
        self.file.write_all_at(name.to_string_lossy().as_bytes(), 0)
    }
}

impl Drop for MountPoint {
    fn drop(&mut self) {
        let label = label_path(&self.path);
        if let Some(id) = self.label
            && let Ok(meta) = fs::symlink_metadata(&label)
            && (meta.dev(), meta.ino()) == id
        {
            let _ = fs::remove_file(label);
        }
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

/// A private folder for the copies of decoded files, on a disk. `/tmp` is in
/// memory on many systems, and systemd asks to use it for small files only.
/// None when the user chose a folder with TMPDIR, or this one is unusable.
fn copies_on_disk(chosen: Option<&OsStr>, disk: &Path) -> Option<PathBuf> {
    if chosen.is_some_and(|folder| !folder.is_empty()) {
        return None;
    }
    let user = rustix::process::geteuid().as_raw();
    let root = disk.join(format!("arcforge-{user}"));
    // A confined package may not write here, and another user can own the
    // name. Starting a session checks both.
    Session::start(&root).ok().map(|_| root)
}

/// Remove what a killed mount left in its own root. The desktop's startup
/// scan looks only below the usual temporary folder.
fn clear_abandoned_copies() {
    let _ = std::thread::Builder::new()
        .name("abandoned-copies".into())
        .spawn(|| process_session().map(|session| session.clear_abandoned_work()));
}

pub(super) fn run(args: Mount, stdout: &mut dyn Write) -> Output {
    if let Some(reason) = MountRestriction::current() {
        return crate::archive_error(
            ArchiveError::Unsupported(reason.explanation().into()),
            args.json.json,
        );
    }
    let mut warnings = Vec::new();
    let result = if let Some(path) = &args.archive {
        let cancel = interrupt::cancellation();
        let chosen = std::env::var_os("TMPDIR");
        if let Some(root) = copies_on_disk(chosen.as_deref(), Path::new("/var/tmp")) {
            use_process_root(root);
            clear_abandoned_copies();
        }
        let source = match open_volume(path, &args, &cancel) {
            Ok(source) => source,
            Err(error) => return error,
        };
        serve(path, source, &args, stdout, &cancel, &mut warnings)
    } else {
        manage(&args, stdout).map_err(|error| ArchiveError::Io(error.to_string()))
    };
    match result {
        Ok(()) => Output::silent(),
        Err(error) => archive_error_with_warnings(error, args.json.json, &warnings),
    }
}

fn ready_line(
    path: &Path,
    omitted: usize,
    revision: &str,
    interpretation: Option<&str>,
    json: bool,
) -> Result<Vec<u8>, ArchiveError> {
    if json {
        let path = path
            .to_str()
            .ok_or_else(|| ArchiveError::Io("The runtime path must be UTF-8 for --json.".into()))?;
        let data = serde_json::json!({
            "path": path, "omitted": omitted, "read_only": true,
            "metadata_revision": revision, "interpretation": interpretation,
        });
        Ok(crate::envelope::json_line("mount", data).into_bytes())
    } else {
        let mut bytes = path.as_os_str().as_encoded_bytes().to_vec();
        bytes.push(b'\n');
        Ok(bytes)
    }
}

// Passing a folder to --unmount selects only an active ArcForge mount.
// Display labels are never used as paths or arguments.
fn manage(args: &Mount, stdout: &mut dyn Write) -> io::Result<()> {
    let folders = mounted_archives()?;
    if let Some(path) = &args.unmount {
        let folder = folders
            .iter()
            .find(|f| f.key.path.as_os_str() == path.as_os_str())
            .ok_or_else(|| io::Error::other("Choose a folder shown by afc mount --list."))?;
        let result = if args.json.json {
            let path = utf8(&folder.key.path)?;
            Some(crate::envelope::json_line(
                "mount",
                serde_json::json!({"unmounted": path}),
            ))
        } else {
            None
        };
        folder.key.unmount()?;
        if let Some(result) = result {
            stdout.write_all(result.as_bytes())?;
        }
    } else if args.json.json {
        let entries = folders
            .iter()
            .map(|f| {
                Ok(serde_json::json!({
                    "archive": f.label, "path": utf8(&f.key.path)?, "read_only":true,
                }))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let line = crate::envelope::json_line("mount", serde_json::json!({"folders":entries}));
        stdout.write_all(line.as_bytes())?;
    } else {
        for folder in folders {
            stdout.write_all(folder.key.path.as_os_str().as_encoded_bytes())?;
            writeln!(stdout, "\t{}", folder.label)?;
        }
    }
    stdout.flush()
}

fn utf8(path: &Path) -> io::Result<&str> {
    path.to_str()
        .ok_or_else(|| io::Error::other("The runtime path must be UTF-8 for --json."))
}

// ArcForge writes a single password line, then a short JSON pair on
// the same pipe. Validate the choice *before* attaching any filesystem.
// The public --password-stdin contract still consumes just one line.
fn check_requested_view(volume: &Volume, input: impl io::Read) -> Result<(), ArchiveError> {
    use std::io::Read as _;
    let mut view = Vec::new();
    input
        .take(2049)
        .read_to_end(&mut view)
        .map_err(|_| ArchiveError::SourceChanged)?;
    if view.len() > 2048 {
        return Err(ArchiveError::SourceChanged);
    }
    let (revision, format): (String, Option<String>) =
        serde_json::from_slice(&view).map_err(|_| ArchiveError::SourceChanged)?;
    if revision != volume.revision() || format.as_deref() != volume.interpretation() {
        return Err(ArchiveError::SourceChanged);
    }
    Ok(())
}

// The only prompt is requested explicitly, before there is a mount.
// FUSE lookup, thumbnailing and reads never ask for credentials.
fn open_volume(archive: &Path, args: &Mount, cancel: &CancellationToken) -> Result<Volume, Output> {
    let report = |error| crate::archive_error(error, args.json.json);
    if !args.include_protected {
        return Volume::open(archive, cancel).map_err(report);
    }
    if args.password_stdin {
        let given = password::read_stdin().map_err(|error| crate::usage_error(&error))?;
        let volume = Volume::open_protected(archive, cancel, &given).map_err(report)?;
        if args.workspace_view_stdin {
            check_requested_view(&volume, io::stdin().lock()).map_err(report)?;
        }
        return Ok(volume);
    }
    if !args.ask_password {
        return Err(report(ArchiveError::PasswordRequired { entry_id: None }));
    }
    let mut remaining = password::TERMINAL_ATTEMPTS;
    loop {
        if cancel.is_cancelled() {
            return Err(report(ArchiveError::Cancelled));
        }
        let password::Typed::Password(given) = password::ask("Archive password for this folder: ")
            .map_err(|error| crate::usage_error(&error))?
        else {
            return Err(report(ArchiveError::Cancelled));
        };
        remaining -= 1;
        match Volume::open_protected(archive, cancel, &given) {
            Err(ArchiveError::WrongPassword { .. }) if remaining > 0 => {
                password::say("That password did not unlock the archive. Try again.")
                    .map_err(|error| crate::usage_error(&error))?;
            }
            result => return result.map_err(report),
        }
    }
}

fn serve(
    archive: &Path,
    source: Volume,
    args: &Mount,
    stdout: &mut dyn Write,
    cancel: &CancellationToken,
    warnings: &mut Vec<String>,
) -> Result<(), ArchiveError> {
    let source = Arc::new(source);
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or_else(|| {
        ArchiveError::Io("Set XDG_RUNTIME_DIR to your private session directory.".into())
    })?;
    let mut point = MountPoint::new(Path::new(&runtime)).map_err(|error| {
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
    let ready = ready_line(
        &point.path,
        source.omitted(),
        source.revision(),
        source.interpretation(),
        args.json.json,
    )?;
    if let Ok(label) = point.label(archive) {
        source.attach_label(label);
    }
    let session = connection::Connection::start(folder, point).map_err(|error| {
        ArchiveError::Io(format!(
            "Cannot mount this archive. Check that FUSE 3 is installed and /dev/fuse is available. {error}"
        ))
    })?;
    source.check_mount()?;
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
        if let Err(error) = source.check_mount() {
            break Err(error);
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
