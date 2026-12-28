use std::fmt;
use std::io;
use std::sync::Arc;

use arcforge_core::archive::ArchiveError;

/// The result of a library operation.
pub type Result<T> = std::result::Result<T, Error>;

/// What kind of failure an [`Error`] is. The numbers are stable: the C
/// library returns them as its status codes, and a later version adds
/// codes without changing these.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(i32)]
pub enum ErrorCode {
    /// An argument was missing, malformed or out of range, such as a path
    /// that is not UTF-8 or an entry the archive does not have.
    InvalidArgument = 1,
    /// Reading or writing a file failed.
    Io = 2,
    /// The file is damaged or not an archive of a format ArcForge reads.
    InvalidArchive = 3,
    /// The format or this archive does not support the operation.
    Unsupported = 4,
    /// A limit of the job stopped it.
    LimitExceeded = 5,
    /// The job was canceled.
    Canceled = 6,
    /// The archive changed on disk after it was opened. Open it again.
    SourceChanged = 7,
    /// The archive or an entry needs a password and none was given.
    PasswordRequired = 8,
    /// The password was given and is not the archive's.
    WrongPassword = 9,
    /// An entry's path would leave the destination, or names a device.
    UnsafePath = 10,
    /// The destination exists, or an output would replace a file and the
    /// options say to stop.
    DestinationExists = 11,
    /// The destination's disk is too full to keep its reserve free.
    InsufficientSpace = 12,
    /// A decoder needs more memory than the limits allow.
    MemoryNeeded = 13,
    /// The data does not match the checksum the archive records.
    ChecksumMismatch = 14,
    /// The format's provider is not available on this machine.
    ProviderUnavailable = 15,
    /// A file the archive needs beside it, such as its next volume, is
    /// missing or was refused.
    MissingPart = 16,
    /// A reader that the caller gave failed. Its own error is the
    /// [source](std::error::Error::source) of this one.
    ReaderFailed = 17,
    /// A name for a new entry is not one that an archive of ArcForge has.
    InvalidName = 18,
    /// The new archive has an entry with this name already.
    DuplicateName = 19,
    /// Any other failure. The message says what happened.
    Other = 99,
    /// A bug in the library. The message says where.
    Internal = 100,
}

impl ErrorCode {
    /// The stable number of this code.
    pub fn number(self) -> i32 {
        self as i32
    }

    /// The name of this code in `snake_case`, as the C header spells it
    /// without its prefix.
    pub fn name(self) -> &'static str {
        match self {
            Self::InvalidArgument => "invalid_argument",
            Self::Io => "io",
            Self::InvalidArchive => "invalid_archive",
            Self::Unsupported => "unsupported",
            Self::LimitExceeded => "limit_exceeded",
            Self::Canceled => "canceled",
            Self::SourceChanged => "source_changed",
            Self::PasswordRequired => "password_required",
            Self::WrongPassword => "wrong_password",
            Self::UnsafePath => "unsafe_path",
            Self::DestinationExists => "destination_exists",
            Self::InsufficientSpace => "insufficient_space",
            Self::MemoryNeeded => "memory_needed",
            Self::ChecksumMismatch => "checksum_mismatch",
            Self::ProviderUnavailable => "provider_unavailable",
            Self::MissingPart => "missing_part",
            Self::ReaderFailed => "reader_failed",
            Self::InvalidName => "invalid_name",
            Self::DuplicateName => "duplicate_name",
            Self::Other => "other",
            Self::Internal => "internal",
        }
    }
}

/// A failed operation: a stable [`ErrorCode`] and a sentence that says
/// what happened. Two errors are equal when both are.
#[derive(Clone, Debug)]
pub struct Error {
    code: ErrorCode,
    message: String,
    source: Option<Arc<io::Error>>,
}

impl PartialEq for Error {
    fn eq(&self, other: &Self) -> bool {
        self.code == other.code && self.message == other.message
    }
}

impl Eq for Error {}

impl Error {
    /// An error with `code` and `message`.
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            source: None,
        }
    }

    /// The reader for the entry `name` failed with `error`.
    pub(crate) fn of_reader(name: &str, error: io::Error) -> Self {
        Self {
            code: ErrorCode::ReaderFailed,
            message: format!("the data for {name:?} could not be read: {error}"),
            source: Some(Arc::new(error)),
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidArgument, message)
    }

    /// What kind of failure this is.
    pub fn code(&self) -> ErrorCode {
        self.code
    }

    /// The sentence that says what happened.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.as_ref().map(|error| &**error as _)
    }
}

impl From<ArchiveError> for Error {
    fn from(error: ArchiveError) -> Self {
        let code = match &error {
            ArchiveError::Io(_)
            | ArchiveError::DestinationNotWritable { .. }
            | ArchiveError::FolderNotGranted { .. }
            | ArchiveError::InputUnavailable { .. }
            | ArchiveError::SaveNotPublished { .. } => ErrorCode::Io,
            ArchiveError::InvalidArchive(_) | ArchiveError::DamagedOrEncrypted { .. } => {
                ErrorCode::InvalidArchive
            }
            ArchiveError::Unsupported(_)
            | ArchiveError::UnsupportedLayout(_)
            | ArchiveError::NeedsLevel { .. }
            | ArchiveError::InterpretationRequired { .. } => ErrorCode::Unsupported,
            ArchiveError::LimitExceeded(_) => ErrorCode::LimitExceeded,
            ArchiveError::Cancelled => ErrorCode::Canceled,
            ArchiveError::SourceChanged
            | ArchiveError::RewriteReviewChanged { .. }
            | ArchiveError::StaleEntryReference(_)
            | ArchiveError::StaleSelection
            | ArchiveError::DestinationChanged => ErrorCode::SourceChanged,
            ArchiveError::EntryNotFound(_)
            | ArchiveError::InvalidDestination(_)
            | ArchiveError::FilterTakesNothing
            | ArchiveError::FilenameEncodingRequired(_)
            | ArchiveError::PathCollision { .. }
            | ArchiveError::VolumeTooSmall { .. } => ErrorCode::InvalidArgument,
            ArchiveError::ProviderUnavailable { .. } => ErrorCode::ProviderUnavailable,
            ArchiveError::WrongPassword { .. } => ErrorCode::WrongPassword,
            ArchiveError::PasswordRequired { .. } => ErrorCode::PasswordRequired,
            ArchiveError::HashMismatch { .. } => ErrorCode::ChecksumMismatch,
            ArchiveError::UnsafeEntryPath { .. } => ErrorCode::UnsafePath,
            ArchiveError::DestinationExists(_)
            | ArchiveError::EarlierVolumes { .. }
            | ArchiveError::OutputConflicts { .. } => ErrorCode::DestinationExists,
            ArchiveError::InsufficientSpace { .. } | ArchiveError::SpoolSpace { .. } => {
                ErrorCode::InsufficientSpace
            }
            ArchiveError::MemoryNeeded { .. } | ArchiveError::EncoderMemoryNeeded { .. } => {
                ErrorCode::MemoryNeeded
            }
            ArchiveError::MissingSidecar { .. } | ArchiveError::SidecarDenied { .. } => {
                ErrorCode::MissingPart
            }
            ArchiveError::CreateBatchIncomplete { cause, .. } => {
                return Self::from((**cause).clone());
            }
            _ => ErrorCode::Other,
        };
        Self::new(code, error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_keep_their_numbers() {
        // The C header and every program built against it depend on these.
        let codes = [
            (ErrorCode::InvalidArgument, 1),
            (ErrorCode::Io, 2),
            (ErrorCode::InvalidArchive, 3),
            (ErrorCode::Unsupported, 4),
            (ErrorCode::LimitExceeded, 5),
            (ErrorCode::Canceled, 6),
            (ErrorCode::SourceChanged, 7),
            (ErrorCode::PasswordRequired, 8),
            (ErrorCode::WrongPassword, 9),
            (ErrorCode::UnsafePath, 10),
            (ErrorCode::DestinationExists, 11),
            (ErrorCode::InsufficientSpace, 12),
            (ErrorCode::MemoryNeeded, 13),
            (ErrorCode::ChecksumMismatch, 14),
            (ErrorCode::ProviderUnavailable, 15),
            (ErrorCode::MissingPart, 16),
            (ErrorCode::ReaderFailed, 17),
            (ErrorCode::InvalidName, 18),
            (ErrorCode::DuplicateName, 19),
            (ErrorCode::Other, 99),
            (ErrorCode::Internal, 100),
        ];
        for (code, number) in codes {
            assert_eq!(code.number(), number, "{}", code.name());
        }
    }

    #[test]
    fn archive_errors_keep_their_kind_and_message() {
        let error = Error::from(ArchiveError::Cancelled);
        assert_eq!(error.code(), ErrorCode::Canceled);
        assert_eq!(error.message(), "archive operation canceled");
        let error = Error::from(ArchiveError::LimitExceeded("too many entries".into()));
        assert_eq!(error.code(), ErrorCode::LimitExceeded);
        assert!(error.message().contains("too many entries"));
    }
}
