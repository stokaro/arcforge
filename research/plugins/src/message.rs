//! The control messages of protocol version 1.
//!
//! A reader ignores members it does not know, so a version may gain some. A
//! message type it does not know breaks the protocol: new ones need a new
//! version, or a feature that both sides named in their `hello`.

use serde::{Deserialize, Serialize};

/// The protocol versions this code speaks.
pub const PROTOCOL: Versions = Versions { min: 1, max: 1 };

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Versions {
    pub min: u32,
    pub max: u32,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToWorker {
    Hello {
        protocol: Versions,
        host: String,
    },
    /// Open the one source of this session. The worker reads its bytes with
    /// `source_read`; it gets no path and no file name, only the extension
    /// for a module that looks at it.
    Open {
        format: String,
        length: u64,
        extension: Option<String>,
    },
    /// Answers a `source_read` that failed. One that worked is answered by
    /// one data frame with the read's number as its stream.
    SourceError {
        read: u64,
        message: String,
    },
    /// Send these entries, in rising order of their IDs.
    Read {
        entries: Vec<u64>,
    },
    /// Stop now. The session is over after it.
    Cancel,
    Close,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToHost {
    Hello(Hello),
    SourceRead {
        read: u64,
        offset: u64,
        length: u32,
    },
    /// The next entries of the listing, in the archive's order.
    Entries {
        entries: Vec<Entry>,
    },
    /// The listing is complete and has this many entries.
    Opened {
        entries: u64,
        #[serde(default)]
        warnings: Vec<String>,
    },
    Progress {
        done: u64,
        total: Option<u64>,
    },
    EntryBegin {
        entry: u64,
    },
    /// The entry's data ended after `bytes` bytes. An `error` concerns this
    /// entry alone; the next one may still follow.
    EntryEnd {
        entry: u64,
        bytes: u64,
        error: Option<Failure>,
    },
    /// Every entry of the `read` was answered.
    Done,
    /// The request failed as a whole.
    Failed {
        error: Failure,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Hello {
    /// The version the worker chose from the host's range.
    pub protocol: u32,
    pub provider: Identity,
    pub backend: Backend,
    pub formats: Vec<Format>,
    /// Features the host must know for the worker to work correctly. A host
    /// that does not know one of them ends the session.
    #[serde(default)]
    pub requires: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Identity {
    pub id: String,
    pub version: String,
}

/// What reads the archive behind the protocol.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Backend {
    /// The worker's own code.
    Native,
    /// A Windows module with its own, separately versioned ABI.
    WindowsModule {
        abi: String,
        abi_version: String,
        machine: String,
        functions: Vec<String>,
        /// What the module says it can do, for diagnostics. It grants nothing.
        declared: u32,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Format {
    pub id: String,
    pub operations: Vec<Operation>,
}

/// What a provider can do for the host. The host derives its own
/// capabilities (`preview`, `extract`, `hash`, `test`) from `read`.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    List,
    Read,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Entry {
    /// The entry's place in the listing, from 0. The only way to select it.
    pub id: u64,
    pub kind: Kind,
    pub name: RawName,
    /// Absent when the format does not say.
    pub bytes: Option<u64>,
    pub packed_bytes: Option<u64>,
    pub crc32: Option<u32>,
    pub modified: Option<Time>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    File,
    Directory,
    Symlink,
    Special,
}

/// A name as the archive or the module gave it, never repaired.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RawName {
    pub encoding: NameEncoding,
    pub hex: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum NameEncoding {
    /// Bytes in an encoding the provider does not know.
    Bytes,
    Utf8,
    /// UTF-16 code units, low byte first, possibly with unpaired surrogates.
    Utf16le,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Time {
    /// MS-DOS date and time in an unknown time zone.
    DosLocal(u32),
    /// Seconds since 1970 in UTC.
    Unix(i64),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Failure {
    pub class: Class,
    /// The backend's own code, such as `wcx:12` or `windows:193`.
    pub code: Option<String>,
    pub message: String,
}

impl Failure {
    pub fn new(class: Class, message: impl Into<String>) -> Self {
        Self {
            class,
            code: None,
            message: message.into(),
        }
    }

    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)?;
        match &self.code {
            Some(code) => write!(f, " ({code})"),
            None => Ok(()),
        }
    }
}

/// Error classes, spelled as `ArchiveError` spells its kinds where it has one.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    InvalidArchive,
    ChecksumMismatch,
    Unsupported,
    PasswordRequired,
    /// Reading the source or writing the worker's own files failed.
    Io,
    /// Only an answer to the host's `cancel`.
    Cancelled,
    /// The worker or its module cannot work with this host.
    Incompatible,
    /// The worker or its module broke its own rules.
    Internal,
    /// A class of a later version.
    #[serde(other)]
    Other,
}
