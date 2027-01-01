//! Moving, renaming and trashing the opened archive file (#141): the Move
//! menu of the macOS toolbar, and File > Rename Archive… and Move Archive To
//! on Windows and Linux. Entries inside the archive move with drag and drop
//! instead.
//!
//! Staged edits are asked about first through the document lifecycle. The
//! file moves on a thread of its own; the window then shows the archive at
//! its new path, or the empty document after Move to Trash. A failure keeps
//! the file, the document and its edits as they were.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use arcforge_core::archive::{ArchiveError, CancellationToken, MovedFile, move_file};
use raw_window_handle::RawWindowHandle;

use super::file_access::Need;
use super::filesystem::{PlaceStatus, outside_container};
use super::lifecycle::Transition;
use super::row_menu::{MenuCommand, MenuEntry};
use super::{ArchiveWorkspace, NativePickerPurpose, WorkspaceCommand, archive_label, native_path};

/// A folder the Move menu offers, as BetterZip's default places are.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Place {
    Documents,
    Desktop,
    Downloads,
}

impl Place {
    pub const ALL: [Self; 3] = [Self::Documents, Self::Desktop, Self::Downloads];

    pub fn title(self) -> &'static str {
        match self {
            Self::Documents => "Documents",
            Self::Desktop => "Desktop",
            Self::Downloads => "Downloads",
        }
    }

    pub fn path(self) -> Option<PathBuf> {
        match self {
            Self::Documents => dirs::document_dir(),
            Self::Desktop => dirs::desktop_dir(),
            Self::Downloads => dirs::download_dir(),
        }
        .map(outside_container)
        .filter(|path| path.is_dir())
    }
}

/// Where the archive file goes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MoveTarget {
    /// The system Trash, or the Recycle Bin on Windows.
    Trash,
    Place(Place),
    /// A folder the user added to Files, by its position in that list.
    Favorite(usize),
    /// Other Folder… and File > Move To…: the native folder panel.
    ChooseFolder,
    /// File > Rename…: the native save panel in the archive's folder.
    Rename,
}

/// A [`MoveTarget`] as it was when the user chose it. Saving the edits can
/// take a while, and the list of folders may change meanwhile.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Move {
    Trash,
    Into(PathBuf),
    ChooseFolder,
    Rename,
}

/// The Trash in the platform's words, for the menu item.
pub const MOVE_TO_TRASH: &str = if cfg!(windows) {
    "Move to Recycle Bin"
} else {
    "Move to Trash"
};

/// Choose a folder from the Move menu; Windows writes it in sentence case.
const OTHER_FOLDER: &str = "Other Folder…";

/// Opens Settings at the folders the menu lists.
const EDIT_PLACES: &str = "Edit Places…";

/// A folder the user added to Files, as the Move menu lists it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MovePlace {
    /// The name in Files, and the folder's path too where another folder of
    /// the menu has the same name.
    pub label: String,
    /// The folder was there when the Files pane last looked.
    pub available: bool,
}

/// The items for the file itself in the archive menu of the drawn toolbar,
/// which macOS has when the AppKit shell could not attach.
pub(super) const ARCHIVE_FILE_ITEMS: [(&str, MoveTarget); 2] = [
    ("Rename Archive…", MoveTarget::Rename),
    ("Move Archive To…", MoveTarget::ChooseFolder),
];

pub(super) const TRASH_NAME: &str = if cfg!(windows) {
    "the Recycle Bin"
} else {
    "the Trash"
};

enum Outcome {
    Moved {
        file: MovedFile,
        remember_destination: bool,
    },
    /// The folder has a file or folder of the archive's name.
    NameTaken(PathBuf),
    Trashed,
}

/// A move or trash running on its own thread.
pub(super) struct Relocating {
    source: PathBuf,
    cancel: CancellationToken,
    result: mpsc::Receiver<Result<Outcome, String>>,
}

#[cfg(all(test, target_os = "macos"))]
impl Relocating {
    pub(super) fn verified_copy(source: PathBuf, path: PathBuf, reason: &str) -> Self {
        let (sender, result) = mpsc::channel();
        sender
            .send(Ok(Outcome::Moved {
                file: MovedFile {
                    path,
                    copied: true,
                    source_kept: Some(reason.into()),
                },
                remember_destination: true,
            }))
            .unwrap();
        Self {
            source,
            cancel: CancellationToken::new(),
            result,
        }
    }
}

/// The file type of the rename panel on Windows, for an archive of the format
/// `label`. Explorer hides the suffix unless the user wants to see it, and
/// then the panel does too. Only with a type does it put the suffix back on
/// the name that the user types.
pub(super) fn panel_type(label: &str, name: &str) -> Option<(String, String)> {
    let suffix = Path::new(name).extension()?.to_string_lossy();
    Some((format!("{label} archive"), suffix.into_owned()))
}

/// `chosen` with the whole suffix of `source`, for a TAR in a stream. The
/// panel of Windows hides and adds only the last part of a suffix, so a new
/// name for `Notes.tar.gz` comes back as `Trip.gz`.
pub(super) fn with_tar_suffix(source: &Path, chosen: &Path) -> Option<PathBuf> {
    let parts = |path: &Path| {
        let tar = path
            .file_stem()
            .map(Path::new)
            .and_then(Path::extension)
            .filter(|inner| inner.eq_ignore_ascii_case("tar"))
            .map(ToOwned::to_owned);
        (tar, path.extension().map(ToOwned::to_owned))
    };
    let (Some(tar), Some(outer)) = parts(source) else {
        return None;
    };
    let (None, Some(last)) = parts(chosen) else {
        return None;
    };
    if !last.eq_ignore_ascii_case(&outer) {
        return None;
    }
    let mut name = chosen.file_stem()?.to_owned();
    for part in [tar, last] {
        name.push(".");
        name.push(part);
    }
    Some(chosen.with_file_name(name))
}

impl ArchiveWorkspace {
    /// The archive file can be moved: it is open, it is a file on disk, and
    /// nothing else is working on it.
    pub fn can_move_archive(&self) -> bool {
        if self.is_unpacker() {
            return false;
        }
        self.relocating.is_none()
            && self.trash_request.is_none()
            && self.workspace_idle()
            && self.transition.is_none()
            // An archive inside another is no file of its own (#54).
            && !self.levels.is_nested()
            && self
                .document
                .as_ref()
                .is_some_and(|document| document.snapshot.path().is_file())
    }

    /// Move to Trash needs the platform's Trash.
    pub fn can_trash_archive(&self) -> bool {
        self.can_move_archive() && self.help.desktop.is_some()
    }

    /// The folders of Settings > Places for the Move menu (#67). Their state
    /// is the one the Files pane keeps, so a menu never waits for a network
    /// folder.
    pub(super) fn move_places(&self) -> Vec<MovePlace> {
        let roots = self
            .filesystem
            .as_ref()
            .map_or(&[][..], |files| files.roots());
        let others = |label: &str| {
            let places = self.favorite_places.iter().map(|place| &*place.label);
            places
                .chain(Place::ALL.map(Place::title))
                .filter(|other| *other == label)
                .count()
        };
        self.favorite_places
            .iter()
            .map(|place| MovePlace {
                label: if others(&place.label) > 1 {
                    format!("{} ({})", place.label, native_path::display(&place.path))
                } else {
                    place.label.clone()
                },
                available: !roots.iter().any(|root| {
                    root.path == place.path
                        && matches!(
                            root.status,
                            PlaceStatus::Missing | PlaceStatus::Unavailable(_)
                        )
                }),
            })
            .collect()
    }

    /// File > Move Archive To on Windows and Linux, as the toolbar's Move
    /// menu on macOS: the Trash, the usual folders that exist here, the
    /// folders the user added to Files, and a folder from the panel.
    pub(super) fn move_menu(&self) -> Vec<MenuEntry> {
        self.move_menu_for_places(
            Place::ALL
                .into_iter()
                .filter(|place| place.path().is_some()),
        )
    }

    pub(super) fn move_menu_for_places(
        &self,
        places: impl IntoIterator<Item = Place>,
    ) -> Vec<MenuEntry> {
        let movable = self.can_move_archive();
        let item = |title: &str, enabled: bool, target: MoveTarget| MenuEntry::Item {
            title: title.to_owned(),
            enabled,
            checked: None,
            radio: false,
            shortcut: None,
            command: MenuCommand::Workspace(WorkspaceCommand::MoveArchive(target)),
        };
        let mut entries = vec![
            // The Recycle Bin and the folders are names.
            item(MOVE_TO_TRASH, self.can_trash_archive(), MoveTarget::Trash),
            MenuEntry::Separator,
        ];
        entries.extend(
            places
                .into_iter()
                .map(|place| item(place.title(), movable, MoveTarget::Place(place))),
        );
        entries.extend(self.move_places().iter().enumerate().map(|(index, place)| {
            item(
                &place.label,
                movable && place.available,
                MoveTarget::Favorite(index),
            )
        }));
        // Without a folder the separator above is enough.
        if !matches!(entries.last(), Some(MenuEntry::Separator)) {
            entries.push(MenuEntry::Separator);
        }
        entries.push(item(
            &super::new_archive::platform_case(OTHER_FOLDER),
            movable,
            MoveTarget::ChooseFolder,
        ));
        entries.push(MenuEntry::Item {
            title: super::new_archive::platform_case(EDIT_PLACES),
            enabled: self.can_open_settings(),
            checked: None,
            radio: false,
            shortcut: None,
            command: MenuCommand::Workspace(WorkspaceCommand::OpenPlacesSettings),
        });
        entries
    }

    pub(super) fn request_move(&mut self, target: MoveTarget, context: &egui::Context) {
        if self.is_unpacker() {
            return;
        }
        let allowed = match target {
            MoveTarget::Trash => self.can_trash_archive(),
            _ => self.can_move_archive(),
        };
        if !allowed {
            return;
        }
        let target = match target {
            MoveTarget::Trash => Move::Trash,
            MoveTarget::Place(place) => match place.path() {
                Some(folder) => Move::Into(folder),
                None => {
                    self.error = Some(format!("The {} folder is not there.", place.title()));
                    return;
                }
            },
            MoveTarget::Favorite(index) => match self.favorite_places.get(index) {
                Some(place) => Move::Into(place.path.clone()),
                None => return,
            },
            MoveTarget::ChooseFolder => Move::ChooseFolder,
            MoveTarget::Rename => Move::Rename,
        };
        // Staged edits are asked about first: Save, Don't Save, Cancel.
        self.request_transition(Transition::Move(target), context);
    }

    /// Run a move once the edits are saved or the user chose not to save.
    pub(super) fn start_move(&mut self, target: Move, context: &egui::Context) {
        if self.is_unpacker() {
            return;
        }
        let Some(source) = self
            .document
            .as_ref()
            .map(|document| document.snapshot.path().to_owned())
        else {
            return;
        };
        match target {
            Move::Trash => {
                // Prepared with the window on the next frame, so a system
                // confirmation belongs to it.
                self.status = format!("Moving {} to {TRASH_NAME}…", archive_label(&source));
                self.trash_request = Some(source);
                context.request_repaint();
            }
            Move::Into(folder) => self.move_into(folder, context),
            Move::ChooseFolder => {
                self.native_picker_request = Some(NativePickerPurpose::MoveFolder);
            }
            Move::Rename => {
                self.move_panel_folder = source.parent().map(Path::to_owned);
                self.native_picker_request = Some(NativePickerPurpose::MoveAs);
            }
        }
    }

    /// Move the archive into `folder` under its own name. A file of that
    /// name there opens the save panel, which asks before replacing it.
    pub(super) fn move_into(&mut self, folder: PathBuf, context: &egui::Context) {
        let Some(source) = self
            .document
            .as_ref()
            .map(|document| document.snapshot.path().to_owned())
        else {
            return;
        };
        let Some(name) = source.file_name() else {
            return;
        };
        let destination = folder.join(name);
        if source.parent() == Some(folder.as_path()) {
            self.status = format!(
                "{} is already in {}.",
                archive_label(&source),
                archive_label(&folder)
            );
            return;
        }
        let need = Need::change_folder(&folder, "move the archive there");
        self.with_access([need], context, move |workspace, allowed, context| {
            // Looking for that file is left to the thread: the folder can be
            // on a server that does not answer.
            if allowed {
                workspace.spawn_move(source, destination, false, context);
            }
        });
    }

    /// The save panel chose `destination`; it asked before replacing a file.
    pub(super) fn move_as(&mut self, destination: PathBuf, context: &egui::Context) {
        let Some(source) = self
            .document
            .as_ref()
            .map(|document| document.snapshot.path().to_owned())
        else {
            return;
        };
        if destination == source {
            return;
        }
        // The panel asked about another name, so a file of this one stays.
        if cfg!(windows)
            && let Some(whole) = with_tar_suffix(&source, &destination)
        {
            if whole != source {
                self.spawn_move(source, whole, false, context);
            }
            return;
        }
        self.spawn_move(source, destination, true, context);
    }

    fn spawn_move(
        &mut self,
        source: PathBuf,
        destination: PathBuf,
        replace: bool,
        context: &egui::Context,
    ) {
        self.status = format!("Moving {}…", archive_label(&source));
        let access = self.access.clone();
        self.spawn_relocation(source, context, move |source, cancel| {
            let _held = access.hold([source, destination.as_path()]);
            match move_file(source, &destination, replace, cancel) {
                Ok(file) => Ok(Outcome::Moved {
                    remember_destination: super::preferences::remember_recent_path(&file.path),
                    file,
                }),
                Err(ArchiveError::DestinationExists(_)) if !replace => Ok(Outcome::NameTaken(
                    destination.parent().map(Path::to_owned).unwrap_or_default(),
                )),
                Err(error) => Err(move_error(&error)),
            }
        });
    }

    /// Move the requested archive to the Trash, with the window a system
    /// confirmation belongs to.
    pub(super) fn service_trash(
        &mut self,
        parent: Option<RawWindowHandle>,
        context: &egui::Context,
    ) {
        let Some(source) = self.trash_request.take() else {
            return;
        };
        let Some(desktop) = self.help.desktop.clone() else {
            self.error = Some("This desktop has no Trash.".into());
            return;
        };
        let trash = desktop.trash(parent);
        let access = self.access.clone();
        self.spawn_relocation(source, context, move |source, _| {
            let _held = access.hold([source]);
            trash(source).map(|()| Outcome::Trashed)
        });
    }

    fn spawn_relocation(
        &mut self,
        source: PathBuf,
        context: &egui::Context,
        work: impl FnOnce(&Path, &CancellationToken) -> Result<Outcome, String> + Send + 'static,
    ) {
        let (sender, result) = mpsc::channel();
        let cancel = CancellationToken::new();
        let work_cancel = cancel.clone();
        let work_source = source.clone();
        let repaint = context.clone();
        let spawned = std::thread::Builder::new()
            .name("arcforge-move".into())
            .spawn(move || {
                let _ = sender.send(work(&work_source, &work_cancel));
                repaint.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.relocating = Some(Relocating {
                    source,
                    cancel,
                    result,
                });
            }
            Err(error) => {
                self.error = Some(format!(
                    "{} could not be moved: {error}",
                    archive_label(&source)
                ));
            }
        }
    }

    /// Stop a move that is still copying; a rename or a Trash cannot be
    /// stopped once started.
    pub(super) fn cancel_relocation(&mut self) {
        if let Some(relocating) = &self.relocating {
            relocating.cancel.cancel();
        }
    }

    pub(super) fn poll_relocation(&mut self, context: &egui::Context) {
        let Some(relocating) = &self.relocating else {
            return;
        };
        let outcome = match relocating.result.try_recv() {
            Ok(outcome) => outcome,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("the move stopped".into()),
        };
        let Some(relocating) = self.relocating.take() else {
            return;
        };
        let label = archive_label(&relocating.source);
        match outcome {
            Ok(Outcome::Moved {
                file: moved,
                remember_destination,
            }) => {
                self.change_recent_archives(
                    super::RecentArchiveChange::Relocated {
                        source: relocating.source.clone(),
                        destination: remember_destination.then(|| moved.path.clone()),
                    },
                    context,
                );
                let folder = moved.path.parent().map(archive_label).unwrap_or_default();
                let new_label = archive_label(&moved.path);
                let status = if new_label == label {
                    format!("Moved {label} to {folder}.")
                } else if moved.path.parent() == relocating.source.parent() {
                    format!("Renamed {label} to {new_label}.")
                } else {
                    format!("Moved {label} to {folder} as {new_label}.")
                };
                #[cfg(target_os = "macos")]
                let notice = moved.source_kept.map(|reason| {
                    super::macos_move::Notice::original_kept(
                        relocating.source,
                        &moved.path,
                        &reason,
                    )
                });
                #[cfg(not(target_os = "macos"))]
                if let Some(reason) = moved.source_kept {
                    self.error = Some(format!(
                        "The archive was copied to {folder} and checked, but the original could not be removed: {reason}"
                    ));
                }
                // The window shows the archive at its new path; edits the
                // user chose not to save are gone with the old document.
                #[cfg(not(target_os = "macos"))]
                {
                    self.relocated_status = Some(status);
                }
                self.open_document_keeping(true, moved.path, None, None, None, context);
                // Queue this after the reopen. A pending sheet blocks new
                // requests and installing a document clears the old error.
                #[cfg(target_os = "macos")]
                {
                    let status = if notice.is_some() {
                        format!("Verified {new_label} in {folder}. Check the original location.")
                    } else {
                        status
                    };
                    self.relocated_status = self.current.map(|ticket| (ticket, status));
                    self.move_notice = notice;
                }
            }
            Ok(Outcome::NameTaken(folder)) => {
                self.status = format!("{} already has {label}.", archive_label(&folder));
                self.move_panel_folder = Some(folder);
                self.native_picker_request = Some(NativePickerPurpose::MoveAs);
            }
            Ok(Outcome::Trashed) => {
                self.change_recent_archives(
                    super::RecentArchiveChange::Removed(relocating.source),
                    context,
                );
                self.close_document();
                self.status = format!("Moved {label} to {TRASH_NAME}.");
            }
            Err(reason) => {
                self.error = Some(format!(
                    "{label} could not be moved: {reason}. It is where it was."
                ));
                self.status = format!("{label} was not moved.");
            }
        }
    }
}

fn move_error(error: &ArchiveError) -> String {
    match error {
        ArchiveError::DestinationExists(path) => format!("{path} already exists"),
        ArchiveError::SourceChanged => "the archive changed while it was copied".into(),
        ArchiveError::Cancelled => "the move was canceled".into(),
        ArchiveError::Io(message) | ArchiveError::InvalidDestination(message) => message.clone(),
        other => other.to_string(),
    }
}
