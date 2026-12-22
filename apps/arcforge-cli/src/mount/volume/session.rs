//! All requests in a mount share one set of provider handles. Only a
//! verified move may replace it. A stale session cannot resume on new data.
use super::relocation::Pin;
use super::{
    Arc, ArchiveError, CancellationToken, Errno, File, FileAttr, INodeNo, OsStr, Path, RwLock, View,
};

pub(in crate::mount) struct Volume {
    active: RwLock<Option<Active>>,
    cancel: CancellationToken,
    interpretation: Option<String>,
    revision: String,
    omitted: usize,
    pub disk_bytes: u64,
    pub entries: u64,
}

struct Active {
    view: Arc<View>,
    pin: Option<Pin>,
    label: Option<crate::mount::Label>,
}

impl Active {
    fn follow(&mut self, cancel: &CancellationToken) -> Option<()> {
        let pin = self.pin.as_mut()?;
        let path = pin.moved_to()?;
        let generation = self.view.generation.checked_add(1)?;
        let next = View::open(&path, cancel, generation, None).ok()?;
        if !next.single
            || self.view.interpretation != next.interpretation
            || !self.view.index.same_listing(&next.index)
            || !pin.confirm(&path)
            || next.check_source().is_err()
        {
            return None;
        }
        // Keep the inode numbers and cookies, but no cached members or
        // readers opened against the old name.
        self.view = Arc::new(next);
        if let Some(label) = &self.label {
            let _ = label.update(&path);
        }
        Some(())
    }
}

impl Volume {
    pub fn open(path: &Path, cancel: &CancellationToken) -> Result<Self, ArchiveError> {
        let pin = Pin::start(path);
        let view = View::open(path, cancel, 0, None)?;
        Self::start(view, pin, cancel)
    }

    pub fn open_protected(
        path: &Path,
        cancel: &CancellationToken,
        password: &super::ArchivePassword,
    ) -> Result<Self, ArchiveError> {
        let view = View::open(path, cancel, 0, Some(password))?;
        // Never transfer a one-time grant to a reopened archive.
        Self::start(view, None, cancel)
    }

    fn start(
        view: View,
        pin: Option<Pin>,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let pin = pin.filter(|p| view.single && p.attached());
        Ok(Self {
            cancel: cancel.clone(),
            interpretation: view.interpretation.clone(),
            revision: view.index.revision().to_owned(),
            omitted: view.index.omissions().len(),
            entries: view.entries,
            disk_bytes: view.disk_bytes,
            active: RwLock::new(Some(Active {
                view: Arc::new(view),
                pin,
                label: None,
            })),
        })
    }

    pub(in crate::mount) fn attach_label(&self, label: crate::mount::Label) {
        if let Ok(mut active) = self.active.write()
            && let Some(view) = active.as_mut()
        {
            view.label = Some(label);
        }
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }
    pub fn interpretation(&self) -> Option<&str> {
        self.interpretation.as_deref()
    }
    pub fn omitted(&self) -> usize {
        self.omitted
    }

    // A move serializes the rebuild, with a single retry for requests that
    // raced with it. An observed ambiguity permanently invalidates the
    // mount, even if a path is restored. No lock is held during the
    // operation. Otherwise a rebuild, and with it every other request,
    // would have to wait for a long decode.
    pub(in crate::mount) fn access<T>(
        &self,
        mut operation: impl FnMut(&View) -> Result<T, Errno>,
    ) -> Result<T, Errno> {
        for attempt in 0..=1 {
            if self.cancel.is_cancelled() {
                return Err(Errno::EINTR);
            }
            let (view, unmoved) = {
                let read = self.active.read().map_err(|_| Errno::EIO)?;
                let active = read.as_ref().ok_or(Errno::ESTALE)?;
                let unmoved = active.pin.as_ref().is_none_or(Pin::original_free);
                (Arc::clone(&active.view), unmoved)
            };
            if unmoved {
                match operation(&view) {
                    Err(Errno::ESTALE) => {}
                    result => {
                        let active = self.active.read().map_err(|_| Errno::EIO)?;
                        return active.as_ref().ok_or(Errno::ESTALE).and(result);
                    }
                }
            }
            let generation = view.generation;
            drop(view);
            let mut write = self.active.write().map_err(|_| Errno::EIO)?;
            let active = write.as_mut().ok_or(Errno::ESTALE)?;
            if generation == active.view.generation
                && (attempt == 1 || active.follow(&self.cancel).is_none())
            {
                *write = None;
                return Err(if self.cancel.is_cancelled() {
                    Errno::EINTR
                } else {
                    Errno::ESTALE
                });
            }
        }
        Err(Errno::ESTALE)
    }

    pub fn check_source(&self) -> Result<(), Errno> {
        let result = self.access(View::check_source);
        if self.cancel.is_cancelled() {
            Err(Errno::EINTR)
        } else {
            result
        }
    }

    /// The mount token can change during a long reopen. Preserve the
    /// interruption at startup and in the foreground monitoring loop.
    pub fn check_mount(&self) -> Result<(), ArchiveError> {
        self.check_source().map_err(|err| {
            if err == Errno::EINTR {
                ArchiveError::Cancelled
            } else {
                ArchiveError::SourceChanged
            }
        })
    }

    #[cfg(test)]
    pub fn lookup(&self, parent: INodeNo, name: &OsStr) -> Result<INodeNo, Errno> {
        self.access(|v| v.lookup(parent, name))
    }

    pub fn lookup_attr(&self, parent: INodeNo, name: &OsStr) -> Result<FileAttr, Errno> {
        self.access(|v| v.lookup_attr(parent, name))
    }

    pub fn attr(&self, ino: INodeNo) -> Result<FileAttr, Errno> {
        self.access(|v| v.attr(ino))
    }

    pub fn link(&self, ino: INodeNo) -> Result<String, Errno> {
        self.access(|v| v.link(ino).map(str::to_owned))
    }

    pub fn list(
        &self,
        ino: INodeNo,
        offset: u64,
        mut full: impl FnMut(&FileAttr, u64, &str) -> bool,
    ) -> Result<(), Errno> {
        // View::list checks freshness before the first callback. It can
        // never return ESTALE once it has emitted part of this page.
        self.access(|v| v.list(ino, offset, &mut full))
    }

    pub fn open_file(&self, ino: INodeNo, cancel: &CancellationToken) -> Result<File, Errno> {
        self.access(|v| v.open_file(ino, cancel))
    }

    pub fn read(
        &self,
        file: &File,
        offset: u64,
        size: u32,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, Errno> {
        self.access(|v| v.read(file, offset, size, cancel))
    }

    #[cfg(test)]
    pub fn cached_files(&self) -> usize {
        self.active
            .read()
            .unwrap()
            .as_ref()
            .unwrap()
            .view
            .cached_files()
    }
}
