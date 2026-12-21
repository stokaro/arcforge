//! Windows Cloud Files boundary for the out-of-process archive reader.
//! A single helper owns one registration. No archive parser runs in Explorer.

mod access;
mod members;
mod read;
mod registration;

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use windows_api::Win32::System::Com::CoCreateGuid;

use self::registration::Registration;

/// Entry numbers are opaque for Windows. The source maps them back to its
/// checked archive listing, including hard link targets.
pub struct Entry {
    pub id: u64,
    pub name: String,
    /// None identifies a directory. Empty files have Some(0).
    pub size: Option<u64>,
    pub modified: Option<i64>,
}

/// Each request has an independent, monotonic cancellation flag.
pub trait Source: Send + Sync + 'static {
    fn current(&self) -> bool;
    fn children(&self, parent: u64) -> io::Result<Vec<Entry>>;
    fn read(
        &self,
        id: u64,
        offset: u64,
        count: usize,
        canceled: Arc<AtomicBool>,
    ) -> io::Result<Vec<u8>>;
}

#[derive(Clone, Debug)]
pub struct Folder {
    pub id: u64,
    pub label: String,
    pub path: PathBuf,
}

struct View {
    folder: Folder,
    source: Arc<dyn Source>,
}

/// Use on the helper's command thread. Cloud callbacks own references to
/// active sources, never the surrounding desktop window or its handles.
pub struct Root {
    active: BTreeMap<u64, View>,
    registration: Registration,
}

impl Root {
    pub fn start() -> io::Result<Self> {
        Ok(Self {
            active: BTreeMap::new(),
            registration: Registration::start()?,
        })
    }

    pub fn folders(&self) -> impl Iterator<Item = &Folder> {
        self.active.values().map(|view| &view.folder)
    }

    pub fn open(
        &mut self,
        label: &str,
        source: Arc<dyn Source>,
        canceled: &dyn Fn() -> bool,
    ) -> io::Result<Folder> {
        members::validate(label)?;
        // SAFETY: the OS generates a new identifier with no caller buffers.
        let id = unsafe { CoCreateGuid()? }.to_u128() as u64;
        if id == 0 || self.active.contains_key(&id) {
            return Err(io::Error::other("Could not allocate an archive folder."));
        }
        let base = self.registration.path();
        let mut path = base.join(label);
        for n in 2..=1000 {
            if !path.try_exists()? {
                break;
            }
            path = base.join(format!("{label} ({n})"));
        }
        let folder = Folder {
            id,
            label: label.to_owned(),
            path,
        };
        let session = self.registration.state();
        session.attach(id, source.clone());
        let build = members::publish(base, &folder, source.as_ref(), canceled).and_then(|()| {
            if canceled() || !source.current() {
                Err(io::Error::other(
                    "The archive changed or opening was canceled.",
                ))
            } else {
                Ok(())
            }
        });
        if let Err(error) = build {
            session.detach(id);
            let _ = members::remove(&folder.path, id);
            return Err(error);
        }
        self.active.insert(
            id,
            View {
                folder: folder.clone(),
                source,
            },
        );
        Ok(folder)
    }

    pub fn close(&mut self, id: u64) -> io::Result<()> {
        let view = self.active.get(&id).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "The archive folder is no longer open.",
            )
        })?;
        self.registration.state().detach(id);
        members::remove(&view.folder.path, id)?;
        self.active.remove(&id);
        Ok(())
    }

    pub fn check_sources(&mut self) {
        let stale: Vec<_> = self
            .active
            .iter()
            .filter(|(_, v)| !v.source.current())
            .map(|(&id, _)| id)
            .collect();
        for id in stale {
            // A remaining handle can temporarily prevent deletion. Detach
            // immediately and retry on the next poll.
            let _ = self.close(id);
        }
    }

    pub fn stop(mut self) -> io::Result<()> {
        let mut result = Ok(());
        for id in self.active.keys().copied().collect::<Vec<_>>() {
            if let Err(error) = self.close(id) {
                result = Err(error);
            }
        }
        let stopped = self.registration.stop();
        result.and(stopped)
    }
}

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}
