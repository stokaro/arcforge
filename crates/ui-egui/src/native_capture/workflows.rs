//! Scenes 151 to 154 of the Windows and Linux runs: Direct Mode saving a
//! rename at once (#102), and Collect Mode gathering two copied files for
//! New Archive (#103). Scene 150, the rendered Markdown preview (#330), is
//! an ordinary entry scene.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::super::{ArchiveWorkspace, WorkspaceCommand, direct_mode};
use super::{ReadyAssistant, ReadyInputAlert, ReadyScene, Scene};

/// The copy of the demo archive that Direct Mode saves over, so the demo
/// archive itself stays as it was.
pub(super) const DIRECT_FIXTURE: &str = "workspace-direct.zip";
/// The entry scene 152 renames, and its new name.
pub(super) const DIRECT_RENAMED_FROM: &str = "Documents/Release-notes.md";
pub(super) const DIRECT_RENAMED_TO: &str = "Documents/Changes.md";
/// The files the harness made for Collect Mode, in two folders of the
/// capture directory.
const COLLECT_INPUTS: [&str; 2] = ["Agenda.txt", "Collect inputs/Itinerary.txt"];

/// Direct Mode on the copy: its alert, or the archive after a rename it
/// saved.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyDirectMode {
    pub archive_name: String,
    pub snapshot_id: String,
    pub on: bool,
    /// What the window says while the mode is on: the status bar's text,
    /// and the macOS subtitle.
    pub indicator: Option<&'static str>,
    pub subtitle: String,
    /// The archive's entries as the open snapshot lists them.
    pub entries: Vec<String>,
    pub selected: Option<String>,
    /// The selected entry's preview is shown, rendered.
    pub preview_rendered: bool,
    pub dirty: bool,
    pub status: String,
    pub error: Option<String>,
    pub alert: Option<ReadyInputAlert>,
}

/// A window without an archive that collects copied files, and the page
/// that New Archive from Collection opens.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyCollect {
    /// The collected items, relative to the capture directory, with `/`.
    pub items: Vec<String>,
    pub indicator: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub assistant: Option<ReadyAssistant>,
}

impl ArchiveWorkspace {
    /// Scene 151 opens the copy and asks to turn Direct Mode on; the
    /// observer chooses Turn On in the platform's alert. Scene 152 renames
    /// the Markdown file through the inline editor, which the shell types
    /// into, and waits for the save Direct Mode starts.
    pub(super) fn prepare_direct_mode_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        if self.source_changed {
            return Err("the Direct Mode copy changed on disk during the capture".into());
        }
        if self.current.is_some() {
            return Ok(None);
        }
        let target = saved_copy.with_file_name(DIRECT_FIXTURE);
        let document = match self.document.clone() {
            Some(document) if document.snapshot.path() == target => document,
            _ if scene == Scene::DirectModeAlert => {
                if self.transition.is_some() {
                    return Err("Direct Mode capture found an unexpected prompt".into());
                }
                self.open(target, context);
                return Ok(None);
            }
            _ => return Err("Direct Mode capture lost the copy it saves".into()),
        };
        let has = |name: &str| {
            document
                .snapshot
                .entries
                .iter()
                .any(|entry| entry.name.display == name)
        };
        let alert = match scene {
            Scene::DirectModeAlert => {
                if self.direct_mode || !has(DIRECT_RENAMED_FROM) {
                    return Err("Direct Mode was on, or the copy changed, before its alert".into());
                }
                if self.transition.is_none() {
                    if !document.direct_mode.available {
                        return Err(format!(
                            "Direct Mode is not offered for the copy: {}",
                            self.direct_mode_unavailable().unwrap_or("no reason given")
                        ));
                    }
                    // Wait for anything still running after the open.
                    if self.can_toggle_direct_mode() {
                        self.dispatch_command(WorkspaceCommand::ToggleDirectMode, context);
                    }
                    return Ok(None);
                }
                // The shell presents the alert after this frame.
                if !self.alert_on_screen() {
                    return Ok(None);
                }
                Some(
                    self.transition_alert()
                        .ok_or("the Direct Mode alert has no text")?
                        .into(),
                )
            }
            Scene::DirectModeRename => {
                // The observer's Turn On is applied on a later frame.
                if self.transition.is_some() {
                    return Ok(None);
                }
                if !self.direct_mode {
                    return Err("Turn On did not turn Direct Mode on".into());
                }
                if has(DIRECT_RENAMED_FROM) {
                    // The name is typed, or the change waits for its save.
                    if self.inline_rename.is_some()
                        || self.edit_pending
                        || self.direct_save_due
                        || self.has_unsaved_changes()
                    {
                        return Ok(None);
                    }
                    let selected = self
                        .selected
                        .and_then(|id| document.entry(id))
                        .is_some_and(|entry| entry.name.display == DIRECT_RENAMED_FROM);
                    if !selected {
                        self.select_capture_entry(&document, DIRECT_RENAMED_FROM, context)?;
                    } else if self.toolbar_state().can_rename {
                        self.dispatch_command(WorkspaceCommand::RenameSelected, context);
                    }
                    // Otherwise the selection's preview is still loading.
                    return Ok(None);
                }
                if !has(DIRECT_RENAMED_TO) {
                    return Err("the Direct Mode save lost the renamed file".into());
                }
                if self.has_unsaved_changes() || self.direct_save_due {
                    return Err("the Direct Mode save left the rename staged".into());
                }
                // The renamed file is selected again and previewed.
                let shown = self.selected.and_then(|id| {
                    let entry = document.entry(id)?;
                    let preview = self.preview.as_ref()?;
                    (entry.name.display == DIRECT_RENAMED_TO
                        && preview.preview.entry_id == id
                        && preview.preview.crc32_verified)
                        .then_some(())
                });
                if shown.is_none() {
                    context.request_repaint_after(Duration::from_millis(50));
                    return Ok(None);
                }
                None
            }
            _ => unreachable!("only the Direct Mode scenes prepare this capture"),
        };
        let selected = self
            .selected
            .and_then(|id| document.entry(id))
            .map(|entry| entry.name.display.clone());
        let preview_rendered = self.preview.as_ref().is_some_and(|preview| {
            self.preview_show_image
                && !preview.pdf
                && preview.image.is_none()
                && preview.formatted.is_some()
        });
        Ok(Some(ReadyScene::DirectMode(ReadyDirectMode {
            archive_name: super::super::archive_label(document.snapshot.path()),
            snapshot_id: document.snapshot.id.clone(),
            on: self.direct_mode,
            indicator: self.direct_mode.then_some(direct_mode::ACTIVE),
            subtitle: self.toolbar_state().subtitle,
            entries: document
                .snapshot
                .entries
                .iter()
                .filter(|entry| !entry.is_directory)
                .map(|entry| entry.name.display.clone())
                .collect(),
            selected,
            preview_rendered,
            dirty: self.has_unsaved_changes(),
            status: self.status.clone(),
            error: self.error.clone(),
            alert,
        })))
    }

    /// Scene 153 closes the copy, turns Collect Mode on in the empty
    /// window and puts two files of the capture directory on the system
    /// clipboard, as a file manager's Copy does; the mode's own look at
    /// the clipboard takes them. Scene 154 chooses New Archive from
    /// Collection, whose window the next scene closes.
    pub(super) fn prepare_collect_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        // Scene 154 shows the window of New Archive.
        if self.current.is_some() || self.new_archive.is_none() && self.close_every_form() {
            return Ok(None);
        }
        let folder = saved_copy.parent().ok_or("the capture has no directory")?;
        let inputs: Vec<PathBuf> = COLLECT_INPUTS
            .iter()
            .map(|input| {
                input
                    .split('/')
                    .fold(folder.to_owned(), |path, part| path.join(part))
            })
            .collect();
        let assistant = match scene {
            Scene::CollectMode => {
                if self.document.is_some() || self.initial_path.is_some() {
                    if self.transition.is_some() {
                        return Err("closing the Direct Mode copy asked a question".into());
                    }
                    self.close(context);
                    return Ok(None);
                }
                if self.collection.is_none() {
                    if !self.can_toggle_collect() {
                        return Err(self
                            .collect_unavailable()
                            .unwrap_or_else(|| "Collect Mode is not in this edition".into()));
                    }
                    self.capture_collect_copied = false;
                    self.dispatch_command(WorkspaceCommand::ToggleCollectMode, context);
                    return Ok(None);
                }
                if !self.capture_collect_copied {
                    match self
                        .with_file_clipboard(|clipboard| clipboard.write_files(&inputs, false))
                    {
                        Some(Ok(())) => self.capture_collect_copied = true,
                        Some(Err(error)) => {
                            return Err(format!("could not copy the capture files: {error}"));
                        }
                        None => return Err("the window has no file clipboard".into()),
                    }
                    return Ok(None);
                }
                // Collect Mode looks at the clipboard about once a second.
                if self.collected_items().is_empty() {
                    context.request_repaint_after(Duration::from_millis(100));
                    return Ok(None);
                }
                None
            }
            Scene::ArchiveFromCollection => {
                if self.collection.is_none() {
                    return Err("Collect Mode ended before New Archive from Collection".into());
                }
                if self.new_archive.is_none() {
                    if !self.can_create_from_collection() {
                        return Err("New Archive from Collection is unavailable".into());
                    }
                    self.dispatch_command(WorkspaceCommand::NewArchiveFromCollection, context);
                    if self.new_archive.is_none() {
                        return Err("New Archive from Collection did not open its window".into());
                    }
                    // This scene verifies both file names on the Files page.
                    self.apply_form_event(
                        crate::FormWindow::NewArchive,
                        arcforge_form::FormEvent::Detail(true),
                        context,
                    );
                    return Ok(None);
                }
                let assistant = self.capture_assistant(context)?;
                if assistant.is_none() {
                    return Ok(None);
                }
                assistant
            }
            _ => unreachable!("only the Collect Mode scenes prepare this capture"),
        };
        let items = self
            .collected_items()
            .iter()
            .map(|item| {
                item.strip_prefix(folder).map_or_else(
                    |_| item.display().to_string(),
                    |relative| {
                        relative
                            .components()
                            .map(|part| part.as_os_str().to_string_lossy())
                            .collect::<Vec<_>>()
                            .join("/")
                    },
                )
            })
            .collect();
        Ok(Some(ReadyScene::Collect(ReadyCollect {
            items,
            indicator: self.collect_indicator(),
            status: self.status.clone(),
            error: self.error.clone(),
            assistant,
        })))
    }
}
