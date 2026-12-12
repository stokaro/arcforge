//! What an extraction wrote, looked at again right before its archive goes.
//! A program of the plan runs in between, and a retry can come much later.
//! Once an extracted file is gone or was cut, the archive is the only whole
//! copy of it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::files::Kept;
use super::plan::shown;
use super::report::KeptReason;
use super::work::Work;
use crate::archive::ExtractionReport;

/// Every file, link and folder of the archive where it was extracted to.
#[derive(Debug)]
pub(super) struct Outputs {
    folder: PathBuf,
    items: Vec<(String, State)>,
}

#[derive(Debug, Eq, PartialEq)]
enum State {
    Folder,
    File {
        size: u64,
        modified: Option<SystemTime>,
    },
    /// With its target, and without what is there.
    Link(PathBuf),
    Other,
}

impl State {
    fn read(path: &Path) -> io::Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        let kind = metadata.file_type();
        Ok(if kind.is_symlink() {
            Self::Link(fs::read_link(path)?)
        } else if kind.is_dir() {
            Self::Folder
        } else if kind.is_file() {
            Self::File {
                size: metadata.len(),
                modified: metadata.modified().ok(),
            }
        } else {
            Self::Other
        })
    }
}

impl Outputs {
    /// The outputs of `report` below `folder` as they are right after the
    /// extraction, or why one of them is not there.
    pub fn read(folder: &Path, report: &ExtractionReport) -> Result<Self, String> {
        let mut items = Vec::with_capacity(report.outputs.len());
        for output in &report.outputs {
            let path = folder.join(output);
            let state = State::read(&path)
                .map_err(|error| format!("“{}” {}", shown(&path), missing(&error)))?;
            items.push((output.clone(), state));
        }
        Ok(Self {
            folder: folder.to_owned(),
            items,
        })
    }

    pub fn check_unchanged(&self, work: &mut Work<'_>) -> Result<(), Kept> {
        for (output, before) in &self.items {
            work.check()?;
            let path = self.folder.join(output);
            let how = match State::read(&path) {
                Ok(now) if now == *before => continue,
                Ok(_) => "has changed".to_owned(),
                Err(error) => missing(&error),
            };
            return Err(Kept::new(
                KeptReason::NotVerified,
                format!("“{}”, which was extracted, {how}", shown(&path)),
            ));
        }
        Ok(())
    }
}

fn missing(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => "is not there any more".into(),
        _ => format!("cannot be read: {error}"),
    }
}
