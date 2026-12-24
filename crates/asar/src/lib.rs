//! Read, change and create ASAR archives, the format in which Electron apps
//! keep their files.
//!
//! An ASAR archive is a list of files in JSON and then their data, not
//! compressed. This crate reads the list, reads single files with their
//! SHA-256 compared, and writes a changed archive that keeps all it was not
//! asked to change. It is made for archives from anywhere: a damaged or
//! hostile one gives an [`Error`] and no panic, and [`Limits`] bound the
//! memory that opening one takes.
//!
//! The crate opens no files itself. It reads from any [`Read`] with [`Seek`]
//! and never has the whole archive in memory.
//!
//! [`Read`]: std::io::Read
//! [`Seek`]: std::io::Seek
//!
//! # Reading
//!
//! ```
//! use std::io::{Cursor, Read as _};
//! use arcforge_asar::{Archive, Kind};
//! # let mut bytes = Cursor::new(Vec::new());
//! # let empty = Archive::empty();
//! # let mut changes = arcforge_asar::Changes::new();
//! # changes.add_file("lib/index.js", 5, false, b"hello");
//! # empty.plan(changes, std::io::empty())?.write(&mut bytes, |data, out| out.write_all(*data))?;
//!
//! // `bytes` can as well be a `std::fs::File`.
//! let archive = Archive::open(&mut bytes)?;
//! for (index, entry) in archive.entries().iter().enumerate() {
//!     if let Kind::File(file) = entry.kind() {
//!         println!("{} has {} bytes", archive.path(index).unwrap(), file.size);
//!     }
//! }
//! let index = archive.find("lib/index.js").unwrap();
//! let mut text = String::new();
//! archive.read(index, &mut bytes)?.read_to_string(&mut text)?;
//! assert_eq!(text, "hello");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Changing
//!
//! [`Changes`] says what to do, [`Archive::plan`] checks that it can be done,
//! [`Plan::write`] writes a new archive, and [`Written::verify`] reads that
//! back. [`Archive::empty`] is the start of an archive that is not there yet.
//!
//! ```
//! use std::io::Cursor;
//! use arcforge_asar::{Archive, Changes};
//!
//! // A new archive with two files.
//! let mut old = Cursor::new(Vec::new());
//! let mut changes = Changes::new();
//! changes
//!     .add_file("package.json", 2, false, "{}")
//!     .add_file("lib/index.js", 5, false, "hello");
//! Archive::empty()
//!     .plan(changes, std::io::empty())?
//!     .write(&mut old, |text, output| output.write_all(text.as_bytes()))?;
//!
//! // The same archive with one file less and another path for the other.
//! let archive = Archive::open(&mut old)?;
//! let mut changes = Changes::<&str>::new();
//! changes
//!     .remove(archive.find("package.json").unwrap())
//!     .rename(archive.find("lib/index.js").unwrap(), "main.js");
//! let mut new = Cursor::new(Vec::new());
//! let written = archive
//!     .plan(changes, &mut old)?
//!     .write(&mut new, |text, output| output.write_all(text.as_bytes()))?;
//! let changed = Archive::open(&mut new)?;
//! written.verify(&changed, &mut new)?;
//! assert_eq!(changed.path(1).as_deref(), Some("main.js"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Files beside the archive
//!
//! An app can keep files outside its archive, most often programs and
//! libraries. The list marks them as `unpacked`, and they are in the folder
//! `app.asar.unpacked` beside `app.asar`, with the paths that they have in
//! the list. [`Data::Unpacked`] says so for a file. The caller opens such a
//! file and gives it to [`Archive::read_unpacked`]. Changes leave these files
//! and their entries alone.
//!
//! # Electron's checksum of the list
//!
//! An app can be built so that Electron compares the list of its archive with
//! a SHA-256 in the app when it starts, and ends when they differ. Electron
//! calls this ASAR integrity, does it on macOS and Windows, and has it turned
//! off unless the app turns it on. On macOS the checksum is in the
//! `Info.plist` of the app under `ElectronAsarIntegrity`, on Windows in a
//! resource of the program.
//!
//! Each change of an archive changes that checksum. [`Written::header_sha256`]
//! gives the new one, and [`Archive::header_sha256`] and [`Header::sha256`]
//! that of an archive that is there. Whoever builds the app can store it
//! there as 64 hexadecimal digits. This crate does not change the app, and a
//! signature of the app or of its installer no longer fits after a change
//! either way.
//!
//! The checksum is that of the JSON text without the padding after it. This
//! follows `archive.cc` of Electron and `getRawHeader` of `@electron/asar`,
//! as of December 2026, and Electron's page on [ASAR integrity].
//!
//! [ASAR integrity]: https://www.electronjs.org/docs/latest/tutorial/asar-integrity

#![forbid(unsafe_code)]

mod archive;
mod entry;
mod error;
mod header;
mod link;
mod list;
mod plan;
mod progress;
mod read;
mod tree;
mod write;

pub use archive::{Archive, Data};
pub use entry::{Checksum, ChecksumProblem, Entry, EntryProblem, File, Kind, Link, Sha256Sums};
pub use error::{Error, Limit, NameProblem, ReadOnly, Result, check_name};
pub use header::{Header, Limits};
pub use link::relative_target;
pub use plan::{Changes, Plan};
pub use progress::{Phase, Progress};
pub use read::FileReader;
pub use write::{Verified, Written};

/// The examples of the README are compiled with the tests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

/// How much is read at once.
const CHUNK: usize = 64 * 1024;

/// The size of the largest file that Electron finds in an archive.
///
/// Electron reads the size of a file as a signed number of 32 bits and takes
/// a file with a larger one for missing. This crate reads and writes larger
/// files all the same. `@electron/asar` adds no file of 2^32 bytes or more.
/// Both are as of December 2026. Older versions were not looked at.
pub const ELECTRON_MAX_SIZE: u64 = (1 << 31) - 1;
