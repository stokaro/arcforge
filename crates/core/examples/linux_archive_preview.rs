//! A single metadata request for the Sushi experiment in research/linux-preview.
//! Built as an example only. No plugin or extra binary enters a release bundle.

#[cfg(unix)]
fn main() -> std::io::Result<()> {
    use std::io::{self, Write};

    let mut args = std::env::args_os().skip(1);
    let path = args
        .next()
        .filter(|_| args.next().is_none())
        .and_then(|uri| preview::local_path(uri.to_str()?))
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "expected one local file URI")
        })?;
    io::stdout().lock().write_all(&preview::reply(&path)?)
}

#[cfg(not(unix))]
fn main() {
    eprintln!("This example requires a Unix file descriptor.");
    std::process::exit(2);
}

#[cfg(unix)]
mod preview {
    use std::ffi::OsString;
    use std::fs::{File, Metadata, symlink_metadata};
    use std::io::{self, Cursor};
    use std::os::unix::ffi::OsStringExt;
    use std::os::unix::fs::{FileExt, MetadataExt};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use arcforge_core::archive::{
        ArchiveLimits, ArchivePreviewModel, EntryKind, HostReader, HostStamp, HostStream,
        PreviewFailure, PreviewLimit, PreviewLimits, PreviewModelLimits, PreviewNode,
        PreviewPayload, PreviewRequests, PreviewSource, PreviewState, load_preview,
    };
    use rustix::fs::{Mode, OFlags, open};
    use serde::Serialize;

    const MAX_SOURCE: u64 = 64 << 20;
    const MAX_REPLY: usize = 1 << 20;

    // GJS strings cannot represent every Unix filename. Accept only the
    // canonical local form emitted by GFile and decode each segment once.
    pub(super) fn local_path(uri: &str) -> Option<PathBuf> {
        let local = uri.strip_prefix("file:///")?;
        if local.len() > 3 * 4096 || !local.is_ascii() || local.contains(['?', '#']) {
            return None;
        }
        let mut path = PathBuf::from("/");
        for part in local.split('/') {
            let mut segment = Vec::with_capacity(part.len());
            let mut encoded = part.bytes();
            while let Some(mut byte) = encoded.next() {
                if byte == b'%' {
                    let hi = char::from(encoded.next()?).to_digit(16)?;
                    let lo = char::from(encoded.next()?).to_digit(16)?;
                    byte = u8::try_from(hi * 16 + lo).ok()?;
                }
                if matches!(byte, b'/' | 0) {
                    return None;
                }
                segment.push(byte);
            }
            if matches!(segment.as_slice(), b"" | b"." | b"..") {
                return None;
            }
            path.push(OsString::from_vec(segment));
        }
        Some(path)
    }

    // Lend a single descriptor. The core cannot resolve neighboring paths or
    // spool a stream for a provider that needs a file of its own.
    struct Input(File);

    impl HostReader for Input {
        fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
            self.0.read_at(buffer, offset)
        }

        fn stamp(&mut self) -> io::Result<HostStamp> {
            let metadata = self.0.metadata()?;
            Ok(HostStamp {
                len: metadata.len(),
                modified: metadata
                    .modified()?
                    .duration_since(std::time::UNIX_EPOCH)
                    .ok()
                    .and_then(|d| d.as_nanos().try_into().ok()),
            })
        }
    }

    fn unchanged(a: &Metadata, b: &Metadata) -> bool {
        a.is_file()
            && b.is_file()
            && a.dev() == b.dev()
            && a.ino() == b.ino()
            && a.len() == b.len()
            && a.mtime() == b.mtime()
            && a.mtime_nsec() == b.mtime_nsec()
            && a.ctime() == b.ctime()
            && a.ctime_nsec() == b.ctime_nsec()
    }

    fn read(path: &Path) -> Result<ArchivePreviewModel, PreviewFailure> {
        use PreviewFailure::{SourceChanged, Unreadable, Unsupported};

        let before = symlink_metadata(path).map_err(|_| Unreadable)?;
        if !path.is_absolute() || !before.is_file() {
            return Err(Unsupported);
        }
        if before.len() > MAX_SOURCE {
            return Err(PreviewFailure::Limit(PreviewLimit::Source));
        }
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        let file = File::from(open(path, flags, Mode::empty()).map_err(|_| Unreadable)?);
        if !unchanged(&before, &file.metadata().map_err(|_| Unreadable)?) {
            return Err(SourceChanged);
        }
        // The study registers ZIP only. Leave self-extracting and split sets to the app.
        let mut signature = [0; 4];
        if file.read_at(&mut signature, 0).map_err(|_| Unreadable)? != 4
            || !matches!(&signature, b"PK\x03\x04" | b"PK\x05\x06" | b"PK\x06\x06")
        {
            return Err(Unsupported);
        }
        let source =
            HostStream::new(Box::new(Input(file)), "Preview.zip").map_err(|_| Unreadable)?;
        let requests = PreviewRequests::new();
        let limits = PreviewLimits {
            level: arcforge_core::Level::Ultimate,
            lent_copy_bytes: 0,
            archive: ArchiveLimits {
                max_entries: 2048,
                max_central_directory_bytes: 2 << 20,
                max_metadata_bytes: 4 << 20,
                max_read_bytes: 16 << 20,
                max_preview_bytes: 0,
                max_preview_compressed_bytes: 0,
                operation_timeout: Duration::from_secs(2),
                ..Default::default()
            },
            model: PreviewModelLimits {
                max_records: 256,
                max_nodes: 512,
                max_depth: 12,
                max_text_bytes: 192 << 10,
                max_work: 8 << 20,
                timeout: Duration::from_secs(1),
            },
        };
        let outcome = load_preview(PreviewSource::Lent(source), &requests.begin(), &limits);
        if !unchanged(&before, &symlink_metadata(path).map_err(|_| SourceChanged)?) {
            return Err(SourceChanged);
        }
        Ok(outcome.model)
    }

    // Only UI fields cross the pipe. Row indices are valid within this one
    // response. Record IDs stay distinct even for equal labels under one parent.
    #[derive(Serialize)]
    struct Row<'a> {
        label: &'a str,
        parent: Option<usize>,
        hidden: bool,
        unstructured: bool,
        entry: Option<u64>,
        kind: EntryKind,
        // A ZIP64 byte count can exceed JavaScript's safe integer range.
        size: Option<String>,
        modified: Option<&'a str>,
        encrypted: bool,
        payload: PreviewPayload,
    }

    impl<'a> From<&'a PreviewNode> for Row<'a> {
        fn from(node: &'a PreviewNode) -> Self {
            let record = node.record.as_ref();
            Self {
                label: &node.label,
                parent: node.parent,
                hidden: node.hidden,
                unstructured: node.unstructured_path,
                entry: record.map(|r| r.entry_id),
                kind: record.map_or(EntryKind::Directory, |r| r.kind),
                size: record
                    .and_then(|r| r.original_size)
                    .map(|size| size.to_string()),
                modified: record.and_then(|r| r.modified.as_deref()),
                encrypted: record.is_some_and(|r| r.encrypted),
                payload: record.map_or(PreviewPayload::NoFileContent, |r| r.payload),
            }
        }
    }

    #[derive(Serialize)]
    struct Reply<'a> {
        version: u8,
        state: PreviewState,
        total: Option<u64>,
        loaded: u64,
        visible: u64,
        rows: Vec<Row<'a>>,
    }

    pub(super) fn reply(path: &Path) -> io::Result<Vec<u8>> {
        let model = read(path).unwrap_or_else(ArchivePreviewModel::unavailable);
        let counts = model.summary(false);
        let response = Reply {
            version: 1,
            state: model.state,
            total: counts.snapshot_records,
            loaded: counts.loaded.records,
            visible: counts.visible.records,
            rows: model.nodes.iter().map(Row::from).collect(),
        };
        let mut buffer = vec![0; MAX_REPLY];
        let mut writer = Cursor::new(buffer.as_mut_slice());
        serde_json::to_writer(&mut writer, &response)?;
        let written = writer.position() as usize;
        buffer.truncate(written);
        Ok(buffer)
    }
}
