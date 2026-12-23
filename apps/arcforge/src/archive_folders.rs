//! The desktop starts a copy of itself with private standard streams. The
//! helper owns the Cloud Files connection on Windows or the disk images on
//! macOS. It exits when its parent closes the pipe, including on an
//! unexpected desktop exit.

mod client;
#[cfg_attr(windows, path = "archive_folders/windows_source.rs")]
#[cfg_attr(target_os = "macos", path = "archive_folders/mac_source.rs")]
mod source;

pub(crate) use client::shutdown;

pub(crate) fn install(workspace: &mut arcforge_ui_egui::ArchiveWorkspace) {
    workspace.set_archive_folders(client::open, client::show);
    workspace.set_folder_session(FolderSession {
        snapshot: client::snapshot,
        check: client::check,
        close: client::close,
        #[cfg(target_os = "macos")]
        stop_read: client::stop_read,
        #[cfg(target_os = "macos")]
        users: client::users,
        #[cfg(target_os = "macos")]
        changed: client::changed,
        #[cfg(target_os = "macos")]
        dismiss: client::dismiss,
    });
}

#[cfg(target_os = "macos")]
use std::collections::BTreeMap;
use std::io::{self, BufRead, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, mpsc};
#[cfg(target_os = "macos")]
use std::sync::{Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use arcforge_core::archive::CancellationToken;
use arcforge_core::archive::source::remove_private_copies;
use arcforge_core::archive::temporary::{end_process_session, process_session};
#[cfg(target_os = "macos")]
use arcforge_platform_macos::archive_volumes::{Folder, Root};
#[cfg(windows)]
use arcforge_platform_windows::archive_folders::{Folder, Root};
use arcforge_ui_egui::FolderSession;
use serde_json::{Value, json};

const MAX_REQUEST: u64 = 512 * 1024;
const MAX_FOLDERS: usize = 32;

fn describe(folder: &Folder) -> Value {
    json!({ "id": folder.id, "label": folder.label, "path": folder.path })
}

/// One line of the protocol. Several threads write.
fn send(value: &Value) -> io::Result<()> {
    let mut output = io::stdout().lock();
    writeln!(output, "{value}")?;
    output.flush()
}

/// The open archives, for the threads that must not wait for a command.
#[cfg(target_os = "macos")]
#[derive(Clone, Default)]
struct Archives(Arc<Mutex<BTreeMap<u64, Weak<source::Archive>>>>);

/// The archives of the open folders, to say when one changed.
#[cfg(target_os = "macos")]
#[derive(Default)]
struct Origins(BTreeMap<u64, Origin>);

#[cfg(target_os = "macos")]
struct Origin {
    label: String,
    path: std::path::PathBuf,
    /// The revision and the interpretation the folder shows.
    view: [Value; 2],
}

#[cfg(target_os = "macos")]
fn view(request: &Value) -> [Value; 2] {
    [&request["revision"], &request["interpretation"]].map(Clone::clone)
}

#[cfg(target_os = "macos")]
impl Origins {
    /// Tell the desktop once about each archive that is not the same file
    /// any more. Its folder goes away as soon as no program uses it.
    fn report(&mut self, root: &Root) -> io::Result<()> {
        for id in root.lost() {
            if let Some(origin) = self.0.remove(&id) {
                // The user has the new version already.
                if self.shows(&origin.path, |id| root.is_current(id)) {
                    continue;
                }
                let replaced = origin.path.try_exists().unwrap_or(false);
                send(&json!({ "changed": {
                    "label": origin.label, "path": origin.path, "replaced": replaced,
                }}))?;
            }
        }
        Ok(())
    }

    fn shows(&self, path: &Path, current: impl Fn(u64) -> bool) -> bool {
        let mut open = self.0.iter();
        open.any(|(id, origin)| origin.path == path && current(*id))
    }

    /// The folder that already shows this view of the archive.
    fn open(&self, root: &mut Root, path: &Path, request: &Value) -> Option<Folder> {
        let folders = root.folders();
        folders.into_iter().find(|folder| {
            self.0.get(&folder.id).is_some_and(|origin| {
                origin.path == path && origin.view == view(request) && root.is_current(folder.id)
            })
        })
    }
}

#[cfg(target_os = "macos")]
impl Archives {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<u64, Weak<source::Archive>>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The files that programs have waited for long. Finder shows nothing
    /// while it waits.
    fn long_reads(&self) -> Vec<Value> {
        let mut rows = Vec::new();
        self.lock().retain(|id, archive| {
            let Some(archive) = archive.upgrade() else {
                return false;
            };
            if let Some(read) = archive.long_read(Instant::now()) {
                rows.push(json!({
                    "id": id, "entry": read.entry, "name": read.name,
                    "decoded": read.decoded, "total": read.total,
                }));
            }
            true
        });
        rows
    }

    fn stop_read(&self, request: &Value) {
        let archive = request["stop"]
            .as_u64()
            .and_then(|id| self.lock().get(&id)?.upgrade());
        if let (Some(archive), Some(entry)) = (archive, request["entry"].as_u64()) {
            archive.stop_read(entry, Instant::now());
        }
    }

    /// Tell the desktop about long reads, also while a command runs.
    fn watch(&self) -> io::Result<()> {
        let archives = self.clone();
        std::thread::Builder::new()
            .name("archive-folder-reads".into())
            .spawn(move || {
                let mut previous = Vec::new();
                loop {
                    std::thread::sleep(Duration::from_millis(500));
                    let rows = archives.long_reads();
                    if rows != previous {
                        if send(&json!({ "reads": rows })).is_err() {
                            break;
                        }
                        previous = rows;
                    }
                }
            })?;
        Ok(())
    }
}

fn execute(
    root: &mut Option<Root>,
    request: &Value,
    token: &CancellationToken,
    progress: &dyn Fn(u64, u64),
    #[cfg(target_os = "macos")] archives: &Archives,
    #[cfg(target_os = "macos")] origins: &mut Origins,
) -> io::Result<Value> {
    if request["list"] == true {
        let folders: Vec<_> = root
            .iter_mut()
            .flat_map(|r| r.folders())
            .map(|folder| describe(&folder))
            .collect();
        return Ok(json!({ "folders": folders }));
    }
    #[cfg(target_os = "macos")]
    if request["users"] == true {
        let users = root.as_ref().map(Root::users).unwrap_or_default();
        return Ok(json!({ "users": users }));
    }
    if let Some(id) = request["show"].as_u64() {
        let root = root
            .as_mut()
            .ok_or_else(|| io::Error::other("No open archive folders."))?;
        root.show(id, &|| token.is_cancelled())?;
        return Ok(json!({ "shown": id }));
    }
    if let Some(id) = request["close"].as_u64() {
        let registered = root
            .as_mut()
            .ok_or_else(|| io::Error::other("No open archive folders."))?;
        #[cfg(target_os = "macos")]
        if request["force"] == true {
            registered.close_by_force(id)?;
        } else {
            registered.close(id)?;
        }
        #[cfg(windows)]
        registered.close(id)?;
        if registered.count() == 0
            && let Some(last) = root.take()
        {
            last.stop()?;
        }
        return Ok(json!({ "closed": id }));
    }
    let path = request["open"]
        .as_str()
        .map(Path::new)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| io::Error::other("Select a local archive."))?;
    let label = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| io::Error::other("Invalid archive name."))?;
    #[cfg(target_os = "macos")]
    if request["revision"].is_string()
        && let Some(root) = root.as_mut()
        && let Some(folder) = origins.open(root, path, request)
        && let Some(archive) = archives.lock().get(&folder.id).and_then(Weak::upgrade)
    {
        let mut reply = describe(&folder);
        reply["omitted"] = archive.omitted().into();
        reply["reused"] = true.into();
        return Ok(reply);
    }
    if root.as_mut().is_some_and(|r| r.count() >= MAX_FOLDERS) {
        return Err(io::Error::other(
            "Close another archive folder before opening one more.",
        ));
    }
    let expected = request["revision"]
        .as_str()
        .map(|revision| (revision, request["interpretation"].as_str()));
    // A defect in one format must not take the other volumes away.
    let load = AssertUnwindSafe(|| source::Archive::load(path, expected, token));
    let defect = |_| Err(io::Error::other("ArcForge could not read the archive."));
    let archive = Arc::new(catch_unwind(load).unwrap_or_else(defect)?);
    let registered = match root {
        Some(registered) => registered,
        None => root.insert(Root::start()?),
    };
    let folder = registered.open(label, archive.clone(), &|| token.is_cancelled(), progress)?;
    #[cfg(windows)]
    if let Some(root) = folder.path.parent() {
        archive.stored_in(root);
    }
    #[cfg(target_os = "macos")]
    {
        archives.lock().insert(folder.id, Arc::downgrade(&archive));
        let origin = Origin {
            label: label.to_owned(),
            path: path.to_owned(),
            view: view(request),
        };
        origins.0.insert(folder.id, origin);
    }
    let mut reply = describe(&folder);
    reply["omitted"] = archive.omitted().into();
    Ok(reply)
}

fn listen(
    tx: mpsc::SyncSender<(Value, CancellationToken)>,
    #[cfg(target_os = "macos")] archives: Archives,
) {
    let mut input = io::stdin().lock();
    let mut current = CancellationToken::new();
    loop {
        let mut line = Vec::new();
        if (&mut input)
            .take(MAX_REQUEST)
            .read_until(b'\n', &mut line)
            .is_err()
            || !line.ends_with(b"\n")
        {
            break;
        }
        let Ok(value) = serde_json::from_slice::<Value>(&line) else {
            break;
        };
        if value["cancel"] == true {
            current.cancel();
            continue;
        }
        #[cfg(target_os = "macos")]
        if value.get("stop").is_some() {
            archives.stop_read(&value);
            continue;
        }
        current = CancellationToken::new();
        if tx.send((value, current.clone())).is_err() {
            break;
        }
    }
    current.cancel();
}

fn run() -> io::Result<()> {
    let (tx, rx) = mpsc::sync_channel(1);
    #[cfg(target_os = "macos")]
    let archives = Archives::default();
    #[cfg(target_os = "macos")]
    let known = archives.clone();
    std::thread::Builder::new()
        .name("archive-folder-input".into())
        .spawn(|| {
            listen(
                tx,
                #[cfg(target_os = "macos")]
                known,
            )
        })?;
    let mut root: Option<Root> = None;
    // The reply after it finds a closed pipe.
    let progress = |done: u64, total: u64| {
        let _ = send(&json!({ "progress": [done, total] }));
    };
    let mut watch = false;
    let mut previous = Vec::new();
    #[cfg(target_os = "macos")]
    let mut origins = Origins::default();
    loop {
        #[cfg(target_os = "macos")]
        if let Some(root) = &mut root {
            if watch && origins.report(root).is_err() {
                break;
            }
            root.close_lost();
        }
        if root.as_mut().is_some_and(|r| r.count() == 0)
            && let Some(last) = root.take()
            && let Err(error) = last.stop()
        {
            eprintln!("ArcForge could not close the archive folder. {error}");
        }
        let reply = match rx.recv_timeout(Duration::from_millis(250)) {
            Ok((request, token)) => {
                if request["watch"] == true && !std::mem::replace(&mut watch, true) {
                    #[cfg(target_os = "macos")]
                    archives.watch()?;
                }
                let reply = execute(
                    &mut root,
                    &request,
                    &token,
                    &progress,
                    #[cfg(target_os = "macos")]
                    &archives,
                    #[cfg(target_os = "macos")]
                    &mut origins,
                );
                Some(reply.unwrap_or_else(|error| {
                    let busy = error.kind() == io::ErrorKind::ResourceBusy;
                    json!({ "error": error.to_string(), "busy": busy })
                }))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => None,
        };
        if watch {
            let folders = root.as_mut().map(|root| root.folders()).unwrap_or_default();
            if folders != previous {
                let snapshot: Vec<_> = folders.iter().map(describe).collect();
                if send(&json!({ "snapshot": snapshot })).is_err() {
                    break;
                }
                previous = folders;
            }
        }
        if let Some(reply) = reply
            && send(&reply).is_err()
        {
            break;
        }
    }
    if let Some(registration) = root {
        registration.stop()?;
    }
    Ok(())
}

/// Leave no private copy behind. A thread can still hold an archive that
/// waits for its disk, or be in the middle of removing a copy itself.
fn remove_copies() {
    // No new copy may appear before the process ends.
    std::mem::forget(remove_private_copies());
    let end = Instant::now() + Duration::from_secs(5);
    while !end_process_session() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(super) fn serve() -> ExitCode {
    // What a killed helper left would make the desktop ask about it.
    let _ = std::thread::Builder::new()
        .name("abandoned-copies".into())
        .spawn(|| process_session().map(|session| session.clear_abandoned_work()));
    let result = run();
    remove_copies();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ArcForge archive folder helper. {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn a_new_version_that_is_open_already_needs_no_notice() {
        let path = Path::new("/archives/Old.zip");
        let origin = |path: &Path| Origin {
            label: "Old.zip".into(),
            path: path.into(),
            view: [Value::Null, Value::Null],
        };
        let mut origins = Origins::default();
        origins.0.insert(2, origin(path));
        assert!(origins.shows(path, |id| id == 2));
        // The other folder shows an old version too.
        assert!(!origins.shows(path, |_| false));
        assert!(!origins.shows(Path::new("/archives/New.zip"), |_| true));
    }
}
