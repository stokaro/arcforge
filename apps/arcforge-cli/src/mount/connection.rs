//! A foreground afc command owns exactly one connection. Keep its detach
//! handle accessible to the CLI's emergency shutdown thread. That path
//! terminates the process without running Rust destructors.

use std::io;
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::Duration;

use fuser::{Session, SessionUnmounter};

use super::{Folder, MountPoint, options};

static ACTIVE: Mutex<Option<(SessionUnmounter, MountPoint)>> = Mutex::new(None);

pub(crate) fn detach() -> io::Result<()> {
    let mut slot = ACTIVE.lock().unwrap_or_else(|error| error.into_inner());
    if let Some((mut unmount, _point)) = slot.take() {
        // Detach before the guard tries to remove the empty mount point.
        unmount.unmount()?;
    }
    Ok(())
}

pub(super) struct Connection(mpsc::Receiver<io::Result<()>>);

impl Connection {
    pub fn start(folder: Folder, point: MountPoint) -> io::Result<Self> {
        let mut slot = ACTIVE.lock().unwrap_or_else(|error| error.into_inner());
        if slot.is_some() {
            return Err(io::Error::other("A mount is already active."));
        }
        let mut session = Session::new(folder, &point.path, &options())?;
        let unmount = session.unmount_callable();
        let (sender, finished) = mpsc::channel();
        // Keep the callable and run the session directly. Session::spawn
        // moves its mount into the background handle instead.
        thread::Builder::new()
            .name("afc-folder".into())
            .spawn(move || {
                let _ = sender.send(session.run());
            })?;
        *slot = Some((unmount, point));
        Ok(Self(finished))
    }

    pub fn wait(&self, delay: Duration) -> Option<io::Result<()>> {
        match self.0.recv_timeout(delay) {
            Ok(result) => Some(result),
            Err(mpsc::RecvTimeoutError::Disconnected) => Some(Err(io::Error::other(
                "The FUSE reader stopped unexpectedly.",
            ))),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
        }
    }

    pub fn finish(self) -> io::Result<()> {
        detach()?;
        // A file descriptor or a working directory can keep a detached
        // volume alive. Match fuser's bounded wait, even for these clients.
        self.wait(Duration::from_secs(5)).unwrap_or_else(|| {
            Err(io::Error::new(
                io::ErrorKind::ResourceBusy,
                "The detached folder is still in use.",
            ))
        })
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = detach();
    }
}
