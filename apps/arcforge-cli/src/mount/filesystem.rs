//! FUSE callbacks. The kernel never receives a host path or a write handle.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fuser::{
    Errno, FileHandle, FileType, Filesystem, FopenFlags, Generation, INodeNo, InitFlags,
    KernelConfig, LockOwner, OpenAccMode, OpenFlags, ReplyAttr, ReplyData, ReplyDirectory,
    ReplyDirectoryPlus, ReplyEmpty, ReplyEntry, ReplyOpen, ReplyStatfs, Request, RequestId,
};

use super::activity::Activity;
use super::decoder::Decoder;
use super::stream::Streams;
use super::volume::{File, READERS, Volume};

const TTL: Duration = Duration::from_secs(1);

pub(super) struct Folder {
    source: Arc<Volume>,
    activity: Arc<Activity>,
    decoder: Decoder,
    streams: Arc<Streams>,
    next: AtomicU64,
    files: Mutex<HashMap<u64, Arc<File>>>,
}

impl Folder {
    pub fn new(source: Arc<Volume>, activity: Arc<Activity>) -> io::Result<Self> {
        Ok(Self {
            decoder: Decoder::new(READERS)?,
            streams: Arc::default(),
            source,
            activity,
            next: AtomicU64::new(1),
            files: Mutex::default(),
        })
    }

    fn file(&self, ino: INodeNo, handle: FileHandle) -> Result<Arc<File>, Errno> {
        self.files
            .lock()
            .map_err(|_| Errno::EIO)?
            .get(&handle.0)
            .filter(|file| file.ino == ino)
            .cloned()
            .ok_or(Errno::EBADF)
    }

    fn open_read(
        &self,
        ino: INodeNo,
        request_id: RequestId,
        flags: OpenFlags,
    ) -> Result<FileHandle, Errno> {
        if flags.acc_mode() != OpenAccMode::O_RDONLY {
            return Err(Errno::EROFS);
        }
        let request = self.activity.begin(request_id.0)?;
        let file = self.source.open_file(ino, &request.cancel)?;
        let key = self
            .next
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |key| {
                key.checked_add(1)
            })
            .map_err(|_| Errno::EMFILE)?;
        let mut files = self.files.lock().map_err(|_| Errno::EIO)?;
        self.activity.opened()?;
        files.insert(key, Arc::new(file));
        Ok(FileHandle(key))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        self.activity.stop();
    }
}

impl Filesystem for Folder {
    fn init(&mut self, _req: &Request, config: &mut KernelConfig) -> io::Result<()> {
        // Request each optional capability independently on older kernels.
        let _ = config.add_capabilities(InitFlags::FUSE_PARALLEL_DIROPS);
        if config
            .add_capabilities(InitFlags::FUSE_DO_READDIRPLUS)
            .is_ok()
        {
            let _ = config.add_capabilities(InitFlags::FUSE_READDIRPLUS_AUTO);
        }
        Ok(())
    }

    fn interrupt(&self, _req: &Request, id: RequestId) -> Result<(), Errno> {
        self.activity.interrupt(id.0)?;
        self.decoder.interrupt(id.0);
        Ok(())
    }

    fn lookup(&self, req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEntry) {
        let attr = self
            .activity
            .begin(req.request_id().0)
            .and_then(|request| self.source.lookup_attr(parent, name, &request.cancel));
        match attr {
            Ok(attr) => reply.entry(&TTL, &attr, Generation(0)),
            Err(error) => reply.error(error),
        }
    }

    fn getattr(&self, _req: &Request, ino: INodeNo, _fh: Option<FileHandle>, reply: ReplyAttr) {
        match self.activity.touch().and_then(|()| self.source.attr(ino)) {
            Ok(attr) => reply.attr(&TTL, &attr),
            Err(error) => reply.error(error),
        }
    }

    fn readlink(&self, _req: &Request, ino: INodeNo, reply: ReplyData) {
        match self.activity.touch().and_then(|()| self.source.link(ino)) {
            Ok(target) => reply.data(target.as_bytes()),
            Err(error) => reply.error(error),
        }
    }

    fn opendir(&self, _req: &Request, ino: INodeNo, _flags: OpenFlags, reply: ReplyOpen) {
        let result = self.source.attr(ino).and_then(|attr| {
            if attr.kind != FileType::Directory {
                return Err(Errno::ENOTDIR);
            }
            self.activity.opened()
        });
        match result {
            Ok(()) => reply.opened(FileHandle(0), FopenFlags::empty()),
            Err(error) => reply.error(error),
        }
    }

    fn readdir(
        &self,
        _req: &Request,
        ino: INodeNo,
        _fh: FileHandle,
        offset: u64,
        mut reply: ReplyDirectory,
    ) {
        let result = self.activity.touch().and_then(|()| {
            self.source.list(ino, offset, |attr, next, name| {
                reply.add(attr.ino, next, attr.kind, name)
            })
        });
        match result {
            Ok(()) => reply.ok(),
            Err(error) => reply.error(error),
        }
    }

    fn readdirplus(
        &self,
        _req: &Request,
        ino: INodeNo,
        _fh: FileHandle,
        offset: u64,
        mut reply: ReplyDirectoryPlus,
    ) {
        let result = self.activity.touch().and_then(|()| {
            self.source.list(ino, offset, |attr, next, name| {
                reply.add(attr.ino, next, name, &TTL, attr, Generation(0))
            })
        });
        match result {
            Ok(()) => reply.ok(),
            Err(error) => reply.error(error),
        }
    }

    fn releasedir(
        &self,
        _req: &Request,
        _ino: INodeNo,
        _fh: FileHandle,
        _flags: OpenFlags,
        reply: ReplyEmpty,
    ) {
        self.activity.released();
        reply.ok();
    }

    fn open(
        &self,
        req: &Request,
        ino: INodeNo,
        flags: OpenFlags,
        _kill_suid_gid: bool,
        reply: ReplyOpen,
    ) {
        match self.open_read(ino, req.request_id(), flags) {
            // Every read must reach the source check after a replacement.
            Ok(fh) => reply.opened(fh, FopenFlags::FOPEN_DIRECT_IO),
            Err(error) => reply.error(error),
        }
    }

    fn read(
        &self,
        req: &Request,
        ino: INodeNo,
        fh: FileHandle,
        offset: u64,
        size: u32,
        _flags: OpenFlags,
        _owner: Option<LockOwner>,
        reply: ReplyData,
    ) {
        let request = match self.activity.begin(req.request_id().0) {
            Ok(request) => request,
            Err(error) => return reply.error(error),
        };
        let file = match self.file(ino, fh) {
            Ok(file) => file,
            Err(error) => return reply.error(error),
        };
        let direct = file.is_direct();
        let lane = file.lane();
        let source = Arc::clone(&self.source);
        let streams = Arc::clone(&self.streams);
        let cancel = request.cancel.clone();
        let answer = move |start: Result<(), Errno>| match start
            .and_then(|()| streams.read(&source, &file, offset, size, &cancel))
        {
            Ok(data) if file.protected => reply.data(&zeroize::Zeroizing::new(data)),
            Ok(data) => reply.data(&data),
            Err(error) => reply.error(error),
        };
        if direct {
            answer(Ok(()));
        } else {
            self.decoder.submit(request, lane, answer);
        }
    }

    fn release(
        &self,
        _req: &Request,
        _ino: INodeNo,
        fh: FileHandle,
        _flags: OpenFlags,
        _owner: Option<LockOwner>,
        _flush: bool,
        reply: ReplyEmpty,
    ) {
        let mut files = self.files.lock().unwrap_or_else(|error| error.into_inner());
        if files.remove(&fh.0).is_some() {
            self.activity.released();
        }
        reply.ok();
    }

    fn statfs(&self, _req: &Request, _ino: INodeNo, reply: ReplyStatfs) {
        reply.statfs(
            self.source.disk_bytes.div_ceil(4096),
            0,
            0,
            self.source.entries,
            0,
            4096,
            255,
            4096,
        );
    }
}
