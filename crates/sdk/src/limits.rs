use std::time::Duration;

use arcforge_core::archive::{
    ArchiveLimits, DecoderMemory, ExtractionLimits, InputLimits, StreamLimits,
};

/// Bounds on an operation's work. Each one is off unless it is set, as
/// for work a user starts in ArcForge: extraction then stops only to keep
/// the destination disk's reserve free. A program that handles archives
/// from elsewhere sets them.
///
/// ```
/// use std::time::Duration;
/// use arcforge_sdk::Limits;
///
/// let limits = Limits::default()
///     .with_max_output_bytes(64 << 20)
///     .with_timeout(Duration::from_secs(30));
/// assert_eq!(limits.max_output_bytes, Some(64 << 20));
/// ```
#[non_exhaustive]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Limits {
    /// The most entries an archive may list, and an operation may handle.
    pub max_entries: Option<u64>,
    /// The most bytes an operation may read from the archive.
    pub max_read_bytes: Option<u64>,
    /// The most bytes an extraction may write, or a new archive may hold.
    pub max_output_bytes: Option<u64>,
    /// The most memory a decoder may take for its dictionary or window.
    pub max_memory_bytes: Option<u64>,
    /// How long an operation may take. It is checked between reads, so a
    /// read the system holds up is not interrupted.
    pub timeout: Option<Duration>,
}

impl Limits {
    pub fn with_max_entries(mut self, entries: u64) -> Self {
        self.max_entries = Some(entries);
        self
    }

    pub fn with_max_read_bytes(mut self, bytes: u64) -> Self {
        self.max_read_bytes = Some(bytes);
        self
    }

    pub fn with_max_output_bytes(mut self, bytes: u64) -> Self {
        self.max_output_bytes = Some(bytes);
        self
    }

    pub fn with_max_memory_bytes(mut self, bytes: u64) -> Self {
        self.max_memory_bytes = Some(bytes);
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    fn memory(&self) -> DecoderMemory {
        self.max_memory_bytes
            .map_or(DecoderMemory::Available, DecoderMemory::Allowed)
    }

    /// The limits of opening an archive.
    pub(crate) fn opening(&self) -> ArchiveLimits {
        let mut limits = ArchiveLimits::user_started();
        if let Some(entries) = self.max_entries {
            limits.max_entries = entries;
        }
        if let Some(bytes) = self.max_read_bytes {
            limits.max_read_bytes = bytes;
        }
        if let Some(timeout) = self.timeout {
            limits.operation_timeout = timeout;
        }
        limits.decoder_memory = self.memory();
        limits
    }

    /// The limits of reading entries: testing, extracting and saving.
    pub(crate) fn streaming(&self) -> StreamLimits {
        let mut limits = StreamLimits::user_started();
        if let Some(entries) = self.max_entries {
            limits.max_entries = entries;
        }
        if let Some(bytes) = self.max_read_bytes {
            limits.max_read_bytes = bytes;
        }
        if let Some(bytes) = self.max_output_bytes {
            limits.max_total_bytes = bytes;
            limits.max_entry_bytes = bytes;
        }
        if let Some(timeout) = self.timeout {
            limits.operation_timeout = timeout;
        }
        limits.decoder_memory = self.memory();
        limits
    }

    pub(crate) fn extraction(&self) -> ExtractionLimits {
        ExtractionLimits {
            stream: self.streaming(),
            ..ExtractionLimits::default()
        }
    }

    pub(crate) fn inputs(&self) -> InputLimits {
        InputLimits::from(&self.streaming())
    }
}
