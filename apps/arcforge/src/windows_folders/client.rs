//! The desktop and its provider communicate over a private pair of pipes.
//! Only worker threads call the provider. Menus read a separate snapshot.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError, Weak, mpsc};
use std::time::{Duration, Instant};

use arcforge_platform_fs::archive_folders::{MountKey, MountedArchive};
use serde_json::{Value, json};

const DISCONNECTED: &str = "The archive folder helper stopped. Open the archive folder again.";
const STALE: &str = "The archive folder is no longer open.";
const POLL: Duration = Duration::from_millis(100);
type Listing = Mutex<Vec<MountedArchive>>;
type Check<'a> = &'a dyn Fn() -> Result<(), String>;
type Report<'a> = &'a dyn Fn(u64, u64);

static CLIENT: Mutex<Option<Client>> = Mutex::new(None);
// The reader owns its snapshot. A crashed helper disappears from the menu
// even if no further command is sent, and cannot overwrite a new session.
static LIST: Mutex<Weak<Listing>> = Mutex::new(Weak::new());

pub(super) fn snapshot() -> Vec<MountedArchive> {
    let list = LIST.lock().unwrap_or_else(|e| e.into_inner()).upgrade();
    list.map(|list| list.lock().unwrap_or_else(|e| e.into_inner()).clone())
        .unwrap_or_default()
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
            })
        })
        .collect::<Option<_>>()?;
    list.sort_by(|a, b| a.label.cmp(&b.label).then(a.key.id.cmp(&b.key.id)));
    Some(list)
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
            *current.lock().unwrap_or_else(|e| e.into_inner()) = changed;
        } else if tx.send(value).is_err() {
            break;
        }
    }
}

struct Client {
    child: Child,
    replies: mpsc::Receiver<Value>,
}

impl Client {
    fn start() -> std::io::Result<Self> {
        let mut child = Command::new(std::env::current_exe()?)
            .arg("--archive-folder-helper")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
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
        *LIST.lock().unwrap_or_else(|e| e.into_inner()) = published;
        Ok(Self { child, replies })
    }

    fn send(&mut self, message: Value) -> Result<(), String> {
        let bytes = serde_json::to_vec(&message).map_err(|e| e.to_string())?;
        if bytes.len() as u64 >= super::MAX_REQUEST {
            return Err("The archive path is too long.".into());
        }
        let input = self.child.stdin.as_mut().ok_or(DISCONNECTED)?;
        input
            .write_all(&bytes)
            .and_then(|()| input.write_all(b"\n"))
            .and_then(|()| input.flush())
            .map_err(|_| DISCONNECTED.to_owned())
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
        self.send(message)?;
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
                        if let Some(key) = key(&value) {
                            self.close(&key)?;
                        }
                        return Err(error);
                    }
                    if let Some(error) = value["error"].as_str() {
                        return Err(error.to_owned());
                    }
                    return Ok(value);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(DISCONNECTED.to_owned()),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if stopped.is_none()
                        && let Err(error) = check()
                    {
                        self.send(json!({"cancel": true}))?;
                        stopped = Some(error);
                    }
                }
            }
        }
    }

    fn close(&mut self, key: &MountKey) -> Result<(), String> {
        let result = self.request(json!({"close": key.id}), &|| Ok(()))?;
        if result["closed"] != key.id {
            return Err(STALE.into());
        }
        Ok(())
    }

    fn show(&mut self, key: &MountKey, check: Check<'_>) -> Result<(), String> {
        self.request(json!({"show": key.id}), check)?;
        Ok(())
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
        .ok_or("The archive path cannot be passed to Windows.")?;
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
    let folder = key(&result).ok_or(DISCONNECTED)?;
    if let Err(error) = client.show(&folder, check) {
        client.close(&folder)?;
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

pub(super) fn close(key: &MountKey) -> Result<(), String> {
    acquire(&|| Ok(()))?.as_mut().ok_or(STALE)?.close(key)
}

pub(crate) fn shutdown() {
    // All windows have closed. Drop stdin even if a large folder takes
    // longer to finish removing. The helper also receives EOF on a crash.
    let Ok(mut guard) = CLIENT.try_lock() else {
        return;
    };
    if let Some(mut client) = guard.take() {
        drop(client.child.stdin.take());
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
        let rows = json!({"snapshot":[
            {"id":42, "path":r"C:\Archives\Café.zip", "label":"Café.zip"},
            {"id":37, "path":r"C:\Archives\A.zip", "label":"A.zip"}
        ]});
        let reply = json!({"closed": 99});
        let frames = format!("{rows}\n{reply}\n");
        listen(frames.as_bytes(), tx, list.clone());
        assert_eq!(rx.into_iter().collect::<Vec<_>>(), vec![reply]);
        let visible = list.lock().unwrap();
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[0].key.id, 37);
        assert_eq!(visible[1].label, "Café.zip");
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
