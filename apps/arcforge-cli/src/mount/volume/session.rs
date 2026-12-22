//! All requests in a mount share one set of provider handles. Only a
//! verified move may replace it. A stale session cannot resume on new data.
use super::nested::Nested;
use super::relocation::Pin;
use super::{
    Arc, ArchiveError, CancellationToken, Errno, File, FileAttr, INodeNo, Member, OsStr, Path,
    RwLock, View,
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
    nested: Nested,
    pin: Option<Pin>,
    label: Option<crate::mount::Label>,
}

impl Active {
    fn original_free(&self) -> bool {
        self.pin.as_ref().is_none_or(Pin::original_free)
    }

    fn follow(&mut self, cancel: &CancellationToken) -> Option<()> {
        let pin = self.pin.as_mut()?;
        let path = pin.moved_to()?;
        let generation = self.view.generation.checked_add(1)?;
        let next = View::open(&path, cancel, generation, None).ok()?;
        if !next.single
            || self.view.interpretation != next.interpretation
            || !self.view.index.same_listing(&next.index)
            || self.nested.follow(&path, cancel).is_none()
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
        Self::start(path, view, pin, cancel)
    }

    pub fn open_protected(
        path: &Path,
        cancel: &CancellationToken,
        password: &super::ArchivePassword,
    ) -> Result<Self, ArchiveError> {
        let view = View::open(path, cancel, 0, Some(password))?;
        // Never transfer a one-time grant to a reopened archive.
        Self::start(path, view, None, cancel)
    }

    fn start(
        path: &Path,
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
                nested: Nested::new(path),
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

    /// One shared lock per request.
    fn access<T>(
        &self,
        mut operation: impl FnMut(&View, &Nested) -> Result<T, Errno>,
    ) -> Result<T, Errno> {
        self.follow_moves(|| {
            let read = self.active.read().map_err(|_| Errno::EIO)?;
            let active = read.as_ref().ok_or(Errno::ESTALE)?;
            let result = match active.original_free() {
                true => operation(&active.view, &active.nested),
                false => Err(Errno::ESTALE),
            };
            Ok((active.view.generation, result))
        })
    }

    /// Work on the archive or nested folder of an inode without the lock.
    /// A move, and with it every other request, would otherwise have to
    /// wait for a long decode.
    pub(in crate::mount) fn unlocked<T>(
        &self,
        ino: INodeNo,
        mut operation: impl FnMut(&View) -> Result<T, Errno>,
    ) -> Result<T, Errno> {
        self.follow_moves(|| {
            let (root, child) = {
                let read = self.active.read().map_err(|_| Errno::EIO)?;
                let active = read.as_ref().ok_or(Errno::ESTALE)?;
                let child = match active.original_free() {
                    true => active.nested.child(&active.view, ino),
                    false => Err(Errno::ESTALE),
                };
                (Arc::clone(&active.view), child)
            };
            let result = child.and_then(|child| {
                let result = operation(child.as_ref().map_or(&root, |child| child.view()))?;
                // The mount may have ended meanwhile.
                let read = self.active.read().map_err(|_| Errno::EIO)?;
                read.as_ref().ok_or(Errno::ESTALE).and(Ok(result))
            });
            Ok((root.generation, result))
        })
    }

    // A move serializes the rebuild, with a single retry for requests that
    // raced with it. An observed ambiguity permanently invalidates the
    // mount, even if a path is restored.
    fn follow_moves<T>(
        &self,
        mut request: impl FnMut() -> Result<(u64, Result<T, Errno>), Errno>,
    ) -> Result<T, Errno> {
        for attempt in 0..=1 {
            if self.cancel.is_cancelled() {
                return Err(Errno::EINTR);
            }
            let generation = match request()? {
                (generation, Err(Errno::ESTALE)) => generation,
                (_, result) => return result,
            };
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
        let result = self.access(|v, _| v.check_source());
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
        self.lookup_attr(parent, name, &self.cancel).map(|a| a.ino)
    }

    pub fn lookup_attr(
        &self,
        parent: INodeNo,
        name: &OsStr,
        cancel: &CancellationToken,
    ) -> Result<FileAttr, Errno> {
        self.access(|v, nested| nested.lookup(v, parent, name, cancel))
    }

    pub fn attr(&self, ino: INodeNo) -> Result<FileAttr, Errno> {
        self.access(|v, nested| nested.at(v, ino)?.attr())
    }

    pub fn link(&self, ino: INodeNo) -> Result<String, Errno> {
        self.access(|v, nested| nested.at(v, ino)?.link())
    }

    pub fn list(
        &self,
        ino: INodeNo,
        offset: u64,
        mut full: impl FnMut(&FileAttr, u64, &str) -> bool,
    ) -> Result<(), Errno> {
        // View::list checks freshness before the first callback. It can
        // never return ESTALE once it has emitted part of this page.
        self.access(|v, nested| nested.at(v, ino)?.list(offset, &mut full))
    }

    pub fn open_file(&self, ino: INodeNo, cancel: &CancellationToken) -> Result<File, Errno> {
        self.access(|v, nested| nested.at(v, ino)?.open(cancel))
    }

    pub fn read(
        &self,
        file: &File,
        offset: u64,
        size: u32,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, Errno> {
        self.unlocked(file.ino, |view| view.read(file, offset, size, cancel))
    }

    /// Whether the cache can serve this file at once.
    pub fn has_copy(&self, file: &File) -> Result<bool, Errno> {
        self.unlocked(file.ino, |view| {
            Ok(view.public_files()?.decoded.holds(file.entry))
        })
    }

    /// Decode a file for a program that reads it in order. A move of the
    /// archive starts the decode again, each time with a new `sink`.
    pub fn stream<W: std::io::Write>(
        &self,
        member: Member,
        cancel: &CancellationToken,
        mut sink: impl FnMut() -> W,
    ) -> Result<(), Errno> {
        self.unlocked(member.ino, |view| view.stream(member, cancel, &mut sink()))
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
