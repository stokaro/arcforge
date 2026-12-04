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
}

/// Polled by the window's event loop. Platform presenters can keep their
/// thread-local window handles here while obtaining a parent identifier.
pub type FilePickerFuture = Pin<Box<dyn Future<Output = Result<Option<Vec<PathBuf>>, String>>>>;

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
        // On macOS, creating the future presents the sheet on the main thread.
        match self.mode {
            FilePickerMode::Files { multiple: true } => {
                let chosen = dialog.pick_files();
                Box::pin(async move { Ok(chosen.await.map(paths)) })
            }
            FilePickerMode::Folders { multiple: true } => {
                let chosen = dialog.pick_folders();
                Box::pin(async move { Ok(chosen.await.map(paths)) })
            }
            FilePickerMode::Files { multiple: false } => single(dialog.pick_file()),
            FilePickerMode::Folders { multiple: false } => single(dialog.pick_folder()),
            FilePickerMode::Save { name } => single(dialog.set_file_name(name).save_file()),
        }
    }
}

fn single(
    chosen: impl Future<Output = Option<rfd::FileHandle>> + Send + 'static,
) -> FilePickerFuture {
    Box::pin(async move { Ok(chosen.await.map(|file| vec![file.into()])) })
}

fn paths(files: Vec<rfd::FileHandle>) -> Vec<PathBuf> {
    files.into_iter().map(PathBuf::from).collect()
}
