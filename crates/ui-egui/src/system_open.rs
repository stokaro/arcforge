//! Files the operating system asks this window to open, such as a macOS
//! open-documents event from Finder, the Dock or a Quick Look extension.
//!
//! The window holds one archive. A request takes the same path as a file
//! chosen in the Open panel: staged edits are asked about first, and a
//! failure is reported as Open reports it. While Open is unavailable (a job,
//! an alert or a sheet, an Open panel, a password prompt), the request
//! waits, and the newest request replaces one that is still waiting, as
//! does a file the user opens meanwhile. Of several files, the first opens,
//! and the others are named in the window's message line once it has,
//! with the number of files the system could not find. A request of
//! files that were all not found reports them at once and opens nothing.
//!
//! macOS records each open it sends in an attribute of the file, which
//! moves the file's change time. A request that names the archive the
//! window shows tells its snapshot when it came, so that record is no
//! change of the archive if the window keeps it, such as when the user
//! cancels to keep staged edits or saves them first.

use std::path::{Path, PathBuf};

use super::{ArchiveWorkspace, archive_label};

/// How many of the files that were not opened the message names.
const NAMED_FILES: usize = 3;

/// A request the window has not acted on yet.
pub(super) struct SystemOpen {
    paths: Vec<PathBuf>,
    unresolved: usize,
}

/// The files of a request that were left out, shown once its first opens.
pub(super) struct NotOpened {
    opened: PathBuf,
    message: String,
}

impl ArchiveWorkspace {
    /// Open files the operating system asked for, in this window, as if the
    /// first had been chosen in the Open panel. See the module documentation
    /// for the policy. `unresolved` counts the request's files that the
    /// system could not find, such as a bookmark to a file deleted since;
    /// the message line reports them. It draws nothing, so it may be called
    /// while the window is hidden; an alert it needs waits for the next
    /// `show`.
    pub fn open_files_from_system(
        &mut self,
        paths: Vec<PathBuf>,
        unresolved: usize,
        context: &egui::Context,
    ) {
        if let Some(document) = &self.document {
            for path in &paths {
                document.source.note_system_open(path);
            }
        }
        if paths.is_empty() {
            // Nothing to open: a request that is waiting keeps waiting.
            if unresolved > 0 {
                eprintln!("arcforge: open request served: none of its files was found");
                self.error = Some(not_found_message(unresolved));
                context.request_repaint();
            }
            return;
        }
        self.system_open = Some(SystemOpen { paths, unresolved });
        self.not_opened = None;
        // Now, also for a window that is minimized or covered: the desktop
        // calls this from eframe's logic pass, which runs without `show`.
        self.service_system_open(context);
        if self.system_open.is_some() {
            eprintln!("arcforge: open request waits for the current task");
        }
        context.request_repaint();
    }

    /// Act on a waiting request once Open is available.
    pub(super) fn service_system_open(&mut self, context: &egui::Context) {
        if self.system_open.is_none()
            // Also waits for an open extraction form, whose options would be lost.
            || !self.can_open_archive()
            // A transition that is saving leaves the workspace idle, but its
            // own Open or Close comes next.
            || self.transition.is_some()
            || self.password_pending()
        {
            return;
        }
        let Some(SystemOpen {
            mut paths,
            unresolved,
        }) = self.system_open.take()
        else {
            return;
        };
        let first = paths.remove(0);
        let message: Vec<String> = [
            (!paths.is_empty()).then(|| not_opened_message(&paths)),
            (unresolved > 0).then(|| not_found_message(unresolved)),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !message.is_empty() {
            self.not_opened = Some(NotOpened {
                opened: first.clone(),
                message: message.join(" "),
            });
        }
        self.show_open_path = false;
        eprintln!(
            "arcforge: open request served: opening the first of {} file(s)",
            paths.len() + 1
        );
        self.open(first, context);
    }

    /// The status bar's line while a request waits.
    pub(super) fn system_open_waiting(&self) -> Option<String> {
        let first = self.system_open.as_ref()?.paths.first()?;
        let after = if self.extraction.open {
            "you finish or cancel the extraction"
        } else {
            "the current task ends"
        };
        Some(format!("“{}” opens when {after}.", archive_label(first)))
    }

    /// The document at `path` has opened; name the files its request left
    /// out.
    pub(super) fn report_not_opened(&mut self, path: &Path) {
        if let Some(note) = self.not_opened.take()
            && note.opened == path
        {
            self.error = Some(note.message);
        }
    }

    /// The open of `path` was refused or failed; its request is over.
    pub(super) fn forget_not_opened(&mut self, path: Option<&Path>) {
        if path.is_none_or(|path| {
            self.not_opened
                .as_ref()
                .is_some_and(|note| note.opened == path)
        }) {
            self.not_opened = None;
        }
    }
}

fn not_found_message(unresolved: usize) -> String {
    match unresolved {
        1 => "1 file could not be found.".into(),
        count => format!("{count} files could not be found."),
    }
}

fn not_opened_message(paths: &[PathBuf]) -> String {
    let mut names: Vec<String> = paths
        .iter()
        .take(NAMED_FILES)
        .map(|path| format!("“{}”", archive_label(path)))
        .collect();
    let more = paths.len().saturating_sub(NAMED_FILES);
    if more > 0 {
        names.push(format!("and {more} more"));
    }
    match paths {
        [_] => format!(
            "Did not open {}. This window shows one archive at a time.",
            names.join("")
        ),
        _ => format!(
            "Did not open {} more files: {}. This window shows one archive at a time.",
            paths.len(),
            names.join(", ")
        ),
    }
}
