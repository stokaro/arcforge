//! Sharing hands the saved archive to the system. The Inspector selection
//! and the temporary files used for Open With are unrelated to this action.

use super::{ArchiveWorkspace, PreparedDocument};
use arcforge_core::archive::ArchiveError;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak, mpsc};

/// A pending request owned by the document window. The desktop supplies
/// the system reference type so the workspace never has to open AppKit.
pub struct ArchiveShare<T> {
    document: Weak<PreparedDocument>,
    generation: u64,
    result: mpsc::Receiver<Result<Option<T>, ArchiveError>>,
}

impl ArchiveWorkspace {
    pub fn can_share_archive(&self) -> bool {
        self.workspace_idle()
            && self.transition.is_none()
            && self.inline_rename.is_none()
            && !self.source_changed
            && !self.has_unsaved_changes()
            && !self.levels.is_nested()
            && self
                .document
                .as_ref()
                .is_some_and(|doc| doc.share_file.is_some())
    }

    pub fn request_macos_share<T: Send + 'static>(
        &mut self,
        context: &egui::Context,
        pending: &mut Option<ArchiveShare<T>>,
        bind: impl FnOnce(&Path) -> Option<(T, PathBuf)> + Send + 'static,
    ) {
        if pending.is_some() || !self.can_share_archive() {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        let (sender, result) = mpsc::channel();
        let owner = Arc::downgrade(&document);
        let repaint = context.clone();
        let worker = std::thread::Builder::new()
            .name("archive-share".into())
            .spawn(move || {
                if let Some(file) = &document.share_file {
                    let item = document
                        .source
                        .check_backing()
                        .and_then(|()| file.bind(bind));
                    let _ = sender.send(item);
                }
                repaint.request_repaint();
            });
        match worker {
            Ok(_) => {
                *pending = Some(ArchiveShare {
                    document: owner,
                    generation: self.generation,
                    result,
                })
            }
            Err(error) => self.status = format!("Could not check the file to share. {error}"),
        }
    }

    pub fn take_macos_share<T>(&mut self, request: &mut Option<ArchiveShare<T>>) -> Option<T> {
        let pending = request.take()?;
        if pending.generation != self.generation
            || !self
                .document
                .as_ref()
                .is_some_and(|doc| pending.document.as_ptr() == Arc::as_ptr(doc))
            || !self.can_share_archive()
        {
            return None;
        }
        match pending.result.try_recv() {
            Ok(Ok(Some(item))) => return Some(item),
            Ok(Ok(None)) => {
                self.status = "This file cannot be shared from its current location.".into()
            }
            Ok(Err(error)) => {
                self.source_changed |= error == ArchiveError::SourceChanged;
                self.status = format!("Could not share the saved archive. {error}");
            }
            Err(mpsc::TryRecvError::Empty) => *request = Some(pending),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.status = "Could not check the file to share.".into();
            }
        }
        None
    }
}
