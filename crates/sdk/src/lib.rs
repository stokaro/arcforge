//! ArcForge's archive operations for other programs.
//!
//! This crate is a small, stable surface over the archive core that the
//! ArcForge application and command-line tool use: open and list an
//! archive, test it, extract it into a folder, create a new archive, and
//! save a copy without some entries or with an entry renamed. Every
//! operation runs on the calling thread, reports progress through a
//! [`Job`] and stops when the job is canceled. The safety rules are the
//! application's: extraction never writes outside its destination, limits
//! stop work before it reads or writes more than they allow, and a failed
//! or canceled save leaves the source archive as it was.
//!
//! ```no_run
//! use arcforge_sdk::{Archive, ExtractOptions, Job, OpenOptions};
//!
//! let job = Job::new();
//! let archive = Archive::open("photos.zip", &OpenOptions::default(), &job)?;
//! for entry in archive.entries() {
//!     println!("{} ({:?} bytes)", entry.path, entry.size);
//! }
//! let summary = archive.extract("photos", &ExtractOptions::default(), &job)?;
//! println!("{} files written", summary.files_written);
//! # Ok::<(), arcforge_sdk::Error>(())
//! ```
//!
//! The version starts at 0.1. Until 1.0 a minor version may change the API;
//! `cargo semver-checks` compares every change with the previous release.

mod archive;
mod capabilities;
mod create;
mod error;
mod folder;
mod job;
mod limits;
mod positioned;
mod zip;

pub use archive::{
    Archive, ChangedName, Entry, EntryId, EntryKind, ExtractOptions, ExtractSummary, OnConflict,
    OpenOptions, Operation, SaveSummary, SaveTo, TestOutcome, TestSummary,
};
pub use capabilities::{CapabilityReport, capabilities};
pub use create::{CreateOptions, CreateSummary, Format, create};
pub use error::{Error, ErrorCode, Result};
pub use folder::{FolderId, FolderIndex, FolderItem, FolderOmission, FolderPlatform};
pub use job::{CancelHandle, Job, Phase, Progress};
pub use limits::Limits;
pub use positioned::{DecodedCache, PositionedMember, PositionedReads};
pub use zip::{AddedEntry, EntryOptions, ZipMethod, ZipOptions, ZipSummary, ZipWriter};

/// The version of ArcForge this library was built from.
pub const VERSION: &str = arcforge_core::VERSION;

/// Compiles the Rust examples of the library guide.
#[cfg(doctest)]
#[doc = include_str!("../../../docs/library.md")]
mod library_guide {}

#[cfg(test)]
mod tests {
    use super::*;

    /// Programs share archives and jobs between threads: an archive
    /// serves several reading calls at once, and a job is canceled from
    /// another thread than the one that runs it.
    #[test]
    fn archives_and_jobs_cross_threads() {
        fn shared<T: Send + Sync>() {}
        shared::<Archive>();
        shared::<FolderIndex>();
        shared::<Job>();
        shared::<CancelHandle>();
        shared::<Error>();
        shared::<CapabilityReport>();
    }

    /// A program can start a ZIP on one thread and go on with it on another.
    #[test]
    fn a_zip_writer_goes_to_another_thread() {
        fn sent<T: Send>() {}
        sent::<ZipWriter<std::fs::File>>();
    }
}
