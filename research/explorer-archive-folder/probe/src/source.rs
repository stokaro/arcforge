//! The archive behind a projection: ArcForge's listing, the folder tree,
//! and reading one file on request.

use std::io::{self, Write};
use std::path::Path;
use std::time::Instant;

use arcforge_core::archive::{
    ArchiveLimits, ArchiveSnapshot, CancellationToken, FilenamePolicy, StreamLimits, begin_stream,
    open_archive,
};
use serde_json::{Value, json};

use crate::tree::{Kind, Tree};

pub struct Source {
    pub snapshot: ArchiveSnapshot,
    pub tree: Tree,
    pub open_ms: f64,
    pub tree_ms: f64,
}

impl Source {
    pub fn open(path: &Path) -> Result<Self, String> {
        let started = Instant::now();
        let snapshot = open_archive(
            path,
            &FilenamePolicy::default(),
            &ArchiveLimits::user_started(),
            &CancellationToken::new(),
        )
        .map_err(|error| format!("open {}: {error}", path.display()))?;
        let open_ms = ms(started);
        let started = Instant::now();
        let tree = Tree::from_snapshot(&snapshot);
        Ok(Self {
            snapshot,
            tree,
            open_ms,
            tree_ms: ms(started),
        })
    }

    pub fn summary(&self) -> Value {
        json!({
            "entries": self.snapshot.entries.len(),
            "open_ms": self.open_ms,
            "tree_ms": self.tree_ms,
            "tree": self.tree.summary(),
        })
    }

    /// Decode the file `node` and pass its bytes to `sink` in order, from
    /// the start. `progress` gets the bytes decoded so far, including those
    /// decoded only to reach the file in a solid archive.
    pub fn read(
        &self,
        node: usize,
        cancel: &CancellationToken,
        sink: &mut dyn FnMut(&[u8]) -> io::Result<()>,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<u64, String> {
        let target = &self.tree.nodes[node];
        if target.kind != Kind::File {
            return Err("not a file".into());
        }
        let entry = target.entry.ok_or("no archive entry")?;
        let mut stream = begin_stream(&self.snapshot, &StreamLimits::user_started(), cancel)
            .map_err(|error| error.to_string())?;
        let mut writer = SinkWriter { sink, written: 0 };
        stream
            .copy_entry(entry, &mut writer, &mut |step| {
                progress(step.entry_bytes_written, step.bytes_discarded)
            })
            .map_err(|error| error.to_string())?;
        Ok(writer.written)
    }
}

struct SinkWriter<'a> {
    sink: &'a mut dyn FnMut(&[u8]) -> io::Result<()>,
    written: u64,
}

impl Write for SinkWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (self.sink)(buf)?;
        self.written += buf.len() as u64;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn ms(started: Instant) -> f64 {
    (started.elapsed().as_secs_f64() * 1000.0 * 10.0).round() / 10.0
}
