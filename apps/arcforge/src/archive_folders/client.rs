//! The desktop and its provider communicate over a private pair of pipes.
//! Only worker threads call the provider. Menus read a separate snapshot.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
#[cfg(target_os = "macos")]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError, Weak, mpsc};
use std::time::{Duration, Instant};

use arcforge_platform_fs::archive_folders::{FolderOrigin, LongRead, MountKey, MountedArchive};
use arcforge_ui_egui::FolderClose;
#[cfg(target_os = "macos")]
use arcforge_ui_egui::{ChangedFolder, FolderUser};
use serde_json::{Value, json};

const DISCONNECTED: &str = "The archive folder helper stopped. Open the archive folder again.";
const STALE: &str = "The archive folder is no longer open.";
const POLL: Duration = Duration::from_millis(100);
type Input = Mutex<Option<ChildStdin>>;
type Check<'a> = &'a dyn Fn() -> Result<(), String>;
type Report<'a> = &'a dyn Fn(u64, u64);

static CLIENT: Mutex<Option<Client>> = Mutex::new(None);
// The reader owns its snapshot. A crashed helper disappears from the menu
// even if no further command is sent, and cannot overwrite a new session.
static LIST: Mutex<Weak<Listing>> = Mutex::new(Weak::new());
/// A read has to stop while another command waits for its answer.
#[cfg(target_os = "macos")]
static INPUT: Mutex<Weak<Input>> = Mutex::new(Weak::new());
/// Counts the times that ArcForge was about to quit. An open does not go on
/// then, because the helper answers one command after the other.
#[cfg(target_os = "macos")]
static QUITTING: AtomicU64 = AtomicU64::new(0);
/// Shown until the user has answered, also after the last folder is gone.
#[cfg(target_os = "macos")]
static CHANGED: Mutex<Vec<ChangedFolder>> = Mutex::new(Vec::new());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the helper told last. The two parts come in separate lines. The
/// origins are from this side, the last ones first.
#[derive(Default)]
struct Listing {
    folders: Mutex<Vec<MountedArchive>>,
    reads: Mutex<Vec<(u64, LongRead)>>,
    origins: Mutex<Vec<(u64, FolderOrigin)>>,
}

impl Listing {
    fn opened(&self, id: u64, origin: FolderOrigin) {
        let mut origins = lock(&self.origins);
        origins.retain(|(other, _)| *other != id);
        origins.insert(0, (id, origin));
        // More than are ever open. The ID of a closed folder never returns.
        origins.truncate(2 * super::MAX_FOLDERS);
    }

    fn rows(&self) -> Vec<MountedArchive> {
        let mut rows = lock(&self.folders).clone();
        for (id, origin) in &*lock(&self.origins) {
            if let Some(row) = rows.iter_mut().find(|row| row.key.id == *id) {
                row.origin = Some(origin.clone());
            }
        }
        for (id, read) in &*lock(&self.reads) {
            if let Some(row) = rows.iter_mut().find(|row| row.key.id == *id) {
                row.read = Some(read.clone());
            }
        }
        rows
    }
}

pub(super) fn snapshot() -> Vec<MountedArchive> {
    let list = lock(&LIST).upgrade();
    list.map(|list| list.rows()).unwrap_or_default()
}

fn key(row: &Value) -> Option<MountKey> {
    let path = PathBuf::from(row["path"].as_str()?);
    let id = row["id"].as_u64()?;
    (path.is_absolute() && id != 0).then_some(MountKey { id, path })
}

fn listing(value: &Value) -> Option<Vec<MountedArchive>> {
    let array = value
        .as_array()
        .filter(|rows| rows.len() <= super::MAX_FOLDERS)?;
    let mut list: Vec<_> = array
        .iter()
        .map(|row| {
            Some(MountedArchive {
                key: key(row)?,
                label: row["label"].as_str()?.to_owned(),
                origin: None,
                read: None,
            })
        })
        .collect::<Option<_>>()?;
    list.sort_by(|a, b| a.label.cmp(&b.label).then(a.key.id.cmp(&b.key.id)));
    Some(list)
}

fn long_reads(value: &Value) -> Option<Vec<(u64, LongRead)>> {
    let rows = value
        .as_array()
        .filter(|rows| rows.len() <= super::MAX_FOLDERS)?;
    let read = |row: &Value| {
        let read = LongRead {
            entry: row["entry"].as_u64()?,
            name: row["name"].as_str()?.to_owned(),
            decoded: row["decoded"].as_u64()?,
            total: row["total"].as_u64()?,
        };
        Some((row["id"].as_u64()?, read))
    };
    rows.iter().map(read).collect()
}

fn listen(reader: impl Read, tx: mpsc::SyncSender<Value>, current: Arc<Listing>) {
    let mut reader = BufReader::new(reader);
    loop {
        let mut line = Vec::new();
        if (&mut reader)
            .take(super::MAX_REQUEST)
            .read_until(b'\n', &mut line)
            .is_err()
            || !line.ends_with(b"\n")
        {
            break;
        }
        let Ok(value) = serde_json::from_slice::<Value>(&line) else {
            break;
        };
        if let Some(update) = value.get("snapshot") {
            let Some(changed) = listing(update) else {
                break;
            };
            *lock(&current.folders) = changed;
        } else if let Some(update) = value.get("reads") {
            let Some(changed) = long_reads(update) else {
                break;
            };
            *lock(&current.reads) = changed;
        } else if let Some(update) = value.get("changed") {
            #[cfg(target_os = "macos")]
            note_changed(update);
            #[cfg(not(target_os = "macos"))]
            let _ = update;
        } else if tx.send(value).is_err() {
            break;
        }
    }
}

#[cfg(target_os = "macos")]
fn note_changed(row: &Value) {
    let (Some(label), Some(path)) = (row["label"].as_str(), row["path"].as_str()) else {
        return;
    };
    let folder = ChangedFolder {
        label: label.to_owned(),
        path: path.into(),
        replaced: row["replaced"] == true,
    };
    let mut changed = lock(&CHANGED);
    changed.retain(|other| other.path != folder.path);
    changed.push(folder);
    changed.truncate(super::MAX_FOLDERS);
}

#[cfg(target_os = "macos")]
pub(super) fn changed() -> Vec<ChangedFolder> {
    lock(&CHANGED).clone()
}

#[cfg(target_os = "macos")]
pub(super) fn dismiss(path: &Path) {
    lock(&CHANGED).retain(|folder| folder.path != path);
}

struct Client {
    child: Child,
    input: Arc<Input>,
    replies: mpsc::Receiver<Value>,
}

fn write(input: &Input, message: &Value) -> Result<(), String> {
    let mut bytes = serde_json::to_vec(message).map_err(|e| e.to_string())?;
    if bytes.len() as u64 >= super::MAX_REQUEST {
        return Err("The archive path is too long.".into());
    }
    bytes.push(b'\n');
    let mut input = lock(input);
    let input = input.as_mut().ok_or(DISCONNECTED)?;
    input
        .write_all(&bytes)
        .and_then(|()| input.flush())
        .map_err(|_| DISCONNECTED.to_owned())
}

impl Client {
    fn start() -> std::io::Result<Self> {
        let mut command = Command::new(std::env::current_exe()?);
        command
            .arg("--archive-folder-helper")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        // The helper starts tools of macOS, which get its limits.
        #[cfg(target_os = "macos")]
        arcforge_platform_macos::with_usual_open_files(&mut command);
        let mut child = command.spawn()?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| std::io::Error::other(DISCONNECTED))?;
        let list = Arc::new(Listing::default());
        let published = Arc::downgrade(&list);
        let (tx, replies) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("archive-folder-replies".into())
            .spawn(move || listen(stdout, tx, list))?;
        *lock(&LIST) = published;
        let input = Arc::new(Mutex::new(child.stdin.take()));
        #[cfg(target_os = "macos")]
        {
            *lock(&INPUT) = Arc::downgrade(&input);
        }
        Ok(Self {
            child,
            input,
            replies,
        })
    }

    fn request(&mut self, message: Value, check: Check<'_>) -> Result<Value, String> {
        self.request_with(message, check, &|_, _| {})
    }

    fn request_with(
        &mut self,
        message: Value,
        check: Check<'_>,
        report: Report<'_>,
    ) -> Result<Value, String> {
        check()?;
        write(&self.input, &message)?;
        let mut stopped = None;
        loop {
            let reply = match self.replies.recv_timeout(POLL) {
                Ok(value) if value.get("progress").is_some() => {
                    let row = &value["progress"];
                    if let (Some(done), Some(total)) = (row[0].as_u64(), row[1].as_u64())
                        && stopped.is_none()
                    {
                        report(done, total);
                    }
                    Err(mpsc::RecvTimeoutError::Timeout)
                }
                reply => reply,
            };
            match reply {
                Ok(value) => {
                    // Drain the response even after cancellation. A late
                    // successful open must release the new view, not leave
                    // it registered or show it to the next caller.
                    if let Some(error) = stopped.or_else(|| check().err()) {
                        if let Some(key) = key(&value)
                            && value["reused"] != true
                        {
                            self.close(&key, false)?;
                        }
                        return Err(error);
                    }
                    return match value["error"].as_str() {
                        // Its caller asks the user.
                        Some(error) if value["busy"] != true => Err(error.to_owned()),
                        _ => Ok(value),
                    };
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(DISCONNECTED.to_owned()),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if stopped.is_none()
                        && let Err(error) = check()
                    {
                        write(&self.input, &json!({"cancel": true}))?;
                        stopped = Some(error);
                    }
                }
            }
        }
    }

    fn close(&mut self, key: &MountKey, force: bool) -> Result<FolderClose, String> {
        let result = self.request(json!({"close": key.id, "force": force}), &|| Ok(()))?;
        if let Some(reason) = result["error"].as_str() {
            return Ok(FolderClose::Busy(reason.to_owned()));
        }
        if result["closed"] != key.id {
            return Err(STALE.into());
        }
        Ok(FolderClose::Closed)
    }

    fn show(&mut self, key: &MountKey, check: Check<'_>) -> Result<(), String> {
        let result = self.request(json!({"show": key.id}), check)?;
        result["error"].as_str().map_or(Ok(()), |e| Err(e.into()))
    }
}

fn acquire(check: Check<'_>) -> Result<MutexGuard<'static, Option<Client>>, String> {
    loop {
        check()?;
        match CLIENT.try_lock() {
            Ok(mut guard) => {
                if let Some(client) = guard.as_mut()
                    && client
                        .child
                        .try_wait()
                        .map_err(|e| e.to_string())?
                        .is_some()
                {
                    *guard = None;
                }
                return Ok(guard);
            }
            Err(TryLockError::WouldBlock) => std::thread::sleep(POLL),
            Err(TryLockError::Poisoned(_)) => return Err(DISCONNECTED.into()),
        }
    }
}

pub(super) fn open(
    path: &Path,
    expected: Option<(&str, Option<&str>)>,
    check: Check<'_>,
    report: Report<'_>,
) -> Result<u64, String> {
    let (revision, interpretation) = expected.ok_or("Open the archive before opening a folder.")?;
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    let path = path
        .to_str()
        .ok_or("ArcForge cannot open an archive with this path as a folder.")?;
    #[cfg(target_os = "macos")]
    let quitting = QUITTING.load(Ordering::Relaxed);
    #[cfg(target_os = "macos")]
    let check = &|| {
        if QUITTING.load(Ordering::Relaxed) != quitting {
            return Err("The folder was not opened, because ArcForge was about to quit.".into());
        }
        check()
    };
    let mut guard = acquire(check)?;
    let client = match guard.as_mut() {
        Some(client) => client,
        None => guard.insert(Client::start().map_err(|e| e.to_string())?),
    };
    let result = client.request_with(
        json!({
            "open": path, "revision": revision, "interpretation": interpretation, "watch": true
        }),
        check,
        report,
    )?;
    if let Some(error) = result["error"].as_str() {
        return Err(error.to_owned());
    }
    let folder = key(&result).ok_or(DISCONNECTED)?;
    if let Some(list) = lock(&LIST).upgrade() {
        let origin = FolderOrigin {
            path: path.into(),
            revision: revision.to_owned(),
        };
        list.opened(folder.id, origin);
    }
    #[cfg(target_os = "macos")]
    dismiss(Path::new(path));
    if let Err(error) = client.show(&folder, check) {
        // It was open before this request.
        if result["reused"] != true {
            client.close(&folder, false)?;
        }
        return Err(error);
    }
    result["omitted"]
        .as_u64()
        .ok_or_else(|| DISCONNECTED.into())
}

pub(super) fn check(key: &MountKey, check: Check<'_>) -> Result<(), String> {
    let rows = acquire(check)?
        .as_mut()
        .ok_or(STALE)?
        .request(json!({"list":true}), check)?;
    if listing(&rows["folders"]).is_some_and(|rows| rows.iter().any(|r| r.key == *key)) {
        Ok(())
    } else {
        Err(STALE.into())
    }
}

pub(super) fn show(key: &MountKey, check: Check<'_>) -> Result<(), String> {
    acquire(check)?.as_mut().ok_or(STALE)?.show(key, check)
}

pub(super) fn close(key: &MountKey, force: bool) -> Result<FolderClose, String> {
    acquire(&|| Ok(()))?
        .as_mut()
        .ok_or(STALE)?
        .close(key, force)
}

/// The programs that wait for this file get an error.
#[cfg(target_os = "macos")]
pub(super) fn stop_read(key: &MountKey, entry: u64) {
    if let Some(input) = lock(&INPUT).upgrade() {
        let _ = write(&input, &json!({"stop": key.id, "entry": entry}));
    }
}

/// The folders that a program uses or, as far as ArcForge can tell, may use.
/// The user is about to quit, so a folder that still opens gives way.
#[cfg(target_os = "macos")]
pub(super) fn users() -> Vec<FolderUser> {
    QUITTING.fetch_add(1, Ordering::Relaxed);
    let until = Instant::now() + Duration::from_secs(5);
    let patient = || {
        if Instant::now() < until {
            Ok(())
        } else {
            Err(DISCONNECTED.to_owned())
        }
    };
    // The helper gives up on a slow volume by itself.
    let reply = acquire(&patient).and_then(|mut guard| match guard.as_mut() {
        Some(client) => client.request(json!({"users": true}), &|| Ok(())),
        None => Ok(json!({"users": []})),
    });
    reply
        .ok()
        .and_then(|reply| known_users(&reply["users"]))
        .unwrap_or_else(|| {
            // A helper that is gone has no folders either.
            let unknown = |row: MountedArchive| FolderUser {
                label: row.label,
                program: None,
            };
            snapshot().into_iter().map(unknown).collect()
        })
}

#[cfg(target_os = "macos")]
fn known_users(rows: &Value) -> Option<Vec<FolderUser>> {
    let row = |(label, program)| FolderUser { label, program };
    let rows: Vec<(String, Option<String>)> = serde_json::from_value(rows.clone()).ok()?;
    Some(rows.into_iter().map(row).collect())
}

pub(crate) fn shutdown() {
    // All windows have closed. Drop stdin even if a large folder takes
    // longer to finish removing. The helper also receives EOF on a crash.
    let Ok(mut guard) = CLIENT.try_lock() else {
        return;
    };
    if let Some(mut client) = guard.take() {
        drop(lock(&client.input).take());
        let until = Instant::now() + Duration::from_secs(10);
        while let Ok(None) = client.child.try_wait() {
            if Instant::now() >= until {
                break;
            }
            std::thread::sleep(POLL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_interrupts_a_reopen_queued_behind_another_window() {
        use std::cell::Cell;
        let _busy = CLIENT.lock().unwrap();
        let polls = Cell::new(0);
        let token = || {
            polls.set(polls.get() + 1);
            if polls.get() > 1 {
                Err("Stopped".to_owned())
            } else {
                Ok(())
            }
        };
        let folder = MountKey {
            id: 21,
            path: r"C:\Archives\Example.zip".into(),
        };
        assert_eq!(check(&folder, &token), Err("Stopped".to_owned()));
        assert_eq!(polls.get(), 2);
    }

    #[test]
    fn listing_and_command_replies_do_not_consume_each_other() {
        let list = Arc::new(Listing::default());
        let (tx, rx) = mpsc::sync_channel(2);
        let folder = std::env::temp_dir();
        let rows = json!({"snapshot":[
            {"id":42, "path":folder.join("Café.zip"), "label":"Café.zip"},
            {"id":37, "path":folder.join("A.zip"), "label":"A.zip"}
        ]});
        let reply = json!({"closed": 99});
        let read = json!({"id":42, "entry":7, "name":"Late.txt", "decoded":5, "total":9});
        // A folder can be gone before its last read is reported.
        let gone = json!({"id":43, "entry":1, "name":"Old.txt", "decoded":0, "total":0});
        let reads = json!({ "reads": [read, gone] });
        let changed = json!({"changed":
            {"label":"Old.zip", "path":r"/Archives/Old.zip", "replaced":true}});
        let frames = format!("{rows}\n{reads}\n{changed}\n{reply}\n");
        listen(frames.as_bytes(), tx, list.clone());
        assert_eq!(rx.into_iter().collect::<Vec<_>>(), vec![reply]);
        let visible = list.rows();
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[0].key.id, 37);
        assert_eq!(visible[0].read, None);
        assert_eq!(visible[1].label, "Café.zip");
        assert_eq!(visible[1].read.as_ref().unwrap().name, "Late.txt");
        #[cfg(target_os = "macos")]
        {
            let path = Path::new("/Archives/Old.zip");
            let noted = |rows: Vec<ChangedFolder>| rows.iter().any(|row| row.path == path);
            assert!(noted(super::changed()));
            dismiss(path);
            assert!(!noted(super::changed()));
        }
    }

    #[test]
    fn a_folder_keeps_the_origin_that_this_program_opened() {
        let list = Listing::default();
        let origin = |n: u64| FolderOrigin {
            path: format!("/archives/{n}.zip").into(),
            revision: n.to_string(),
        };
        for n in 1..=100 {
            list.opened(n, origin(n));
        }
        list.opened(99, origin(7));
        assert!(lock(&list.origins).len() <= 2 * super::super::MAX_FOLDERS);
        let path = std::env::temp_dir();
        let rows = json!([
            {"id":99, "path":path.join("A.zip"), "label":"A.zip"},
            {"id":1, "path":path.join("B.zip"), "label":"B.zip"}
        ]);
        *lock(&list.folders) = listing(&rows).unwrap();
        let rows = list.rows();
        assert_eq!(rows[0].origin, Some(origin(7)));
        assert_eq!(rows[1].origin, None);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_folder_without_an_answer_may_be_in_use() {
        let rows = json!([["One.zip", "cp"], ["Two.zip", null]]);
        let users = known_users(&rows).unwrap();
        assert_eq!(users[0].program.as_deref(), Some("cp"));
        assert_eq!(users[1].program, None);
        assert_eq!(users[1].label, "Two.zip");
        // An error has no list.
        assert!(known_users(&json!({"error": "Defect"})["users"]).is_none());
    }

    #[test]
    fn an_invalid_folder_cannot_partially_replace_the_menu() {
        assert!(
            listing(&json!([
                {"id":1, "path":r"C:\Archives\A.zip", "label":"A.zip"},
                {"id":2, "path":r"..\A.zip", "label":"A.zip"}
            ]))
            .is_none()
        );
        assert!(key(&json!({"id":0, "path":r"C:\Archives"})).is_none());
    }
}
