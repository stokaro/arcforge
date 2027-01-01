//! Shared file-chooser options with a platform presentation hook.

use std::{future::Future, path::PathBuf, pin::Pin};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::AlertParent;

#[derive(Clone, Debug)]
pub enum FilePickerMode {
    Files {
        multiple: bool,
    },
    Folders {
        multiple: bool,
    },
    Save {
        name: String,
    },
    /// A fixed file type with the operation and preservation guarantee
    /// visible in the Mac save sheet.
    #[cfg(target_os = "macos")]
    SaveCopy {
        name: String,
        prompt: &'static str,
        message: &'static str,
    },
}

#[derive(Clone, Debug)]
pub struct FilePickerRequest {
    pub title: String,
    pub directory: Option<PathBuf>,
    pub mode: FilePickerMode,
    pub filter: Option<(String, String)>,
    /// The file types a save panel lets the user choose between, in place
    /// of `filter`: a Format pop-up on macOS, the "Save as type" list on
    /// Windows and the file chooser's filters on Linux. The panel reports
    /// the chosen one in [`Picked::format`].
    pub formats: Option<SaveFormats>,
    /// The panel asks the user to allow one file or folder rather than to
    /// choose any.
    pub access: Option<AccessQuestion>,
}

/// What a panel asks the user to allow, in an edition in the App Sandbox of
/// macOS. Choosing it in the panel is what allows it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccessQuestion {
    pub path: PathBuf,
    /// Whether `path` is a folder. One that holds it answers as well.
    pub folder: bool,
    /// A replace grant must select the open file itself.
    pub exact_file: bool,
    pub message: String,
    pub button: String,
    /// What the panel answers to another choice.
    pub correction: String,
}

/// One file type a save panel offers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SaveFormat {
    /// The type's name in the panel, such as "ZIP archive".
    pub name: String,
    /// The suffix without its leading dot. A compressed TAR's two suffixes
    /// stay together, as in `tar.gz`.
    pub extension: String,
    /// A pop-up menu puts a separator before this type, to group it with
    /// the types after it.
    pub separated: bool,
}

/// The file types of a save panel and the one chosen when it opens.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SaveFormats {
    /// The label beside a control that the panel adds for the types, such
    /// as "Format:" on macOS; Windows and Linux label their own list.
    pub label: String,
    pub formats: Vec<SaveFormat>,
    pub selected: usize,
    /// The resolved preset stem or the unmodified single input's name.
    /// The panel keeps it when switching types, as in `Notes.tar.gz` for a
    /// gzip file of `Notes.tar`. See [`arcforge_save_name::SaveTypes`].
    pub input: Option<String>,
}

impl SaveFormats {
    /// `name` with the suffix of the format at `chosen`, by the rule every
    /// platform's panel follows when its type changes
    /// ([`arcforge_save_name::SaveTypes::name_for`]): the longest known
    /// suffix that ends the name is replaced, and a name with none gets the
    /// chosen one.
    pub fn name_with_suffix(&self, name: &str, chosen: usize) -> String {
        let extensions = self.extensions();
        self.types(&extensions).name_for(name, None, chosen)
    }

    /// The name and the format of a panel's answer, `name` as typed, the
    /// panel opened with `suggested`, and the format the panel reported at
    /// `chosen` ([`arcforge_save_name::SaveTypes::answer`]): a suffix typed
    /// for another format chooses that format, and a name without an
    /// offered suffix gets the reported format's.
    pub fn answer(&self, name: &str, suggested: &str, chosen: usize) -> (String, usize) {
        let extensions = self.extensions();
        let types = self.types(&extensions);
        if name == suggested && chosen != self.selected {
            // Some choosers return the unchanged suggestion after a filter
            // switch. Apply the same suffix rule as an in-panel switch.
            (types.name_for(name, Some(self.selected), chosen), chosen)
        } else {
            types.answer(name, suggested, chosen)
        }
    }

    /// Each format's suffix, for [`arcforge_save_name::SaveTypes`].
    pub fn extensions(&self) -> Vec<&str> {
        self.formats
            .iter()
            .map(|format| format.extension.as_str())
            .collect()
    }

    fn types<'a>(&'a self, extensions: &'a [&'a str]) -> arcforge_save_name::SaveTypes<'a> {
        arcforge_save_name::SaveTypes {
            extensions,
            input: self.input.as_deref(),
        }
    }
}

/// What a file panel returned.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Picked {
    pub paths: Vec<PathBuf>,
    /// The index in [`FilePickerRequest::formats`] of the type the user
    /// chose, from a save panel that offered types.
    pub format: Option<usize>,
}

impl Picked {
    pub fn paths(paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            format: None,
        }
    }
}

/// Polled by the window's event loop. Platform presenters can keep their
/// thread-local window handles here while obtaining a parent identifier.
/// `None` is a canceled panel.
pub type FilePickerFuture = Pin<Box<dyn Future<Output = Result<Option<Picked>, String>>>>;

/// Returning `None` lets the workspace use its standard system picker.
pub type FilePickerPresenter = fn(&FilePickerRequest, AlertParent) -> Option<FilePickerFuture>;

impl FilePickerRequest {
    pub(crate) fn present<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        self,
        parent: &W,
    ) -> FilePickerFuture {
        // A test never opens a real panel on the machine running it; it
        // gets a picker that nobody answers.
        if cfg!(test) {
            return Box::pin(std::future::pending());
        }
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_parent(parent)
            .set_title(self.title);
        if let Some(directory) = self.directory {
            dialog = dialog.set_directory(directory);
        }
        if let Some((label, extension)) = self.filter {
            dialog = dialog.add_filter(label, &[extension]);
        }
        // Where no platform presenter offers the types, each becomes a
        // filter and the chosen one follows from the name's suffix.
        if let Some(formats) = &self.formats {
            for format in &formats.formats {
                dialog = dialog.add_filter(&format.name, &[&format.extension]);
            }
        }
        // On macOS, creating the future presents the sheet on the main thread.
        match self.mode {
            FilePickerMode::Files { multiple: true } => {
                let chosen = dialog.pick_files();
                Box::pin(async move { Ok(chosen.await.map(paths).map(Picked::paths)) })
            }
            FilePickerMode::Folders { multiple: true } => {
                let chosen = dialog.pick_folders();
                Box::pin(async move { Ok(chosen.await.map(paths).map(Picked::paths)) })
            }
            FilePickerMode::Files { multiple: false } => single(dialog.pick_file()),
            FilePickerMode::Folders { multiple: false } => single(dialog.pick_folder()),
            #[cfg(target_os = "macos")]
            FilePickerMode::SaveCopy { name, .. } => single(dialog.set_file_name(name).save_file()),
            FilePickerMode::Save { name } => {
                let chosen = dialog.set_file_name(name).save_file();
                let formats = self.formats;
                Box::pin(async move {
                    Ok(chosen.await.map(|file| {
                        let path = PathBuf::from(file);
                        let format = formats.as_ref().map(|formats| formats.suffix_of(&path));
                        Picked {
                            paths: vec![path],
                            format,
                        }
                    }))
                })
            }
        }
    }
}

impl SaveFormats {
    /// The format the name of `path` names, or the selected one when no
    /// offered suffix ends it. rfd does not report the filter the user
    /// chose, so the name alone decides: `Notes.tar.gz` is a gzip file of
    /// the one input `Notes.tar` and otherwise a TAR with gzip.
    pub(crate) fn suffix_of(&self, path: &std::path::Path) -> usize {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy())
            .unwrap_or_default();
        let extensions = self.extensions();
        self.types(&extensions)
            .type_of(&name)
            .unwrap_or(self.selected)
    }
}

fn single(
    chosen: impl Future<Output = Option<rfd::FileHandle>> + Send + 'static,
) -> FilePickerFuture {
    Box::pin(async move { Ok(chosen.await.map(|file| Picked::paths(vec![file.into()]))) })
}

fn paths(files: Vec<rfd::FileHandle>) -> Vec<PathBuf> {
    files.into_iter().map(PathBuf::from).collect()
}
