use std::fmt;
use std::io;

/// The result of everything here that can fail.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why an archive cannot be read or changed.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// The source, the output or the contents of a new file failed. The
    /// error itself is the [source](std::error::Error::source) of this one.
    Io(io::Error),
    /// The archive is damaged, or it is no ASAR archive. The text says how.
    Invalid(String),
    /// The archive needs more than [`Limits`](crate::Limits) allow, or more
    /// than the format can hold.
    Limit(Limit),
    /// The callback asked to stop.
    Canceled,
    /// The source is not the archive that was opened, or it was changed since.
    Changed,
    /// The archive has no entry with this index.
    NoEntry(usize),
    /// A folder or a link has no data to read.
    #[non_exhaustive]
    NoData { path: String },
    /// The archive can only be read.
    ReadOnly(ReadOnly),
    /// The data of this file, or of a file in this folder, is not in the
    /// archive but in the folder beside it.
    #[non_exhaustive]
    Unpacked { path: String, is_folder: bool },
    /// Nothing can be added to this folder, because its files are not in the
    /// archive but in the folder beside it.
    #[non_exhaustive]
    IntoUnpacked { folder: String },
    /// A new name that the list cannot hold.
    #[non_exhaustive]
    Name { name: String, problem: NameProblem },
    /// The changes do not fit the archive or each other. The text says why.
    Refused(String),
    /// The archive could not be read again after the changes. The text says
    /// why.
    Unreadable(String),
    /// The contents of a new file did not have the size that was given.
    #[non_exhaustive]
    ContentsSize { expected: u64, written: u64 },
    /// The new archive is not what was written. The text says what differs.
    Verification(&'static str),
}

/// What there is too much of.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Limit {
    /// The list has more bytes than allowed, or than its length can say.
    ListBytes,
    /// The list has more entries than allowed.
    Entries,
    /// There is not enough memory for the list.
    Memory,
    /// The data has more bytes than a place in it can say.
    DataBytes,
}

/// Why an archive can be read but not changed. A new list could not say the
/// same as the old one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ReadOnly {
    /// The archive ends before the data of a file.
    Cut,
    /// An entry has no size or no place that can be read.
    Damaged,
    /// A name is empty or has a slash or a zero byte in it.
    Name,
    /// A folder has one name twice. Programs see only the last of the two.
    Repeated,
    /// A name or another text is not Unicode.
    NotUnicode,
}

/// Why a name cannot be in a list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum NameProblem {
    Empty,
    /// The name is `.`.
    Current,
    /// The name is `..`.
    Parent,
    /// The name has a slash in it.
    Slash,
    /// The name has a backslash in it.
    Backslash,
    /// The name has a zero byte in it.
    Zero,
    /// The name is `__proto__`.
    Prototype,
}

/// Fail when a name cannot be in the list of an archive. This is about one
/// name and not about a path.
///
/// ```
/// use arcforge_asar::{NameProblem, check_name};
///
/// assert_eq!(check_name("index.js"), Ok(()));
/// assert_eq!(check_name("__proto__"), Err(NameProblem::Prototype));
/// ```
pub fn check_name(name: &str) -> std::result::Result<(), NameProblem> {
    match name {
        "" => Err(NameProblem::Empty),
        "." => Err(NameProblem::Current),
        ".." => Err(NameProblem::Parent),
        "__proto__" => Err(NameProblem::Prototype),
        name if name.contains('/') => Err(NameProblem::Slash),
        name if name.contains('\\') => Err(NameProblem::Backslash),
        name if name.contains('\0') => Err(NameProblem::Zero),
        _ => Ok(()),
    }
}

pub(crate) fn invalid(problem: impl fmt::Display) -> Error {
    Error::Invalid(problem.to_string())
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "I/O error: {error}"),
            Self::Invalid(problem) => write!(formatter, "invalid ASAR archive: {problem}"),
            Self::Limit(limit) => limit.fmt(formatter),
            Self::Canceled => formatter.write_str("canceled"),
            Self::Changed => formatter.write_str(
                "the source is not the archive that was opened, or it was changed since",
            ),
            Self::NoEntry(index) => write!(formatter, "the archive has no entry {index}"),
            Self::NoData { path } => write!(formatter, "“{path}” is not a file, so it has no data"),
            Self::ReadOnly(reason) => write!(formatter, "the archive cannot be changed: {reason}"),
            Self::Unpacked {
                path,
                is_folder: false,
            } => write!(
                formatter,
                "“{path}” is not in the archive but in the folder beside it"
            ),
            Self::Unpacked {
                path,
                is_folder: true,
            } => write!(
                formatter,
                "the folder “{path}” has files that are not in the archive but in the folder beside it"
            ),
            Self::IntoUnpacked { folder } => write!(
                formatter,
                "the files of the folder “{folder}” are not in the archive but in the folder beside it, so nothing can be added there"
            ),
            Self::Name { name, problem } => {
                write!(formatter, "the name “{name}” cannot be used: {problem}")
            }
            Self::Refused(reason) => formatter.write_str(reason),
            Self::Unreadable(problem) => write!(
                formatter,
                "the archive could not be read after this change: {problem}"
            ),
            Self::ContentsSize { expected, written } => write!(
                formatter,
                "the contents of a new file have {written} bytes instead of {expected}"
            ),
            Self::Verification(what) => {
                write!(
                    formatter,
                    "the new archive is not as it was written ({what})"
                )
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    /// An error that went through [`std::io::Read`] or [`std::io::Write`]
    /// becomes itself again.
    fn from(error: io::Error) -> Self {
        error.downcast().unwrap_or_else(Self::Io)
    }
}

impl From<Error> for io::Error {
    fn from(error: Error) -> Self {
        let kind = match error {
            Error::Io(error) => return error,
            Error::Invalid(_) | Error::Verification(_) => io::ErrorKind::InvalidData,
            _ => io::ErrorKind::Other,
        };
        Self::new(kind, error)
    }
}

impl fmt::Display for Limit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::ListBytes => "the list of the archive is too long",
            Self::Entries => "the archive has too many entries",
            Self::Memory => "there is not enough memory for the list of the archive",
            Self::DataBytes => "the archive would have too much data",
        })
    }
}

impl fmt::Display for ReadOnly {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Cut => "part of its data is missing and could not be kept",
            Self::Damaged => {
                "an entry of its list is damaged, and what belongs to it could not be kept"
            }
            Self::Name => "a name in its list is empty or has a folder separator in it",
            Self::Repeated => {
                "its list has the same name twice in one folder, and programs use only the last"
            }
            Self::NotUnicode => {
                "a name or another text in its list is not Unicode and could not be written back"
            }
        })
    }
}

impl fmt::Display for NameProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Empty => "a name is empty",
            Self::Current => "“.” is not the name of a file",
            Self::Parent => "“..” is not the name of a file",
            Self::Slash => "a slash separates folders",
            Self::Backslash => "programs on Windows read a backslash as a folder separator",
            Self::Zero => "no system allows a zero byte in a name",
            Self::Prototype => {
                "JavaScript gives “__proto__” a meaning of its own, so programs would not find the file"
            }
        })
    }
}
