//! What Finder does not say about an archive's folder: that a program waits
//! for a file whose data comes late, and that the archive has changed.

use arcforge_core::archive::{EntryId, escape_display};
use arcforge_platform_fs::archive_folders::{LongRead, MountKey, MountedArchive};

use super::{ChangedFolder, FolderSession, Integration};
use crate::ArchiveWorkspace;

fn waiting(read: &LongRead) -> String {
    let name = escape_display(&read.name);
    let done = (read.total > 0).then(|| {
        let percent = u128::from(read.decoded) * 100 / u128::from(read.total);
        format!(": {}%", percent.min(100))
    });
    format!(
        "A program is waiting for “{name}”{}",
        done.unwrap_or_default()
    )
}

fn changed(folder: &ChangedFolder) -> String {
    let label = escape_display(&folder.label);
    if folder.replaced {
        format!("“{label}” changed. Its folder in Finder showed the old version.")
    } else {
        format!("“{label}” is not there any more. Its folder in Finder closes.")
    }
}

impl ArchiveWorkspace {
    pub(super) fn folder_session(&self) -> Option<FolderSession> {
        match &self.archive_folders.integration {
            Integration::Available(actions) => actions.session,
            _ => None,
        }
    }

    /// The archives that are open in Finder.
    pub fn open_archive_folders(&self) -> &[MountedArchive] {
        &self.archive_folders.mounts
    }

    /// Why this edition or this Mac opens no archive as a folder.
    pub fn archive_folder_restriction(&self) -> Option<&'static str> {
        self.archive_folders
            .restriction()
            .map(|reason| reason.explanation())
    }

    /// A new version that the user wants as a folder. The desktop knows
    /// which window has the archive.
    pub fn take_folder_request(&mut self) -> Option<std::path::PathBuf> {
        self.folder_request.take()
    }

    pub(crate) fn stop_folder_read(&self, key: &MountKey, entry: u64) {
        if let Some(session) = self.folder_session() {
            (session.stop_read)(key, entry);
        }
    }

    /// The entry a program waits for, if this window shows its archive.
    fn awaited_entry(&self, folder: &MountedArchive, read: &LongRead) -> Option<EntryId> {
        let origin = folder.origin.as_ref()?;
        let document = self.document.as_ref()?;
        let source = &document.source;
        document.entry(read.entry)?;
        let same = std::path::absolute(source.path()).ok()? == origin.path
            && source.metadata_revision == origin.revision;
        (same && !self.source_changed && !self.levels.is_nested()).then_some(read.entry)
    }

    /// Whether there is something about a folder to show. The status bar is
    /// hidden otherwise.
    pub(crate) fn has_folder_rows(&self) -> bool {
        let folders = &self.archive_folders;
        folders.pending.is_some()
            || folders.looks_for_users()
            || folders.notice.as_ref() == Some(&self.status)
            || folders.mounts.iter().any(|folder| folder.read.is_some())
            || (self.folder_session()).is_some_and(|session| !(session.changed)().is_empty())
    }

    pub(crate) fn folder_rows(&mut self, ui: &mut egui::Ui) {
        if self.archive_folders.looks_for_users() {
            ui.spinner();
            ui.small("Checking whether programs are using the archive folders…");
            ui.separator();
        }
        let folders = &self.archive_folders.mounts;
        let row = folders
            .iter()
            .find_map(|folder| Some((folder.clone(), folder.read.clone()?)));
        if let Some((folder, read)) = row {
            let text = waiting(&read);
            ui.spinner();
            if ui
                .small_button("Stop")
                .on_hover_text("The program gets an error instead of the file")
                .clicked()
            {
                self.stop_folder_read(&folder.key, read.entry);
            }
            if let Some(entry) = self.awaited_entry(&folder, &read) {
                let ready = self.workspace_idle() && !self.blocks_selection;
                if ui
                    .add_enabled(ready, egui::Button::new("Extract…").small())
                    .on_hover_text("Extract the file with ArcForge, which has no time limit")
                    .clicked()
                {
                    // The program goes on waiting. Only the user knows
                    // whether it still has to.
                    let context = ui.ctx().clone();
                    self.extract_entry(entry, &context);
                }
            }
            ui.small(&text).on_hover_text(&text);
            ui.separator();
        }
        let Some(session) = self.folder_session() else {
            return;
        };
        if let Some(folder) = (session.changed)().first() {
            let text = changed(folder);
            let ready = self.workspace_idle() && !self.blocks_selection;
            if folder.replaced
                && ui
                    .add_enabled(ready, egui::Button::new("Open New Version").small())
                    .on_hover_text("Open the changed archive as a folder in Finder")
                    .clicked()
            {
                // The notice goes when the new version is there.
                self.folder_request = Some(folder.path.clone());
            }
            if ui.small_button("Dismiss").clicked() {
                (session.dismiss)(&folder.path);
            }
            ui.small(&text).on_hover_text(&text);
            ui.separator();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_shows_a_percentage_only_when_the_amount_is_known() {
        let mut read = LongRead {
            entry: 7,
            name: "Late.txt".into(),
            decoded: 45,
            total: 0,
        };
        assert_eq!(waiting(&read), "A program is waiting for “Late.txt”");
        read.total = 100;
        assert_eq!(waiting(&read), "A program is waiting for “Late.txt”: 45%");
        read.decoded = 101;
        assert!(waiting(&read).ends_with(": 100%"));
    }
}
