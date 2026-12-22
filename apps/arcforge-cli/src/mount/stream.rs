//! Hand a large file to a program while it is decoded. A program that jumps
//! gets a private copy from the cache instead.

use std::sync::Arc;

use arcforge_core::archive::{CancellationToken, FolderStream, FolderStreams, StreamWindow};
use fuser::Errno;

use super::volume::{File, READERS, Volume, errno};

/// A smaller file is decoded in a moment. As a copy it also serves jumps.
const SMALLEST: u64 = 8 << 20;

/// The kernel sends some reads of one file out of order, but close together.
const WINDOW: StreamWindow = StreamWindow {
    behind: 1 << 20,
    ahead: 8 << 20,
};

/// How an open file is read. It starts with a stream if its first read is
/// at the start, and changes to a copy for good after a jump. Closing the
/// file ends the decoder.
#[derive(Default)]
pub(super) enum Mode {
    #[default]
    New,
    Stream(FolderStream<Errno>),
    Copy,
}

/// The streams of one mount.
pub(super) struct Streams(FolderStreams<Errno>);

impl Default for Streams {
    fn default() -> Self {
        // One decoder always remains for other files.
        Self(FolderStreams::new(READERS - 1, WINDOW, errno))
    }
}

impl Streams {
    pub fn read(
        &self,
        volume: &Arc<Volume>,
        file: &File,
        offset: u64,
        size: u32,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, Errno> {
        if file.len > SMALLEST && !file.protected && !file.is_direct() {
            let len = file.len.saturating_sub(offset).min(u64::from(size)) as usize;
            let mut mode = file.mode.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(*mode, Mode::New) {
                let started = offset == 0 && !volume.has_copy(file)?;
                *mode = started
                    .then(|| self.start(volume, file))
                    .flatten()
                    .map_or(Mode::Copy, Mode::Stream);
            }
            if let Mode::Stream(stream) = &*mode {
                volume.check_source()?;
                if len == 0 {
                    return Ok(Vec::new());
                }
                if let Some(bytes) = stream.read(offset, len, file.len, cancel)? {
                    return Ok(bytes);
                }
                *mode = Mode::Copy;
            }
        }
        volume.read(file, offset, size, cancel)
    }

    fn start(&self, volume: &Arc<Volume>, file: &File) -> Option<FolderStream<Errno>> {
        let (volume, member) = (Arc::clone(volume), file.member);
        self.0.start(move |output| {
            // Only the same archive under a new name starts a file again.
            volume.stream(member, output.cancel(), || output.from_start())
        })
    }
}
