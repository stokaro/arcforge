//! Read-only file views, split ZIP, AppleDouble extraction and macOS metadata inspector
//! capture states.

use std::path::Path;

use super::{ArchiveWorkspace, ReadyInputAlert, ReadyScene, Scene, ViewMode, WorkspaceCommand};
use crate::Appearance;
use crate::apple_double_view::{Shown, State};
use crate::{ExtractionScope, ExtractionState, NativeAlertAnswer};
use arcforge_core::archive::{AppleDoubleContent, AppleDoubleTarget};

pub(super) const STORAGE_FOLDER: &str = "Storage scene fixtures";
pub(super) const SPLIT_READY: &str = "Complete split ZIP";
pub(super) const SPLIT_MISSING: &str = "Missing ZIP volume";
pub(super) const SPLIT_DAMAGED: &str = "Damaged split ZIP";
pub(super) const SPLIT_FIRST: &str = "Field.z01";
const APPLE_DOUBLE: &str = "Notes from macOS.tar.gz";
pub(super) const EXTRACTION_FOLDER: &str = "Extracted Notes";
/// The ZIP Finder's Compress would write, with one more AppleDouble file
/// that describes nothing (scenes 101 to 104).
pub(super) const FINDER_ZIP: &str = "Notes from Finder.zip";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyCompound {
    pub snapshot_id: String,
    pub archive_name: String,
    pub format: String,
    pub selected_entry: String,
    pub selection_count: usize,
    pub inspector_tab: u8,
    pub preview: Option<String>,
    pub enclosing_entries: Vec<[String; 2]>,
    pub selected_size: Option<u64>,
    pub image_size: Option<[usize; 2]>,
    pub missing: Option<String>,
    pub picker_pending: bool,
    pub dirty: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadySplitZip {
    pub snapshot_id: String,
    pub format: String,
    pub entries: usize,
    pub rows: Vec<(String, String)>,
    pub reasons: Vec<String>,
    pub inspector_tab: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyAppleDoubleReport {
    pub files_written: u64,
    pub modification_times_restored: u64,
    pub permissions_restored: u64,
    pub members: usize,
    pub summary: String,
    pub alert: ReadyInputAlert,
}

/// Where the macOS metadata section's heading and summary were drawn this
/// frame, each with whether it is entirely in view.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MetadataLayout {
    pub heading: Option<(String, bool)>,
    pub summary: Option<(String, bool)>,
    /// "No matching item", for a file that describes nothing.
    pub no_matching_item: Option<bool>,
}

/// Scenes 101 to 104: macOS metadata in the inspector (#554).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyMetadataView {
    pub archive_name: String,
    pub snapshot_id: String,
    pub selected_entry: String,
    pub selection_count: usize,
    /// The Kind row of the selected entry.
    pub kind: String,
    /// The AppleDouble file whose metadata is shown.
    pub member: String,
    pub target: &'static str,
    pub content: &'static str,
    pub attributes: Vec<String>,
    /// Whether the Finder info sets anything, when the file has one.
    pub finder_info: Option<bool>,
    pub layout: MetadataLayout,
    pub inspector_tab: u8,
    pub inspector_tabs: bool,
    pub inspector_width: u32,
    pub dirty: bool,
}

impl ArchiveWorkspace {
    /// Select a real entry and observe the automatic File tab. An absent
    /// cabinet must leave the archive open without asking for a file.
    pub(crate) fn prepare_compound_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.recovery_alert().is_some() {
            return Ok(None);
        }
        // The scene before left Activity open.
        if self.close_every_form() {
            crate::forms::show_detail_end(context, false);
            return Ok(None);
        }
        let guide = "Files/Field Notes/Docs/Guide.txt";
        let (archive, path) = match scene {
            Scene::CompoundStream => ("Notebook.cfb", "First/plain"),
            Scene::InstallerFile => ("Field Notes.msi", guide),
            Scene::InstallerMedia => ("Separate media.msi", guide),
            Scene::ResourceBitmap => ("Gallery.dll", "Converted/BITMAP/103/1033.bmp"),
            Scene::NsisFile => ("Paper Setup.exe", "Read me.txt"),
            Scene::InnoFile => ("Journal Setup.exe", "Notes.txt"),
            Scene::AppleArchiveFile => ("Swatches.aar", "Documents/Notes.txt"),
            Scene::ApplePackageFile => ("Swatches.pkg", "Example/Documents/Notes.txt"),
            Scene::UefiSection => ("Records.fv", "Files/001/Sections/001/Decoded/001/Data.bin"),
            Scene::HexAddressRange => ("Addresses.hex", "Data/0xFFFFFE00.bin"),
            Scene::GptPartition => ("Field disk.img", "Partition 2 - Files.img"),
            Scene::QcowNested => ("Station.qcow2", "Documents/Field notes.txt"),
            Scene::DmgNested => ("Field Notes.dmg", "Documents/Field notes.txt"),
            Scene::ExfatFile => ("Cards.exfat", "Cards/Card.txt"),
            Scene::NtfsFile => ("Field notes.ntfs", "Field notes.txt"),
            Scene::ExtFile => ("Archive.ext4", "Cards/Field notes.txt"),
            Scene::SquashFile => ("Samples.sqfs", "Notes/Blue.txt"),
            Scene::CramFile => ("Guides.cramfs", "Guide.txt"),
            Scene::WimImage => ("Workstations.wim", "Image 2 - Drafts/Draft.txt"),
            Scene::ApfsSnapshots => (
                "Field Kit.dmg",
                "com.apple.TimeMachine.2026-12-23-160933.local.img",
            ),
            Scene::MacBinHex => ("Resume.hqx", "R\u{e9}sum\u{e9} 1.txt"),
            _ => return Err(format!("{} is not a compound scene", scene.name())),
        };
        let fixture = saved_copy.with_file_name(STORAGE_FOLDER).join(archive);
        if self
            .outermost_document()
            .is_none_or(|doc| doc.snapshot.path() != fixture)
        {
            return self.open_storage_fixture(&fixture, context);
        }
        self.capture_open_failure_requested = false;
        let document = self.document.clone().ok_or("no current file view")?;
        // Use the row menu's Open as Archive command for both layers.
        // Do not open a second, pre-extracted copy of the FAT volume.
        let layers: &[&str] = match scene {
            Scene::QcowNested | Scene::DmgNested => &["Logical disk.img", "Partition 1.img"],
            Scene::ApfsSnapshots => &["Logical disk.img"],
            _ => &[],
        };
        let depth = self.levels.depth();
        if depth > layers.len() {
            return Err(format!("unexpected nesting depth {depth} in {archive}"));
        }
        if let Some(inner) = layers.get(depth) {
            let id = document
                .snapshot
                .entries
                .iter()
                .find(|row| row.name.display == *inner)
                .ok_or_else(|| format!("{archive} lacks {inner}"))?
                .id;
            if self.selected != Some(id) || self.selection_count() != 1 {
                self.reveal_entry(id, context);
            } else if self.nested_opening.is_none() && self.capture_row_center(inner).is_some() {
                self.open_entry_as_archive(id, context);
                if self.nested_opening.is_none() {
                    return Err(format!("could not open {inner} in {archive}"));
                }
            }
            return Ok(None);
        }
        // The menu of the Info card changes the view of the volume.
        if scene == Scene::ApfsSnapshots && document.snapshot.capabilities().format.id == "apfs" {
            if self.nested_opening.is_none() {
                self.dispatch_command(
                    WorkspaceCommand::OpenAsInterpretation("apfs-snapshots@0".into()),
                    context,
                );
            }
            return Ok(None);
        }
        if self.view_mode != ViewMode::Outline || !self.query.is_empty() || self.folder.is_some() {
            return Err(format!("{} requires the unfiltered Outline", scene.name()));
        }
        if !self.show_inspector {
            self.show_inspector = true;
            return Ok(None);
        }
        let information = matches!(
            scene,
            Scene::GptPartition | Scene::WimImage | Scene::ApfsSnapshots | Scene::MacBinHex
        );
        let tab = u8::from(information);
        if self.inspector_tab != tab {
            self.dispatch_command(WorkspaceCommand::SelectInspectorTab(tab), context);
            return Ok(None);
        }
        let entry = document
            .snapshot
            .entries
            .iter()
            .find(|e| e.name.display == path)
            .ok_or_else(|| format!("{archive} lacks {path}"))?;
        if self.selected != Some(entry.id) || self.selection_count() != 1 {
            self.reveal_entry(entry.id, context);
            return Ok(None);
        }
        if !self.capture_panes_settled() || self.capture_row_center(path).is_none() {
            return Ok(None);
        }
        let missing = match document
            .snapshot
            .check_entry(crate::EntryAccess::Preview, entry.id)
        {
            Ok(()) => None,
            Err(error) => {
                let Some((_, reference, _)) = crate::open_failure::selectable_source(&error) else {
                    return Err(format!("Could not preview {path}: {error}"));
                };
                Some(reference.to_owned())
            }
        };
        let mut image_size = None;
        let preview = match &self.preview {
            _ if information => None,
            Some(loaded)
                if loaded.preview.entry_id == entry.id && scene == Scene::ResourceBitmap =>
            {
                let image = loaded.image.as_ref().ok_or_else(|| {
                    loaded
                        .image_error
                        .clone()
                        .unwrap_or_else(|| "The selected bitmap did not decode.".into())
                })?;
                if !self.preview_show_image || self.preview_texture.is_none() {
                    return Ok(None);
                }
                image_size = Some(image.resolution());
                None
            }
            Some(loaded) if loaded.preview.entry_id == entry.id && missing.is_none() => {
                if self.preview_hex || loaded.text_rows.is_none() {
                    return Err(format!("{} did not show a text preview", scene.name()));
                }
                let bytes = loaded.preview.bytes.as_slice();
                if bytes.len() > 128 {
                    return Err("unexpected compound preview length".into());
                }
                Some(
                    std::str::from_utf8(bytes)
                        .map_err(|e| e.to_string())?
                        .to_owned(),
                )
            }
            None if missing.is_some() => None,
            _ => return Ok(None),
        };
        Ok(Some(ReadyScene::Compound(ReadyCompound {
            snapshot_id: document.snapshot.id.clone(),
            archive_name: crate::archive_label(&fixture),
            format: document.snapshot.capabilities().format.id.clone(),
            selected_entry: entry.name.display.clone(),
            selection_count: self.selection_count(),
            inspector_tab: self.inspector_tab,
            preview,
            enclosing_entries: document
                .snapshot
                .location
                .iter()
                .flat_map(|location| location.layers.windows(2))
                .filter_map(|layers| {
                    layers[1]
                        .entry
                        .as_ref()
                        .map(|child| [layers[0].format.clone(), child.name.clone()])
                })
                .collect(),
            selected_size: entry.container.size,
            image_size,
            missing,
            picker_pending: self.native_picker_pending(),
            dirty: self.has_unsaved_changes(),
        })))
    }

    pub(super) fn prepare_split_zip_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.recovery_alert().is_some() {
            return Ok(None);
        }
        let fixture = saved_copy
            .with_file_name(STORAGE_FOLDER)
            .join(SPLIT_READY)
            .join(SPLIT_FIRST);
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            return self.open_storage_fixture(&fixture, context);
        };
        self.capture_open_failure_requested = false;
        if self.selection_count() != 0 {
            self.clear_selection();
            return Ok(None);
        }
        if !self.show_inspector {
            self.show_inspector = true;
            return Ok(None);
        }
        if self.inspector_tab != 1 {
            self.dispatch_command(WorkspaceCommand::SelectInspectorTab(1), context);
            return Ok(None);
        }
        let width_id = crate::side_pane::capture_width_id();
        if !self.capture_panes_settled()
            || context.data(|data| data.get_temp::<f32>(width_id).is_some())
        {
            return Ok(None);
        }
        if self.capture_wide_inspector.is_none() {
            self.capture_wide_inspector = Some(self.native_inspector_width);
            context.data_mut(|data| data.insert_temp(width_id, 300.0_f32));
            return Ok(None);
        }
        Ok(Some(ReadyScene::SplitZip(ReadySplitZip {
            snapshot_id: document.snapshot.id.clone(),
            format: document.snapshot.capabilities().format.id.clone(),
            entries: document.snapshot.entries.len(),
            // As the Info card shows them: a list one item to a line.
            rows: document
                .properties
                .format_details
                .iter()
                .map(|detail| (detail.label.to_owned(), crate::detail_display(detail)))
                .collect(),
            reasons: crate::unavailable_reasons(document.snapshot.capabilities()),
            inspector_tab: self.inspector_tab,
        })))
    }

    pub(super) fn prepare_apple_double_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() {
            return Ok(None);
        }
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        let fixture = saved_copy.with_file_name(STORAGE_FOLDER).join(APPLE_DOUBLE);
        if self
            .document
            .as_ref()
            .is_none_or(|document| document.snapshot.path() != fixture)
        {
            return self.open_storage_fixture(&fixture, context);
        }
        self.capture_open_failure_requested = false;
        if scene == Scene::AppleDoubleReport {
            let ExtractionState::Finished(result) = &self.extraction.state else {
                if self.extraction.metadata_review.is_none()
                    && matches!(self.extraction.state, ExtractionState::Editing)
                {
                    return Err("the AppleDouble review did not start extraction".into());
                }
                return Ok(None);
            };
            let report = result.as_ref().map_err(ToString::to_string)?;
            if report.status != arcforge_core::archive::ExtractionStatus::Completed
                || report.error.is_some()
            {
                return Err(format!(
                    "AppleDouble extraction did not complete: {:?}",
                    report.error
                ));
            }
            let Some(alert) = self.capture_extraction_report_alert() else {
                return Ok(None);
            };
            let summary = crate::extract_into::report_apple_double(report)
                .ok_or("the extraction report has no AppleDouble members")?;
            let metadata = report
                .metadata
                .as_ref()
                .ok_or("the report has no restored metadata counts")?;
            return Ok(Some(ReadyScene::AppleDoubleReport(
                ReadyAppleDoubleReport {
                    files_written: report.files_written,
                    modification_times_restored: metadata.modification_times_restored,
                    permissions_restored: metadata.permissions_restored,
                    members: report.apple_double.len(),
                    summary,
                    alert: alert.into(),
                },
            )));
        }
        if !self.extraction.open {
            if !self.starts_capture_extraction(scene) {
                return Ok(None);
            }
            let destination = saved_copy
                .with_file_name(STORAGE_FOLDER)
                .join(EXTRACTION_FOLDER);
            self.review_extraction_parent(ExtractionScope::All, destination, false);
            self.start_extraction(context);
            // The final confirmation, which writes the files, comes from
            // the verified native button after the review is captured.
            self.answer_extraction_metadata(NativeAlertAnswer::Action(1), context);
            return Ok(None);
        }
        Ok(self
            .capture_extraction_metadata_alert()
            .map(|alert| ReadyScene::AppleDoubleReview(alert.into())))
    }

    /// Scenes 101 to 104: an item of the Finder ZIP and its macOS metadata
    /// section, the item narrow and dark, its AppleDouble file and one that
    /// describes nothing.
    pub(crate) fn prepare_metadata_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() {
            return Ok(None);
        }
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        if self.extraction.open {
            // Wait for the application to process the native Done response.
            return Ok(None);
        }
        let narrow = scene == Scene::MetadataNarrowDark;
        let appearance = if narrow {
            Appearance::Dark
        } else {
            Appearance::Light
        };
        if self.appearance != appearance {
            self.show_appearance(appearance, context);
            return Ok(None);
        }
        if context.global_style().visuals.dark_mode != narrow {
            return Ok(None);
        }
        let fixture = saved_copy.with_file_name(STORAGE_FOLDER).join(FINDER_ZIP);
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            return self.open_storage_fixture(&fixture, context);
        };
        self.capture_open_failure_requested = false;
        if document.edits.is_dirty() {
            return Err(format!("{FINDER_ZIP} has staged changes"));
        }
        // Scene 102 takes the inspector's narrowest width, as a drag to it
        // would; the next scene gives the width back.
        let width_id = crate::side_pane::capture_width_id();
        if context.data(|data| data.get_temp::<f32>(width_id).is_some()) {
            return Ok(None);
        }
        if narrow && self.capture_wide_inspector.is_none() {
            self.capture_wide_inspector = Some(self.native_inspector_width);
            context.data_mut(|data| data.insert_temp(width_id, 0.0_f32));
            return Ok(None);
        }
        if !narrow && let Some(width) = self.capture_wide_inspector.take() {
            context.data_mut(|data| data.insert_temp(width_id, width));
            return Ok(None);
        }
        let path = match scene {
            Scene::MetadataItem => "Notes/a.txt",
            Scene::MetadataNarrowDark => "Notes/Sub/d.txt",
            Scene::AppleDoubleFile => "__MACOSX/Notes/._a.txt",
            _ => "__MACOSX/Notes/._lonely.txt",
        };
        if self.view_mode != ViewMode::Outline || !self.query.is_empty() || self.folder.is_some() {
            return Err(format!("{} requires the unfiltered Outline", scene.name()));
        }
        let entry = document
            .snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == path)
            .ok_or_else(|| format!("{FINDER_ZIP} lacks {path}"))?;
        let mut expanded = false;
        // The two AppleDouble scenes select records that are hidden by
        // default. Reveal them in this capture window before looking up
        // the row, without saving a setting for other windows.
        #[cfg(target_os = "macos")]
        if arcforge_core::archive::is_hidden_archive_path(path)
            && !self.applied_list_order.show_hidden
        {
            self.reveal_hidden_rows();
            expanded = true;
        }
        for (offset, character) in path.char_indices() {
            if character == '/' {
                expanded |= self.expanded_folders.insert(path[..=offset].to_owned());
            }
        }
        if expanded {
            self.filter(context);
            return Ok(None);
        }
        if self.selected != Some(entry.id) || self.selection_count() != 1 {
            self.capture_reveal_apple_double = None;
            if !self.capture_select_row_path(path) {
                return Err(format!("{path} is not in the Outline rows"));
            }
            self.preview_selected(context);
            return Ok(None);
        }
        if !self.show_inspector {
            self.show_inspector = true;
            return Ok(None);
        }
        if self.inspector_tab != 0 {
            self.dispatch_command(WorkspaceCommand::SelectInspectorTab(0), context);
            return Ok(None);
        }
        let shown = crate::apple_double_view::shown(&document, self.selected, None)
            .ok_or_else(|| format!("{path} shows no macOS metadata"))?;
        let member = match shown {
            Shown::Member(member) => member,
            Shown::Item { mut members, .. } if members.len() == 1 => members.remove(0),
            Shown::Item { .. } => return Err(format!("{path} has more than one AppleDouble file")),
        };
        let inspected = match self.apple_double.state(member.entry_id) {
            State::Read(inspected) => inspected,
            State::Failed { reason, .. } => {
                return Err(format!("{} was not read: {reason}", member.path));
            }
            State::Waiting | State::Canceled => {
                return Err(format!("{} was not read automatically", member.path));
            }
            State::Unread | State::Reading { .. } => return Ok(None),
        };
        // An item's text preview fixes the File tab's split; an
        // AppleDouble file shows its metadata in place of one.
        if !crate::apple_double_view::replaces_preview(&document, entry)
            && !self
                .preview
                .as_ref()
                .is_some_and(|preview| preview.preview.entry_id == entry.id)
        {
            return Ok(None);
        }
        if self.capture_apple_double.summary.is_none() {
            return Ok(None);
        }
        // The File tab keeps its preview's least height, so in a short
        // client area (Windows adds the menu bar to it) the metadata summary
        // can start below the tab, which then scrolls. The scene scrolls it
        // once, as the user would, and gives the scroll a few frames.
        if self
            .capture_apple_double
            .summary
            .as_ref()
            .is_some_and(|(_, shown)| !shown)
        {
            match self.capture_reveal_apple_double {
                None => {
                    self.capture_reveal_apple_double = Some(0);
                    context.request_repaint();
                    return Ok(None);
                }
                Some(frames) if frames < 4 => {
                    context.request_repaint();
                    return Ok(None);
                }
                Some(_) => {}
            }
        }
        let inspection = &inspected.inspection;
        Ok(Some(ReadyScene::MetadataView(ReadyMetadataView {
            archive_name: crate::archive_label(&fixture),
            snapshot_id: document.snapshot.id.clone(),
            selected_entry: entry.name.display.clone(),
            selection_count: self.selection_count(),
            kind: crate::apple_double_view::kind(&document, entry)
                .map_or_else(|| crate::entry_kind(entry), str::to_owned),
            member: member.path.clone(),
            target: match member.target {
                AppleDoubleTarget::Entry { .. } => "entry",
                AppleDoubleTarget::Root => "root",
                AppleDoubleTarget::ImplicitFolder => "implicit_folder",
                AppleDoubleTarget::Missing => "missing",
                AppleDoubleTarget::Ambiguous { .. } => "ambiguous",
            },
            content: match member.content {
                AppleDoubleContent::NotRead => "not_read",
                AppleDoubleContent::Locked => "locked",
                AppleDoubleContent::TooLarge => "too_large",
                AppleDoubleContent::Metadata { .. } => "metadata",
                AppleDoubleContent::NotAppleDouble => "not_apple_double",
                AppleDoubleContent::NotMetadata { .. } => "not_metadata",
                AppleDoubleContent::Unreadable { .. } => "unreadable",
            },
            attributes: inspection
                .attributes
                .iter()
                .map(|attribute| attribute.name.clone())
                .collect(),
            finder_info: inspection.finder_info.as_ref().map(|info| !info.empty),
            layout: self.capture_apple_double.clone(),
            inspector_tab: self.inspector_tab,
            inspector_tabs: self.uses_inspector_tabs(),
            inspector_width: self.native_inspector_width.round() as u32,
            dirty: document.edits.is_dirty(),
        })))
    }

    /// Whether `scene` has yet to start its extraction: true once for an open
    /// archive. The window does not say it: one in the background leaves the
    /// window idle, and one that ended leaves no sheet.
    pub(super) fn starts_capture_extraction(&mut self, scene: Scene) -> bool {
        self.capture_extraction_started.replace(scene) != Some(scene)
    }

    pub(super) fn open_storage_fixture(
        &mut self,
        fixture: &Path,
        context: &egui::Context,
    ) -> Result<Option<ReadyScene>, String> {
        if self.capture_open_failure_requested || self.has_unsaved_changes() {
            return Err(format!(
                "{} did not replace the clean capture document: {}",
                crate::archive_label(fixture),
                self.error.as_deref().unwrap_or(&self.status)
            ));
        }
        self.capture_open_failure_requested = true;
        self.capture_extraction_started = None;
        self.open(fixture.to_path_buf(), context);
        Ok(None)
    }
}
