//! Shared file-chooser options with a platform presentation hook.

use std::{future::Future, path::PathBuf, pin::Pin};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::AlertParent;

#[derive(Clone, Debug)]
pub enum FilePickerMode {
    Files { multiple: bool },
    Folders { multiple: bool },
    Save { name: String },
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
}

impl SaveFormats {
    /// `name` with the suffix of the format at `chosen`. The longest suffix
    /// of another offered format that ends the name is replaced, compared
    /// without case, and a name with none gets the suffix added, so a panel
    /// that leaves the name alone when the type changes, or a name typed
    /// with another suffix, still ends in the type the panel showed.
    pub fn name_with_suffix(&self, name: &str, chosen: usize) -> String {
        let Some(format) = self.formats.get(chosen) else {
            return name.to_owned();
        };
        let lower = name.to_lowercase();
        if lower.ends_with(&format!(".{}", format.extension.to_lowercase())) {
            return name.to_owned();
        }
        let stem = self
            .formats
            .iter()
            .map(|other| format!(".{}", other.extension.to_lowercase()))
            .filter(|suffix| lower.len() > suffix.len() && lower.ends_with(suffix.as_str()))
            .max_by_key(String::len)
            .and_then(|suffix| name.get(..name.len() - suffix.len()))
            .unwrap_or(name);
        format!("{stem}.{}", format.extension)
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
    /// The format whose suffix ends `path`'s name, the longest first, or
    /// the selected one.
    fn suffix_of(&self, path: &std::path::Path) -> usize {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        self.formats
            .iter()
            .enumerate()
            .filter(|(_, format)| name.ends_with(&format!(".{}", format.extension.to_lowercase())))
            .max_by_key(|(_, format)| format.extension.len())
            .map_or(self.selected, |(index, _)| index)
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
