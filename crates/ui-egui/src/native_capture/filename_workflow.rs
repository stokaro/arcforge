//! Readiness-driven interaction with the ordinary filename review surface.

use std::collections::BTreeSet;
use std::path::Path;

use super::{FilenameInteraction, ReadyFilenameWorkflow, ReadyScene, Scene};
use crate::filename_review::{PreparedChange, ReviewScope};
use crate::{ArchiveWorkspace, FilenameEncoding, NameState, NativePickerPurpose, WorkspaceCommand};

impl ArchiveWorkspace {
    #[cfg(target_os = "macos")]
    fn capture_native_review(
        &self,
        action: crate::FilenameReviewAction,
    ) -> Option<FilenameInteraction> {
        self.native_filename_review_attached
            .then_some(FilenameInteraction::Native(action))
    }

    fn capture_review_encoding(&mut self, context: &egui::Context) -> Option<FilenameInteraction> {
        #[cfg(target_os = "macos")]
        if let Some(action) = FilenameEncoding::ALL
            .iter()
            .position(|encoding| *encoding == FilenameEncoding::Cp850)
            .and_then(|index| {
                self.capture_native_review(crate::FilenameReviewAction::Encoding(index + 1))
            })
        {
            return Some(action);
        }
        // A native Windows menu runs its own modal loop, which the scene
        // cannot click into; the scene sends the menu's CP850 command as the
        // shell reports a choice. A drawn menu is opened with a click on the
        // pop-up button, then answered the same way.
        let cp850 = crate::MenuCommand::ChooseEncoding {
            menu: crate::row_menu::EncodingMenu::ReviewFilename,
            previous: self.filename_review.choice,
            encoding: Some(FilenameEncoding::Cp850),
        };
        if !self.native_context_menus && self.drawn_menu.is_none() {
            return self
                .filename_review
                .controls
                .get("encoding")
                .map(|rect| FilenameInteraction::Click(rect.center()));
        }
        let listed = self.drawn_menu.as_ref().is_none_or(|pending| {
            pending.menu.entries.iter().any(|entry| {
                matches!(entry, crate::MenuEntry::Item { command, .. } if *command == cp850)
            })
        });
        self.drawn_menu = None;
        if listed {
            self.run_menu_command(cp850, context);
        }
        None
    }

    fn capture_review_button(&self, name: &str) -> Option<FilenameInteraction> {
        #[cfg(target_os = "macos")]
        if self.native_filename_review_attached {
            use crate::FilenameReviewAction as Native;
            // Group fixtures have a selection, so the first two options are
            // archive and selection even when an entry option is also offered.
            return self.capture_native_review(match name {
                "selection" => Native::Scope(1),
                "remember" => Native::Remember(true),
                "reset" => Native::Reset,
                _ => return None,
            });
        }
        self.filename_review
            .controls
            .get(name)
            .map(|rect| FilenameInteraction::Click(rect.center()))
    }

    /// Return the next actual pointer/keyboard action after the layout settled.
    /// The host feeds it through eframe's input queue, one event per frame.
    pub fn capture_filename_interaction(
        &mut self,
        scene: Scene,
        context: &egui::Context,
    ) -> Option<FilenameInteraction> {
        if self.current.is_some() || self.filename_review.preparing || self.filename_review.applying
        {
            return None;
        }
        let accept = || {
            #[cfg(target_os = "macos")]
            if let Some(action) = self.capture_native_review(crate::FilenameReviewAction::Apply) {
                return action;
            }
            FilenameInteraction::Key(egui::Key::Enter, egui::Modifiers::COMMAND)
        };
        match scene {
            Scene::Cp850Fallback | Scene::FilenameSelected if self.filename_review.open => {
                if scene == Scene::Cp850Fallback
                    && self.filename_review.choice.encoding != Some(FilenameEncoding::Cp850)
                {
                    return self.capture_review_encoding(context);
                }
                if self
                    .filename_review
                    .prepared
                    .as_ref()
                    .is_some_and(|prepared| prepared.can_apply())
                {
                    return Some(accept());
                }
            }
            Scene::FilenameCancelled if self.filename_review.open => {
                #[cfg(target_os = "macos")]
                if let Some(action) =
                    self.capture_native_review(crate::FilenameReviewAction::Cancel)
                {
                    return Some(action);
                }
                return Some(FilenameInteraction::Key(
                    egui::Key::Escape,
                    egui::Modifiers::NONE,
                ));
            }
            Scene::FilenameGroupPreview | Scene::FilenameRemembered
                if self.filename_review.open =>
            {
                if self.filename_review.scope != ReviewScope::Selection {
                    return self.capture_review_button("selection");
                }
                if self.filename_review.choice.encoding != Some(FilenameEncoding::Cp850) {
                    return self.capture_review_encoding(context);
                }
                if scene == Scene::FilenameRemembered {
                    if !self.filename_review.remember {
                        return self.capture_review_button("remember");
                    }
                    if self
                        .filename_review
                        .prepared
                        .as_ref()
                        .is_some_and(|prepared| prepared.can_apply())
                    {
                        return Some(accept());
                    }
                }
            }
            Scene::FilenameReset if self.filename_review.open => {
                if self.capture_filename_workflow.step == 0 {
                    let action = self.capture_review_button("reset");
                    if action.is_some() {
                        self.capture_filename_workflow.step = 1;
                    }
                    return action;
                }
                if self
                    .filename_review
                    .prepared
                    .as_ref()
                    .is_some_and(|prepared| prepared.can_apply())
                {
                    return Some(accept());
                }
            }
            Scene::FilenameConversionStaged => {
                if self.filename_review.open {
                    if self
                        .filename_review
                        .prepared
                        .as_ref()
                        .is_some_and(|prepared| prepared.can_apply())
                    {
                        return Some(accept());
                    }
                } else if let Some(document) = &self.document {
                    if self.capture_filename_workflow.step == 0
                        && document.edits.converted_count() == 1
                    {
                        self.capture_filename_workflow.step = 1;
                        return Some(FilenameInteraction::Key(
                            egui::Key::Z,
                            egui::Modifiers::COMMAND,
                        ));
                    }
                    if self.capture_filename_workflow.step == 1 && !document.edits.is_dirty() {
                        self.capture_filename_workflow.step = 2;
                        return Some(FilenameInteraction::Key(
                            egui::Key::Z,
                            egui::Modifiers {
                                shift: true,
                                ..egui::Modifiers::COMMAND
                            },
                        ));
                    }
                }
            }
            Scene::FilenameCollision
                if self.filename_review.open
                    && self.filename_review.choice.encoding != Some(FilenameEncoding::Cp850) =>
            {
                return self.capture_review_encoding(context);
            }
            _ => {}
        }
        None
    }

    pub(crate) fn prepare_filename_workflow(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.capture_filename_workflow.scene != Some(scene) {
            self.capture_filename_workflow.scene = Some(scene);
            self.capture_filename_workflow.step = 0;
        }
        if self.current.is_some() {
            return Ok(None);
        }
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        let fixture = saved_copy.with_file_name(if scene == Scene::FilenameCollision {
            "filename-collisions.zip"
        } else {
            "filename-workflow.zip"
        });
        let converted_copy = saved_copy.with_file_name("filename-workflow-utf8.zip");
        let wanted = if scene == Scene::FilenameConversionSaved {
            &converted_copy
        } else {
            &fixture
        };
        if scene == Scene::FilenameConversionSaved {
            if self.native_picker_pending() {
                return Ok(None);
            }
            if !self
                .document
                .as_ref()
                .is_some_and(|document| document.snapshot.path() == converted_copy)
            {
                if !self.toolbar_state().can_save_as {
                    return Err("conversion capture lost its staged Save As change".into());
                }
                self.start_save_as(converted_copy.clone(), context);
                return Ok(None);
            }
        } else if !self
            .document
            .as_ref()
            .is_some_and(|document| document.snapshot.path() == wanted)
        {
            if self.filename_review.open {
                self.cancel_filename_review();
            }
            self.open(fixture.clone(), context);
            return Ok(None);
        }
        let document = self
            .document
            .clone()
            .ok_or("filename workflow document is missing")?;
        let remembered = document.filename_preferences.active;
        let conversion_count = document.edits.converted_count();
        match scene {
            Scene::FilenameGroupPreview | Scene::FilenameRemembered => {
                if scene == Scene::FilenameRemembered && remembered {
                    if document.entry(0).is_none_or(|entry| {
                        entry.name.display != "Group/Søren.txt"
                            || entry.name.state != NameState::Resolved
                    }) || document
                        .entry(2)
                        .is_none_or(|entry| entry.name.state != NameState::Provisional)
                        || document.edits.is_dirty()
                    {
                        return Err(
                            "remembered group choice changed the wrong entries or became an edit"
                                .into(),
                        );
                    }
                } else if !self.filename_review.open {
                    self.capture_select_group(context)?;
                    if self.current.is_none() {
                        self.dispatch_command(WorkspaceCommand::FilenameEncoding, context);
                    }
                    return Ok(None);
                } else if self.filename_review.scope != ReviewScope::Selection
                    || self.filename_review.choice.encoding != Some(FilenameEncoding::Cp850)
                    || self.filename_review.prepared.is_none()
                    || scene == Scene::FilenameRemembered
                {
                    return Ok(None);
                }
                if scene == Scene::FilenameGroupPreview
                    && (document.source.policy != Default::default() || document.edits.is_dirty())
                {
                    return Err("filename preview mutated the active document".into());
                }
            }
            Scene::FilenameCancelled => {
                if self.filename_review.open {
                    return Ok(None);
                }
                if document.source.policy != Default::default()
                    || document.edits.is_dirty()
                    || self.selected_folders != BTreeSet::from(["Group/".into()])
                {
                    return Err(
                        "keyboard Cancel did not preserve the document and selected group".into(),
                    );
                }
            }
            Scene::FilenameReset => {
                if !document.source.policy.entries.is_empty() {
                    if !self.filename_review.open {
                        self.dispatch_command(WorkspaceCommand::FilenameEncoding, context);
                    }
                    return Ok(None);
                }
                if self.capture_filename_workflow.step != 1
                    || self.filename_review.open
                    || remembered
                    || document
                        .entry(0)
                        .is_none_or(|entry| entry.name.state != NameState::Provisional)
                {
                    return Err(
                        "Automatic reset did not restore provisional browsing without an edit"
                            .into(),
                    );
                }
            }
            Scene::FilenameRestored => {
                if !remembered {
                    self.open(fixture, context);
                    return Ok(None);
                }
                if document.source.policy.entries.len() != 2
                    || document
                        .entry(0)
                        .is_none_or(|entry| entry.name.display != "Group/Søren.txt")
                    || document
                        .entry(2)
                        .is_none_or(|entry| entry.name.state != NameState::Provisional)
                {
                    return Err("reopen did not restore the remembered exact group scope".into());
                }
            }
            Scene::FilenameConversionPreview => {
                if !self.filename_review.open {
                    self.capture_select_group(context)?;
                    if self.current.is_none() {
                        self.dispatch_command(WorkspaceCommand::ConvertFilenamesToUtf8, context);
                    }
                    return Ok(None);
                }
                let Some(prepared) = &self.filename_review.prepared else {
                    return Ok(None);
                };
                let PreparedChange::Conversion(plan) = &prepared.change else {
                    return Err("UTF-8 capture opened a different review".into());
                };
                if plan.conversions.len() != 1 || plan.rows.len() != 2 || document.edits.is_dirty()
                {
                    return Err(
                        "conversion preview did not isolate the selected legacy representation"
                            .into(),
                    );
                }
            }
            Scene::FilenameConversionStaged => {
                if self.filename_review.open
                    || conversion_count == 0
                    || self.capture_filename_workflow.step != 2
                {
                    return Ok(None);
                }
                if conversion_count != 1
                    || document
                        .entry(0)
                        .is_none_or(|entry| entry.name.display != "Group/Søren.txt")
                {
                    return Err(
                        "conversion Undo/Redo lost the intended filename or identity".into(),
                    );
                }
            }
            Scene::FilenameConversionSavePanel => {
                if self.native_picker.is_none() {
                    if !self.native_picker_pending() {
                        self.dispatch_command(WorkspaceCommand::SaveAs, context);
                    }
                    return Ok(None);
                }
                if self
                    .native_picker
                    .as_ref()
                    .is_none_or(|picker| picker.purpose != NativePickerPurpose::SaveAs)
                    || conversion_count != 1
                {
                    return Err("conversion Save As did not open its native picker".into());
                }
            }
            Scene::FilenameConversionSaved => {
                if document.edits.is_dirty()
                    || document.entry(0).is_none_or(|entry| {
                        entry.name.display != "Group/Søren.txt"
                            || entry.flags & 0x0800 == 0
                            || entry.local_flags & 0x0800 == 0
                    })
                    || document.entry(2).is_none_or(|entry| {
                        entry.raw_name_hex != "4f746865722f539b72656e2e747874"
                            || entry.flags & 0x0800 != 0
                    })
                {
                    return Err("saved UTF-8 copy changed unselected bytes or failed the intended conversion".into());
                }
            }
            Scene::FilenameCollision => {
                if !self.filename_review.open {
                    self.dispatch_command(WorkspaceCommand::FilenameEncoding, context);
                    return Ok(None);
                }
                if self.filename_review.choice.encoding != Some(FilenameEncoding::Cp850) {
                    return Ok(None);
                }
                let Some(prepared) = &self.filename_review.prepared else {
                    return Ok(None);
                };
                let PreparedChange::Interpretation(preview) = &prepared.change else {
                    return Err("collision capture is not a filename review".into());
                };
                if preview.can_apply || preview.can_place || preview.collisions.is_empty() {
                    return Err("collision review did not block Apply and placement".into());
                }
            }
            _ => unreachable!("only filename workflow scenes are dispatched here"),
        }
        let (proposed_paths, collisions, can_apply, can_place) =
            self.filename_review.prepared.as_ref().map_or_else(
                || (Vec::new(), 0, false, false),
                |prepared| match &prepared.change {
                    PreparedChange::Interpretation(preview) => (
                        preview
                            .rows
                            .iter()
                            .map(|row| {
                                (
                                    row.entry_id,
                                    row.previous_path.clone(),
                                    row.proposed_path.clone(),
                                )
                            })
                            .collect(),
                        preview.collisions.len(),
                        preview.can_apply,
                        preview.can_place,
                    ),
                    PreparedChange::Conversion(plan) => (
                        plan.rows
                            .iter()
                            .map(|row| {
                                (
                                    row.entry_id,
                                    row.name_before.clone(),
                                    row.name_after.clone(),
                                )
                            })
                            .collect(),
                        0,
                        prepared.can_apply(),
                        true,
                    ),
                },
            );
        Ok(Some(ReadyScene::FilenameWorkflow(ReadyFilenameWorkflow {
            snapshot_id: document.snapshot.id.clone(),
            metadata_revision: document.snapshot.metadata_revision.clone(),
            paths: document
                .snapshot
                .entries
                .iter()
                .map(|entry| {
                    (
                        entry.id,
                        entry.name.display.clone(),
                        entry.name.state,
                        entry.raw_name_hex.clone(),
                        entry.flags,
                    )
                })
                .collect(),
            proposed_paths,
            selected_ids: self.selected_entries.iter().copied().collect(),
            selected_folders: self.selected_folders.iter().cloned().collect(),
            review_open: self.filename_review.open,
            can_apply,
            can_place,
            collisions,
            remembered,
            pending_conversions: conversion_count,
            dirty: document.edits.is_dirty(),
            undo_redo_verified: scene == Scene::FilenameConversionStaged
                && self.capture_filename_workflow.step == 2,
            picker_pending: self.native_picker_pending(),
            picker_title: format!("Save {} As", document.snapshot.capabilities().format.label),
        })))
    }

    fn capture_select_group(&mut self, _context: &egui::Context) -> Result<(), String> {
        let document = self
            .document
            .as_ref()
            .ok_or("group capture document is missing")?;
        let row = self
            .rows
            .iter()
            .position(|row| {
                row.folder
                    .is_some_and(|index| &document.folders[index] == "Group/")
            })
            .ok_or("filename fixture does not show the Group folder")?;
        self.select_row(row, egui::Modifiers::NONE);
        Ok(())
    }
}
