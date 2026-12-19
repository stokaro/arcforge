//! Probe for #881: an archive as a read-only folder through FUSE.
//!
//! ```text
//! arcforge-mount-probe ARCHIVE MOUNTPOINT
//! ```
//!
//! The listing comes from one open of the archive with arcforge-core. A file
//! is read when a program opens it: a stored ZIP member straight from the
//! archive, any other member after the core has decoded and checked it into a
//! private file, which is removed when the file has been closed and evicted,
//! and at unmount at the latest. Unmount with `fusermount3 -u MOUNTPOINT`, or
//! stop the process with SIGINT, SIGTERM or SIGHUP.

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    linux::main()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("This probe needs Linux FUSE.");
    std::process::exit(2);
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::{HashMap, VecDeque};
    use std::ffi::{OsStr, OsString};
    use std::io::{Read, Seek, SeekFrom};
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::process::ExitCode;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use arcforge_core::archive::{
        ArchiveEntry, ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryId,
        EntryKind, EntryLink, EntryPreviewRange, FilenamePolicy, NameState, OpenProgressSink,
        StreamLimits, open_archive, open_entry_preview_range, prepare_entry_preview_range,
        preview_entry,
    };
    use fuser::{
        Config, Errno, FileAttr, FileHandle, FileType, Filesystem, FopenFlags, Generation, INodeNo,
        InitFlags, KernelConfig, LockOwner, MountOption, OpenAccMode, OpenFlags, ReplyAttr,
        ReplyData, ReplyDirectory, ReplyEmpty, ReplyEntry, ReplyOpen, ReplyStatfs, Request,
        RequestId, Session,
    };
    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
    use signal_hook::iterator::Signals;

    /// The archive does not change while it is mounted; a change makes
    /// every later open fail. The kernel may keep names and attributes.
    const TTL: Duration = Duration::from_secs(3600);
    /// Closed members whose decoded copy stays for a program that opens
    /// the same file again, as a thumbnailer and then a viewer do.
    const IDLE_COPIES: usize = 8;
    /// A symbolic link is followed through at most this many other links,
    /// as the kernel does.
    const MAX_LINK_HOPS: usize = 40;

    pub fn main() -> ExitCode {
        let mut args = std::env::args_os().skip(1);
        let (Some(archive), Some(mountpoint), None) = (args.next(), args.next(), args.next())
        else {
            eprintln!("usage: arcforge-mount-probe ARCHIVE MOUNTPOINT");
            return ExitCode::from(2);
        };
        match run(PathBuf::from(archive), PathBuf::from(mountpoint)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("arcforge-mount-probe: {message}");
                ExitCode::FAILURE
            }
        }
    }

    fn run(archive: PathBuf, mountpoint: PathBuf) -> Result<(), String> {
        let started = Instant::now();
        let metadata = std::fs::metadata(&archive).map_err(|e| e.to_string())?;
        let snapshot = open_archive(
            &archive,
            &FilenamePolicy::default(),
            &ArchiveLimits::user_started(),
            &CancellationToken::new(),
        )
        .map_err(|e| format!("cannot open {}: {e}", archive.display()))?;
        let opened = started.elapsed();
        let archive_time = metadata.modified().unwrap_or(UNIX_EPOCH);
        let (nodes, skipped) = build_tree(&snapshot, archive_time);
        let built = started.elapsed() - opened;
        eprintln!(
            "opened {} entries in {} ms, tree of {} nodes in {} ms; {skipped}",
            snapshot.entries.len(),
            opened.as_millis(),
            nodes.len(),
            built.as_millis(),
        );

        let fs = ArchiveFs {
            snapshot,
            nodes,
            uid: (
                rustix::process::getuid().as_raw(),
                rustix::process::getgid().as_raw(),
            ),
            archive_len: metadata.len(),
            handles: Mutex::new(HashMap::new()),
            next_handle: AtomicU64::new(1),
            copies: Mutex::new(Copies::default()),
            pending: Mutex::new(HashMap::new()),
        };
        let mut config = Config::default();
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
        // A slow decode on one thread must not stop listings on the others.
        config.n_threads = Some(4);
        let mut session = Session::new(fs, &mountpoint, &config)
            .map_err(|e| format!("cannot mount on {}: {e}", mountpoint.display()))?;
        let mut unmounter = session.unmount_callable();
        let mut signals = Signals::new([SIGINT, SIGTERM, SIGHUP]).map_err(|e| e.to_string())?;
        let signal_handle = signals.handle();
        std::thread::spawn(move || {
            if signals.forever().next().is_some()
                && let Err(error) = unmounter.unmount()
            {
                eprintln!("unmount failed: {error}");
            }
        });
        eprintln!(
            "mounted at {} after {} ms",
            mountpoint.display(),
            started.elapsed().as_millis()
        );
        let result = session.run().map_err(|e| e.to_string());
        signal_handle.close();
        eprintln!("unmounted");
        result
    }

    enum Body {
        Dir {
            children: Vec<u64>,
            index: HashMap<OsString, u64>,
        },
        File {
            entry: EntryId,
            size: u64,
            encrypted: bool,
        },
        Link {
            target: OsString,
        },
    }

    struct Node {
        name: OsString,
        parent: u64,
        body: Body,
        mtime: SystemTime,
        perm: u16,
    }

    #[derive(Default)]
    struct Skipped {
        unsafe_name: u64,
        undecided_name: u64,
        renamed: u64,
        special: u64,
        escaping_link: u64,
        unreadable_link: u64,
    }

    impl std::fmt::Display for Skipped {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(
                f,
                "left out: {} unsafe names, {} special files, {} links leaving the archive, \
                 {} unreadable links; shown escaped: {} names; renamed: {} duplicates",
                self.unsafe_name,
                self.special,
                self.escaping_link,
                self.unreadable_link,
                self.undecided_name,
                self.renamed,
            )
        }
    }

    fn dir_node(name: OsString, parent: u64, mtime: SystemTime) -> Node {
        Node {
            name,
            parent,
            body: Body::Dir {
                children: Vec::new(),
                index: HashMap::new(),
            },
            mtime,
            perm: 0o555,
        }
    }

    /// Inode numbers are indexes plus one; the root is inode 1.
    fn build_tree(snapshot: &ArchiveSnapshot, default_time: SystemTime) -> (Vec<Node>, Skipped) {
        let mut nodes = vec![dir_node(OsString::new(), 1, default_time)];
        let mut skipped = Skipped::default();
        for entry in &snapshot.entries {
            let text = if entry.name.state == NameState::Resolved {
                entry.name.display.clone()
            } else {
                // A name whose encoding is not decided is shown with its
                // undecodable bytes spelled \xNN, never as raw bytes.
                skipped.undecided_name += 1;
                entry.name.shown()
            };
            let Some(mut parts) = components(&text) else {
                skipped.unsafe_name += 1;
                continue;
            };
            let Some(leaf) = parts.pop() else {
                continue;
            };
            let time = entry_time(entry).unwrap_or(default_time);
            let parent = ensure_dirs(&mut nodes, &parts, default_time, &mut skipped);
            let body = match entry.kind {
                EntryKind::Directory => {
                    let dir = ensure_dir(&mut nodes, parent, leaf, default_time, &mut skipped);
                    nodes[index(dir)].mtime = time;
                    continue;
                }
                EntryKind::File => {
                    // A hard link or a stored copy reads its source's data.
                    let source = match entry.link {
                        Some(EntryLink::HardLink { source } | EntryLink::Copy { source }) => {
                            snapshot.entry(source).unwrap_or(entry)
                        }
                        _ => entry,
                    };
                    Body::File {
                        entry: source.id,
                        size: source.size,
                        encrypted: source.encrypted || entry.encrypted,
                    }
                }
                EntryKind::Symlink => match link_target(snapshot, entry) {
                    Some(target) => Body::Link {
                        target: OsString::from(target),
                    },
                    None => {
                        skipped.unreadable_link += 1;
                        continue;
                    }
                },
                EntryKind::Special => {
                    skipped.special += 1;
                    continue;
                }
            };
            let perm = match body {
                Body::File { .. } => {
                    0o444
                        | entry
                            .posix_permissions
                            .map_or(0, |mode| (mode & 0o111) as u16)
                }
                _ => 0o777,
            };
            add_child(
                &mut nodes,
                parent,
                Node {
                    name: leaf,
                    parent,
                    body,
                    mtime: time,
                    perm,
                },
                &mut skipped,
            );
        }
        remove_escaping_links(&mut nodes, &mut skipped);
        for node in &mut nodes {
            if let Body::Dir { children, .. } = &mut node.body {
                children.shrink_to_fit();
            }
        }
        // Sort each folder by name, as `ls` would, so readdir is stable.
        let names: Vec<OsString> = nodes.iter().map(|node| node.name.clone()).collect();
        for node in &mut nodes {
            if let Body::Dir { children, .. } = &mut node.body {
                children.sort_by(|a, b| names[index(*a)].cmp(&names[index(*b)]));
            }
        }
        (nodes, skipped)
    }

    fn index(ino: u64) -> usize {
        (ino - 1) as usize
    }

    /// The components of an archive path, or `None` for a path that a
    /// folder cannot show safely. Empty components (a leading slash, a
    /// doubled one) are dropped; `.` and `..` refuse the whole path.
    fn components(text: &str) -> Option<Vec<OsString>> {
        if text.len() > 4096 {
            return None;
        }
        let mut parts = Vec::new();
        for part in text.split('/') {
            if part.is_empty() {
                continue;
            }
            if matches!(part, "." | "..") || part.len() > 255 || part.contains('\0') {
                return None;
            }
            parts.push(OsString::from(part));
        }
        Some(parts)
    }

    fn entry_time(entry: &ArchiveEntry) -> Option<SystemTime> {
        let seconds = entry
            .modified_time
            .utc_seconds
            .or(entry.modified_time.dos_seconds)?;
        if seconds >= 0 {
            UNIX_EPOCH.checked_add(Duration::from_secs(seconds as u64))
        } else {
            UNIX_EPOCH.checked_sub(Duration::from_secs(seconds.unsigned_abs()))
        }
    }

    fn link_target(snapshot: &ArchiveSnapshot, entry: &ArchiveEntry) -> Option<String> {
        match &entry.link {
            Some(EntryLink::Symbolic {
                target: Some(target),
                ..
            }) => Some(target.clone()),
            // A ZIP link keeps its target as its data.
            Some(EntryLink::Symbolic { target: None, .. }) => {
                let preview = preview_entry(
                    snapshot,
                    entry.id,
                    &ArchiveLimits::default(),
                    &CancellationToken::new(),
                )
                .ok()?;
                let target = String::from_utf8(preview.bytes).ok()?;
                (!target.is_empty() && target.len() <= 4096 && !target.contains('\0'))
                    .then_some(target)
            }
            _ => None,
        }
    }

    fn ensure_dirs(
        nodes: &mut Vec<Node>,
        parts: &[OsString],
        time: SystemTime,
        skipped: &mut Skipped,
    ) -> u64 {
        let mut dir = 1;
        for part in parts {
            dir = ensure_dir(nodes, dir, part.clone(), time, skipped);
        }
        dir
    }

    fn ensure_dir(
        nodes: &mut Vec<Node>,
        parent: u64,
        name: OsString,
        time: SystemTime,
        skipped: &mut Skipped,
    ) -> u64 {
        if let Body::Dir { index: names, .. } = &nodes[index(parent)].body
            && let Some(&existing) = names.get(&name)
            && matches!(nodes[index(existing)].body, Body::Dir { .. })
        {
            return existing;
        }
        add_child(nodes, parent, dir_node(name, parent, time), skipped)
    }

    /// Add a node under `parent`. A name that is taken gets " (2)", " (3)"
    /// and so on, so both members stay visible.
    fn add_child(nodes: &mut Vec<Node>, parent: u64, mut node: Node, skipped: &mut Skipped) -> u64 {
        let ino = nodes.len() as u64 + 1;
        let Body::Dir {
            children,
            index: names,
        } = &mut nodes[index(parent)].body
        else {
            unreachable!("a parent is always a folder");
        };
        if names.contains_key(&node.name) {
            skipped.renamed += 1;
            let base = node.name.clone();
            let mut number = 2u64;
            node.name = loop {
                let mut candidate = base.clone();
                candidate.push(format!(" ({number})"));
                if !names.contains_key(&candidate) {
                    break candidate;
                }
                number += 1;
            };
        }
        names.insert(node.name.clone(), ino);
        children.push(ino);
        node.parent = parent;
        nodes.push(node);
        ino
    }

    /// Resolve every link the way the kernel would, through the other links
    /// in the tree. A link whose path climbs above the mount's root (`..`
    /// at the root, or an absolute target) would show a file outside the
    /// archive inside the folder; such links are left out.
    fn remove_escaping_links(nodes: &mut [Node], skipped: &mut Skipped) {
        let links: Vec<u64> = (1..=nodes.len() as u64)
            .filter(|&ino| matches!(nodes[index(ino)].body, Body::Link { .. }))
            .collect();
        let escaping: Vec<u64> = links
            .into_iter()
            .filter(|&ino| escapes(nodes, ino, 0))
            .collect();
        for ino in escaping {
            skipped.escaping_link += 1;
            let parent = nodes[index(ino)].parent;
            let name = nodes[index(ino)].name.clone();
            if let Body::Dir { children, index } = &mut nodes[index(parent)].body {
                index.remove(&name);
                children.retain(|&child| child != ino);
            }
        }
    }

    fn escapes(nodes: &[Node], link: u64, hops: usize) -> bool {
        if hops > MAX_LINK_HOPS {
            return false; // The kernel answers ELOOP; nothing is reached.
        }
        let Body::Link { target } = &nodes[index(link)].body else {
            return false;
        };
        let target = target.as_bytes();
        if target.starts_with(b"/") {
            return true;
        }
        let mut dir = nodes[index(link)].parent;
        for part in target.split(|&b| b == b'/') {
            match part {
                b"" | b"." => {}
                b".." => {
                    if dir == 1 {
                        return true;
                    }
                    dir = nodes[index(dir)].parent;
                }
                name => {
                    let Body::Dir { index: names, .. } = &nodes[index(dir)].body else {
                        return false; // ENOTDIR: nothing is reached.
                    };
                    let Some(&child) = names.get(OsStr::from_bytes(name)) else {
                        return false; // A dangling link reaches nothing.
                    };
                    match &nodes[index(child)].body {
                        Body::Dir { .. } => dir = child,
                        Body::Link { .. } => {
                            if escapes(nodes, child, hops + 1) {
                                return true;
                            }
                            match resolve(nodes, child, hops + 1) {
                                Some(next) => dir = next,
                                None => return false,
                            }
                        }
                        Body::File { .. } => return false,
                    }
                }
            }
        }
        false
    }

    /// The folder a link inside the tree reaches, if it reaches one.
    fn resolve(nodes: &[Node], link: u64, hops: usize) -> Option<u64> {
        if hops > MAX_LINK_HOPS {
            return None;
        }
        let Body::Link { target } = &nodes[index(link)].body else {
            return None;
        };
        let mut dir = nodes[index(link)].parent;
        for part in target.as_bytes().split(|&b| b == b'/') {
            match part {
                b"" | b"." => {}
                b".." => dir = nodes[index(dir)].parent,
                name => {
                    let Body::Dir { index: names, .. } = &nodes[index(dir)].body else {
                        return None;
                    };
                    let child = *names.get(OsStr::from_bytes(name))?;
                    dir = match &nodes[index(child)].body {
                        Body::Dir { .. } => child,
                        Body::Link { .. } => resolve(nodes, child, hops + 1)?,
                        Body::File { .. } => return None,
                    };
                }
            }
        }
        Some(dir)
    }

    /// Decoded copies of members, shared by every handle open on the same
    /// member. A closed member's copy stays until `IDLE_COPIES` newer ones.
    #[derive(Default)]
    struct Copies {
        ranges: HashMap<EntryId, Arc<Mutex<Option<Arc<EntryPreviewRange>>>>>,
        idle: VecDeque<EntryId>,
    }

    struct ArchiveFs {
        snapshot: ArchiveSnapshot,
        nodes: Vec<Node>,
        uid: (u32, u32),
        archive_len: u64,
        handles: Mutex<HashMap<u64, (EntryId, Arc<EntryPreviewRange>)>>,
        next_handle: AtomicU64,
        copies: Mutex<Copies>,
        /// Requests that decode, so an interrupt can cancel them.
        pending: Mutex<HashMap<u64, CancellationToken>>,
    }

    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn errno(error: &ArchiveError) -> Errno {
        match error {
            ArchiveError::Cancelled => Errno::EINTR,
            ArchiveError::SourceChanged => Errno::ESTALE,
            ArchiveError::WrongPassword { .. } | ArchiveError::PasswordRequired { .. } => {
                Errno::EACCES
            }
            ArchiveError::LimitExceeded(_) => Errno::EFBIG,
            ArchiveError::Unsupported(_) | ArchiveError::UnsupportedLayout(_) => Errno::ENOTSUP,
            _ => Errno::EIO,
        }
    }

    impl ArchiveFs {
        fn node(&self, ino: INodeNo) -> Option<&Node> {
            self.nodes.get(usize::try_from(ino.0).ok()?.checked_sub(1)?)
        }

        fn attr(&self, ino: u64, node: &Node) -> FileAttr {
            let (kind, size, nlink) = match &node.body {
                Body::Dir { children, .. } => (FileType::Directory, 0, 2 + children.len() as u32),
                Body::File { size, .. } => (FileType::RegularFile, *size, 1),
                Body::Link { target } => (FileType::Symlink, target.len() as u64, 1),
            };
            FileAttr {
                ino: INodeNo(ino),
                size,
                blocks: size.div_ceil(512),
                atime: node.mtime,
                mtime: node.mtime,
                ctime: node.mtime,
                crtime: node.mtime,
                kind,
                perm: node.perm,
                nlink,
                uid: self.uid.0,
                gid: self.uid.1,
                rdev: 0,
                blksize: 4096,
                flags: 0,
            }
        }

        /// A range over the member's original bytes: direct for a stored
        /// ZIP member, otherwise a checked private copy, made once.
        fn range(
            &self,
            entry: EntryId,
            cancel: &CancellationToken,
        ) -> Result<Arc<EntryPreviewRange>, ArchiveError> {
            let slot = {
                let mut copies = lock(&self.copies);
                copies.idle.retain(|&idle| idle != entry);
                Arc::clone(copies.ranges.entry(entry).or_default())
            };
            let mut slot = lock(&slot);
            if let Some(range) = slot.as_ref() {
                return Ok(Arc::clone(range));
            }
            let started = Instant::now();
            let limits = ArchiveLimits::user_started();
            let (range, how) =
                match open_entry_preview_range(&self.snapshot, entry, &limits, cancel)? {
                    Some(range) => (range, "direct"),
                    None => (
                        prepare_entry_preview_range(
                            &self.snapshot,
                            entry,
                            &StreamLimits::user_started(),
                            cancel,
                            &OpenProgressSink::default(),
                        )?,
                        "decoded",
                    ),
                };
            eprintln!(
                "open entry {entry}: {how}, {} bytes in {} ms",
                range.size(),
                started.elapsed().as_millis()
            );
            let range = Arc::new(range);
            *slot = Some(Arc::clone(&range));
            Ok(range)
        }

        fn release_copy(&self, entry: EntryId) {
            let still_open = lock(&self.handles).values().any(|(open, _)| *open == entry);
            if still_open {
                return;
            }
            let mut copies = lock(&self.copies);
            copies.idle.retain(|&idle| idle != entry);
            copies.idle.push_back(entry);
            while copies.idle.len() > IDLE_COPIES {
                let Some(old) = copies.idle.pop_front() else {
                    break;
                };
                // Dropping the last reference removes the private copy.
                copies.ranges.remove(&old);
            }
        }

        /// With ARCFORGE_PROBE_TRACE set, name each folder listing and file
        /// open with the program that asked, to see what desktop services
        /// read from the mount.
        fn trace(&self, op: &str, ino: INodeNo, req: &Request) {
            if std::env::var_os("ARCFORGE_PROBE_TRACE").is_none() {
                return;
            }
            let mut parts = Vec::new();
            let mut at = ino.0;
            while at != 1 {
                let Some(node) = self.nodes.get(index(at)) else {
                    break;
                };
                parts.push(node.name.to_string_lossy().into_owned());
                at = node.parent;
            }
            parts.reverse();
            let program = std::fs::read_to_string(format!("/proc/{}/comm", req.pid()))
                .map(|comm| comm.trim_end().to_owned())
                .unwrap_or_else(|_| "?".into());
            eprintln!(
                "trace {op} /{} by {program} ({})",
                parts.join("/"),
                req.pid()
            );
        }

        fn track(&self, request: RequestId) -> CancellationToken {
            let token = CancellationToken::new();
            lock(&self.pending).insert(request.0, token.clone());
            token
        }

        fn untrack(&self, request: RequestId) {
            lock(&self.pending).remove(&request.0);
        }
    }

    impl Filesystem for ArchiveFs {
        fn init(&mut self, _req: &Request, config: &mut KernelConfig) -> std::io::Result<()> {
            // Unsupported capabilities are left out; the mount still works.
            let _ = config
                .add_capabilities(InitFlags::FUSE_CACHE_SYMLINKS | InitFlags::FUSE_PARALLEL_DIROPS);
            Ok(())
        }

        fn interrupt(&self, _req: &Request, request_id: RequestId) -> Result<(), Errno> {
            if let Some(token) = lock(&self.pending).get(&request_id.0) {
                token.cancel();
            }
            Ok(())
        }

        fn lookup(&self, _req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEntry) {
            let Some(Body::Dir { index: names, .. }) = self.node(parent).map(|n| &n.body) else {
                reply.error(Errno::ENOTDIR);
                return;
            };
            match names.get(name) {
                Some(&ino) => {
                    let attr = self.attr(ino, &self.nodes[index(ino)]);
                    reply.entry(&TTL, &attr, Generation(0));
                }
                None => reply.error(Errno::ENOENT),
            }
        }

        fn getattr(&self, _req: &Request, ino: INodeNo, _fh: Option<FileHandle>, reply: ReplyAttr) {
            match self.node(ino) {
                Some(node) => reply.attr(&TTL, &self.attr(ino.0, node)),
                None => reply.error(Errno::ENOENT),
            }
        }

        fn readlink(&self, _req: &Request, ino: INodeNo, reply: ReplyData) {
            match self.node(ino).map(|n| &n.body) {
                Some(Body::Link { target }) => reply.data(target.as_bytes()),
                _ => reply.error(Errno::EINVAL),
            }
        }

        fn opendir(&self, req: &Request, ino: INodeNo, _flags: OpenFlags, reply: ReplyOpen) {
            self.trace("list", ino, req);
            match self.node(ino).map(|n| &n.body) {
                Some(Body::Dir { .. }) => reply.opened(
                    FileHandle(0),
                    FopenFlags::FOPEN_KEEP_CACHE | FopenFlags::FOPEN_CACHE_DIR,
                ),
                _ => reply.error(Errno::ENOTDIR),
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
            let Some(node) = self.node(ino) else {
                reply.error(Errno::ENOENT);
                return;
            };
            let Body::Dir { children, .. } = &node.body else {
                reply.error(Errno::ENOTDIR);
                return;
            };
            // Offsets 1 and 2 follow "." and ".."; offset n + 3 follows
            // child n. A large folder is not walked from its start again.
            let dots = [(ino.0, OsStr::new(".")), (node.parent, OsStr::new(".."))];
            for (position, (dir, name)) in dots.into_iter().enumerate().skip(offset as usize) {
                if reply.add(INodeNo(dir), position as u64 + 1, FileType::Directory, name) {
                    reply.ok();
                    return;
                }
            }
            let first = (offset as usize).saturating_sub(2);
            for (position, &child) in children.iter().enumerate().skip(first) {
                let node = &self.nodes[index(child)];
                let kind = match node.body {
                    Body::Dir { .. } => FileType::Directory,
                    Body::File { .. } => FileType::RegularFile,
                    Body::Link { .. } => FileType::Symlink,
                };
                if reply.add(INodeNo(child), position as u64 + 3, kind, &node.name) {
                    break;
                }
            }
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
            self.trace("open", ino, req);
            if flags.acc_mode() != OpenAccMode::O_RDONLY {
                reply.error(Errno::EROFS);
                return;
            }
            let (entry, encrypted) = match self.node(ino).map(|n| &n.body) {
                Some(Body::File {
                    entry, encrypted, ..
                }) => (*entry, *encrypted),
                Some(Body::Dir { .. }) => {
                    reply.error(Errno::EISDIR);
                    return;
                }
                _ => {
                    reply.error(Errno::EINVAL);
                    return;
                }
            };
            if encrypted {
                // The desktop app would ask for the password; the probe cannot.
                reply.error(Errno::EACCES);
                return;
            }
            let cancel = self.track(req.request_id());
            let result = self.range(entry, &cancel);
            self.untrack(req.request_id());
            match result {
                Ok(range) => {
                    let handle = self.next_handle.fetch_add(1, Ordering::Relaxed);
                    lock(&self.handles).insert(handle, (entry, range));
                    reply.opened(FileHandle(handle), FopenFlags::FOPEN_KEEP_CACHE);
                }
                Err(error) => {
                    eprintln!("open entry {entry} failed: {error}");
                    reply.error(errno(&error));
                }
            }
        }

        fn read(
            &self,
            req: &Request,
            _ino: INodeNo,
            fh: FileHandle,
            offset: u64,
            size: u32,
            _flags: OpenFlags,
            _lock_owner: Option<LockOwner>,
            reply: ReplyData,
        ) {
            let Some(range) = lock(&self.handles).get(&fh.0).map(|(_, r)| Arc::clone(r)) else {
                reply.error(Errno::EBADF);
                return;
            };
            let length = range.size().saturating_sub(offset).min(u64::from(size)) as usize;
            let mut buffer = vec![0; length];
            let cancel = self.track(req.request_id());
            let result = (|| {
                let mut reader = range.render_reader(&cancel);
                reader.seek(SeekFrom::Start(offset))?;
                let mut filled = 0;
                while filled < length {
                    match reader.read(&mut buffer[filled..])? {
                        0 => break,
                        read => filled += read,
                    }
                }
                Ok::<usize, std::io::Error>(filled)
            })();
            self.untrack(req.request_id());
            match result {
                Ok(filled) => reply.data(&buffer[..filled]),
                Err(error) => {
                    eprintln!("read failed: {error}");
                    let code = error
                        .get_ref()
                        .and_then(|inner| inner.downcast_ref::<ArchiveError>())
                        .map_or(Errno::EIO, errno);
                    reply.error(code);
                }
            }
        }

        fn release(
            &self,
            _req: &Request,
            _ino: INodeNo,
            fh: FileHandle,
            _flags: OpenFlags,
            _lock_owner: Option<LockOwner>,
            _flush: bool,
            reply: ReplyEmpty,
        ) {
            let released = lock(&self.handles).remove(&fh.0);
            if let Some((entry, range)) = released {
                drop(range);
                self.release_copy(entry);
            }
            reply.ok();
        }

        fn statfs(&self, _req: &Request, _ino: INodeNo, reply: ReplyStatfs) {
            reply.statfs(
                self.archive_len.div_ceil(4096),
                0,
                0,
                self.nodes.len() as u64,
                0,
                4096,
                255,
                4096,
            );
        }
    }
}
