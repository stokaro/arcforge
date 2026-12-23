//! The desktop starts a copy of itself with private standard streams. The
//! helper owns the Cloud Files connection on Windows or the disk images on
//! macOS. It exits when its parent closes the pipe, including on an
//! unexpected desktop exit.

#[cfg(windows)]
mod client;
#[cfg_attr(windows, path = "archive_folders/windows_source.rs")]
#[cfg_attr(target_os = "macos", path = "archive_folders/mac_source.rs")]
mod source;

#[cfg(windows)]
pub(crate) use client::shutdown;

#[cfg(windows)]
pub(crate) fn install(workspace: &mut arcforge_ui_egui::ArchiveWorkspace) {
    workspace.set_archive_folders(client::open, client::show);
    workspace.set_windows_folder_session(client::snapshot, client::check, client::close);
}

use std::cell::RefCell;
use std::io::{self, BufRead, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use arcforge_core::archive::CancellationToken;
use arcforge_core::archive::source::remove_private_copies;
use arcforge_core::archive::temporary::{end_process_session, process_session};
#[cfg(target_os = "macos")]
use arcforge_platform_macos::archive_volumes::{Folder, Root};
#[cfg(windows)]
use arcforge_platform_windows::archive_folders::{Folder, Root};
use serde_json::{Value, json};

const MAX_REQUEST: u64 = 512 * 1024;
const MAX_FOLDERS: usize = 32;

fn describe(folder: &Folder) -> Value {
    json!({ "id": folder.id, "label": folder.label, "path": folder.path })
}

fn execute(
    root: &mut Option<Root>,
    request: &Value,
    token: &CancellationToken,
    progress: &dyn Fn(u64, u64),
) -> io::Result<Value> {
    if request["list"] == true {
        let folders: Vec<_> = root
            .iter_mut()
            .flat_map(|r| r.folders())
            .map(|folder| describe(&folder))
            .collect();
        return Ok(json!({ "folders": folders }));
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
    let mut reply = describe(&folder);
    reply["omitted"] = archive.omitted().into();
    Ok(reply)
}

fn listen(tx: mpsc::SyncSender<(Value, CancellationToken)>) {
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
        current = CancellationToken::new();
        if tx.send((value, current.clone())).is_err() {
            break;
        }
    }
    current.cancel();
}

fn run() -> io::Result<()> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("archive-folder-input".into())
        .spawn(|| listen(tx))?;
    let mut root: Option<Root> = None;
    let output = RefCell::new(io::stdout().lock());
    let send = |value: &Value| {
        let mut output = output.borrow_mut();
        writeln!(output, "{value}").and_then(|()| output.flush())
    };
    // The reply after it finds a closed pipe.
    let progress = |done: u64, total: u64| {
        let _ = send(&json!({ "progress": [done, total] }));
    };
    let mut watch = false;
    let mut previous = Vec::new();
    loop {
        #[cfg(target_os = "macos")]
        if let Some(root) = &mut root {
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
                watch |= request["watch"] == true;
                Some(
                    execute(&mut root, &request, &token, &progress)
                        .unwrap_or_else(|e| json!({"error": e.to_string()})),
                )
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
