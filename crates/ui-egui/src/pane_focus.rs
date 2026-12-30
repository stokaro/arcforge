//! Keyboard navigation between the three areas of the main workspace.

use egui::{Context, Id, Rect, Sense, Ui, WidgetRect};

use super::{ArchiveWorkspace, WorkspaceCommand, accessible_bounds, workspace_selection_color};

/// The free space around the contents of the archive pane.
pub(super) const ARCHIVE_MARGIN: i8 = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pane {
    Files,
    Archive,
    Inspector,
}

impl Pane {
    const ORDER: [Self; 3] = [Self::Files, Self::Archive, Self::Inspector];

    pub(super) fn id(self) -> Id {
        Id::unique(("workspace pane", self as u8))
    }

    fn label(self) -> &'static str {
        match self {
            Self::Files => "Files",
            Self::Archive => "Archive contents",
            Self::Inspector => "Inspector",
        }
    }

    /// The name of the group around the pane's contents for VoiceOver.
    fn group(self) -> &'static str {
        match self {
            Self::Files => "Files sidebar",
            Self::Archive => "Archive",
            Self::Inspector => "Inspector",
        }
    }

    fn bounds(self, context: &Context) -> Option<Rect> {
        widget(context, self.id()).map(|widget| widget.interact_rect)
    }

    fn at(context: &Context, position: egui::Pos2) -> Option<Self> {
        Self::ORDER.into_iter().find(|pane| {
            pane.bounds(context)
                .is_some_and(|rect| rect.contains(position))
        })
    }
}

/// A widget of this pass or the last one. `Context::read_response` takes the
/// focus from a focused widget when the pointer was released over another, so
/// a pane that a click had just focused would lose it again (#719).
fn widget(context: &Context, id: Id) -> Option<WidgetRect> {
    context.viewport(|viewport| {
        viewport
            .this_pass
            .widgets
            .get(id)
            .or_else(|| viewport.prev_pass.widgets.get(id))
            .copied()
    })
}

impl ArchiveWorkspace {
    pub(super) fn can_cycle_panes(&self) -> bool {
        self.inspector_return.is_none()
            && ((self.show_sidebar && !self.files_collapsed)
                || self.show_inspector
                || self.inline_extraction())
            && self.workspace_idle()
            && self.files_search_available()
            && self.inline_rename.is_none()
            && !self.inline_filename_review()
    }

    fn pane_visible(&self, pane: Pane) -> bool {
        if self.inspector_return.is_some() {
            return pane == Pane::Inspector;
        }
        match pane {
            Pane::Files => self.show_sidebar && !self.files_collapsed,
            Pane::Archive => true,
            Pane::Inspector => self.show_inspector || self.inline_extraction(),
        }
    }

    pub(super) fn note_workspace_pointer_focus(&mut self, context: &Context) {
        if let Some(position) = context.input(|input| {
            input.events.iter().rev().find_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    ..
                } => Some(*pos),
                _ => None,
            })
        }) && let Some(pane) = Pane::at(context, position)
        {
            self.last_workspace_pane = Some(pane);
        }
    }

    /// The list has the keyboard also while no widget has the focus, as after
    /// a click on a row. Tab and Shift-Tab then leave from the list. Without
    /// this, egui starts from the ends of the window, and the first Shift-Tab
    /// only reaches the list. On macOS the Inspector can be that place too.
    pub(super) fn start_tab_from_archive(&self, context: &Context) {
        let pane = if self.inspector_holds_keyboard(context) {
            Pane::Inspector
        } else {
            Pane::Archive
        };
        if context.input(|input| input.key_pressed(egui::Key::Tab))
            && self.document.is_some()
            && (pane == Pane::Inspector
                || self.archive_focus_holder(context) == Some(egui::accesskit_root_id()))
            && self.workspace_idle()
            && self.files_search_available()
            && self.inline_rename.is_none()
            && !self.inline_filename_review()
            && !self.drawn_menu_open()
            && !egui::Popup::is_any_open(context)
            && !self.forms_block_workspace(context)
            && !self.preview_window_focused(context)
        {
            context.memory_mut(|memory| memory.request_focus(pane.id()));
        }
    }

    /// The keyboard is in the Inspector after a click there, but a click gives
    /// the focus to no widget. On macOS no element had the focus then, so a
    /// reader could not say where the keyboard is (#762). Elsewhere it is on the
    /// window.
    fn inspector_holds_keyboard(&self, context: &Context) -> bool {
        cfg!(target_os = "macos")
            && !self.native_text_editing
            && self.focused_pane(context) == Pane::Inspector
            && context.memory(|memory| memory.focused()).is_none()
    }

    fn focused_workspace_widget(&self, context: &Context) -> Option<Pane> {
        if self.native_text_editing {
            return Some(if self.native_files_search_focused && self.show_sidebar {
                Pane::Files
            } else {
                Pane::Archive
            });
        }
        let id = context.memory(|memory| memory.focused())?;
        if id == Id::unique("archive_search") {
            return Some(Pane::Archive);
        }
        let widget = widget(context, id)?;
        // A View menu may take focus while overlapping a pane. Relative
        // commands start from the last workspace destination in that case.
        (widget.layer_id.order < egui::Order::Foreground)
            .then(|| Pane::at(context, widget.interact_rect.center()))
            .flatten()
    }

    fn focused_pane(&self, context: &Context) -> Pane {
        self.pane_focus_requested
            .or_else(|| self.focused_workspace_widget(context))
            .or(self.last_workspace_pane)
            .filter(|pane| self.pane_visible(*pane))
            .unwrap_or(Pane::Archive)
    }

    pub(super) fn archive_receives_navigation(&self, context: &Context) -> bool {
        self.inspector_return.is_none()
            && self.focused_pane(context) == Pane::Archive
            && !self.menu_heading_focused(context)
    }

    /// Whether the keyboard is on the drawn menu bar, where the arrow keys
    /// move between the menus (#721).
    fn menu_heading_focused(&self, context: &Context) -> bool {
        context
            .memory(|memory| memory.focused())
            .is_some_and(|id| self.menu_headings.contains(&id))
    }

    /// The accessibility node that holds the archive's keyboard focus: the
    /// archive pane, or the window while no widget has focus. `None` while
    /// another pane or a text field has the keyboard.
    pub(super) fn archive_focus_holder(&self, context: &Context) -> Option<Id> {
        if self.native_text_editing || !self.archive_receives_navigation(context) {
            return None;
        }
        match context.memory(|memory| memory.focused()) {
            None => Some(egui::accesskit_root_id()),
            Some(id) if id == Pane::Archive.id() => Some(id),
            Some(_) => None,
        }
    }

    pub(super) fn focus_archive_pane_anchor(&self, context: &Context) -> bool {
        context.memory(|memory| memory.has_focus(Pane::Archive.id()))
    }

    pub(super) fn cycle_pane_focus(&mut self, forward: bool, context: &Context) {
        if !self.can_cycle_panes()
            || self.forms_block_workspace(context)
            || self.preview_window_focused(context)
        {
            return;
        }
        let current = self.focused_pane(context) as usize;
        let step = if forward { 1 } else { Pane::ORDER.len() - 1 };
        let next = (1..Pane::ORDER.len())
            .map(|distance| Pane::ORDER[(current + step * distance) % Pane::ORDER.len()])
            .find(|pane| self.pane_visible(*pane));
        if let Some(next) = next {
            self.pane_focus_requested = Some(next);
            self.last_workspace_pane = Some(next);
            self.files_search_focus_pending = false;
            if next == Pane::Files {
                self.dispatch_command(WorkspaceCommand::FocusFilesSearch, context);
            }
            context.request_repaint();
        }
    }

    /// Whether AppKit must make the renderer its first responder, because the
    /// keyboard goes from one of its controls to an egui pane.
    pub fn take_render_view_request(&mut self) -> bool {
        std::mem::take(&mut self.render_view_requested)
            || matches!(
                self.pane_focus_requested,
                Some(Pane::Archive | Pane::Inspector)
            )
    }

    /// Give the pane the keyboard because a screen reader or a click chose one
    /// of its rows (#712, #733).
    pub(super) fn focus_pane_from_row(&mut self, pane: Pane, context: &Context) {
        context.memory_mut(|memory| memory.request_focus(pane.id()));
        self.render_view_requested = true;
    }

    /// The Inspector showed something of the document that another one
    /// replaces. The list has the keyboard for the new one (#775).
    pub(super) fn leave_inspector_with_document(&mut self) {
        if self.last_workspace_pane != Some(Pane::Inspector) {
            return;
        }
        self.last_workspace_pane = None;
        // After a click there no widget has the focus, and the list then has
        // the keyboard without a ring.
        if self.workspace_focus.is_some() {
            self.pane_focus_requested = Some(Pane::Archive);
        }
    }

    /// Escape took the focus from a drawn search field. The list or tree that
    /// the field filters gets it; without this no widget has it (#728).
    pub(super) fn leave_search_with_escape(&mut self, context: &Context) {
        // A search field that still has the focus sets this again.
        let Some(pane) = self.focused_search.take() else {
            return;
        };
        let escaped = context.input(|input| input.key_pressed(egui::Key::Escape))
            && context.memory(|memory| memory.focused()).is_none();
        if !escaped {
            return;
        }
        if pane == Pane::Files && self.favorites_rows.iter().any(|row| row.is_item()) {
            context.memory_mut(|memory| memory.request_focus(Pane::Files.id()));
        } else {
            self.leave_search(context);
        }
    }

    pub(super) fn register_workspace_pane(&self, ui: &mut Ui, pane: Pane) {
        let rect = ui.max_rect().intersect(ui.clip_rect());
        self.register_workspace_pane_in(ui, pane, rect);
    }

    /// Registers a pane over `rect`. Its place in the Tab order is where
    /// this is called.
    /// `rect` is where a click belongs to the pane. The caller gives the list
    /// or tree in it the bounds of its rows (#738).
    pub(super) fn register_workspace_pane_in(&self, ui: &mut Ui, pane: Pane, rect: Rect) {
        // VoiceOver goes into the panes one by one, and reaches only those that
        // have a name (#717). On other systems the list or tree inside has it.
        let windows_view =
            self.windows_workspace && pane == Pane::Archive && self.document.is_some();
        if (cfg!(target_os = "macos") || windows_view)
            && let Some(panel) = ui.stack().iter().find(|frame| frame.is_panel_ui())
        {
            // egui gives a container no bounds, and the frame of an element
            // without them is empty. The dividers reach into the panes, and a
            // reader should find them and not the group (#738).
            let divider = ui.style().interaction.resize_grab_radius_side;
            let area = panel
                .max_rect
                .intersect(ui.ctx().content_rect())
                .shrink2(egui::vec2(divider, 0.0));
            // The archive container keeps its stable name. Expose the
            // applied view on its parent even at a root without breadcrumbs.
            let name = if windows_view {
                super::entry_views::caption(self.applied_view_mode)
            } else {
                pane.group()
            };
            ui.ctx()
                .accesskit_node_builder(panel.unique_id, |node| node.set_label(name));
            if pane == Pane::Inspector && self.inspector_holds_keyboard(ui.ctx()) {
                ui.ctx()
                    .accesskit_node_builder(egui::accesskit_root_id(), |node| {
                        node.set_active_descendant(panel.unique_id.accesskit_id());
                    });
            }
            accessible_bounds::set(ui, panel.unique_id, area);
        }
        // While no widget has the focus the keyboard is on the list, as after
        // an archive opens or a row is clicked. Readers then name the list and
        // not the window (#728). The keyboard's row replaces it when it draws.
        let archive_rows = self.document.is_some()
            || self.opening_rows.as_ref().is_some_and(|(ticket, rows)| {
                self.current == Some(*ticket) && rows.snapshot.strong_count() != 0
            });
        if pane == Pane::Archive
            && archive_rows
            && self.archive_focus_holder(ui.ctx()) == Some(egui::accesskit_root_id())
        {
            ui.ctx()
                .accesskit_node_builder(egui::accesskit_root_id(), |node| {
                    node.set_active_descendant(pane.id().accesskit_id());
                });
        }
        let request = self.pane_focus_requested == Some(pane) && pane != Pane::Files;
        // The archive list and the Files tree are Tab stops of their own, as
        // native list, outline and tree views are; their rows are not (#703,
        // #707).
        let focusable = request
            || ui.memory(|memory| memory.has_focus(pane.id()))
            || (pane == Pane::Archive && archive_rows)
            || (pane == Pane::Files && self.favorites_rows.iter().any(|row| row.is_item()));
        let sense = if focusable {
            Sense::focusable_noninteractive()
        } else {
            Sense::hover()
        };
        let response = ui.interact(rect, pane.id(), sense);
        if focusable {
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Pane, true, pane.label()));
        }
        if request {
            response.request_focus();
        }
        if response.has_focus() && pane != Pane::Inspector {
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    pane.id(),
                    egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        ..Default::default()
                    },
                );
            });
        }
    }

    /// A control of the Inspector that had the focus is gone, as "Load Full
    /// Preview" is when it starts. egui then gives the focus to nothing, and
    /// the next Tab starts from the top of the window. The pane gets it
    /// (#762).
    fn keep_focus_in_inspector(&self, context: &Context) {
        if self.last_workspace_pane != Some(Pane::Inspector) || !self.pane_visible(Pane::Inspector)
        {
            return;
        }
        let Some(id) = context.memory(|memory| memory.focused()) else {
            return;
        };
        let gone = context.viewport(|viewport| {
            viewport
                .this_pass
                .widgets
                .get(id)
                .is_none()
                .then(|| viewport.prev_pass.widgets.get(id).copied())
                .flatten()
        });
        if gone.is_some_and(|widget| {
            // Windows and menus are drawn after this.
            widget.layer_id.order == egui::Order::Background
                && Pane::at(context, widget.interact_rect.center()) == Some(Pane::Inspector)
        }) {
            context.memory_mut(|memory| memory.request_focus(Pane::Inspector.id()));
        }
    }

    pub(super) fn finish_workspace_pane_focus(&mut self, ui: &Ui) {
        self.keep_focus_in_inspector(ui.ctx());
        if self.pane_focus_requested.is_some_and(|pane| {
            pane == Pane::Files
                || !self.pane_visible(pane)
                || ui.memory(|memory| memory.has_focus(pane.id()))
        }) {
            self.pane_focus_requested = None;
        }
        // A press in another pane names that pane at once, but egui moves the
        // focus only when the button is released. Until then the focused widget
        // says nothing new (#720).
        if !self.files_search_focus_pending && self.pane_focus_requested.is_none() {
            let focused = ui.memory(|memory| memory.focused());
            let moved = std::mem::replace(&mut self.workspace_focus, focused) != focused;
            if (moved || self.native_text_editing)
                && let Some(pane) = self.focused_workspace_widget(ui.ctx())
            {
                self.last_workspace_pane = Some(pane);
            }
        }
        for pane in [Pane::Archive, Pane::Inspector] {
            if !self.files_search_focus_pending
                && self.pane_visible(pane)
                && ui.memory(|memory| memory.has_focus(pane.id()))
                && let Some(rect) = pane.bounds(ui.ctx())
            {
                // An active, visible Windows table row draws its own ring.
                // Keep the pane indicator for empty and non-table views.
                if self.windows_workspace
                    && pane == Pane::Archive
                    && self.selection_count() > 0
                    && super::appearance::system_contrast(ui.ctx()).is_none()
                    && matches!(
                        self.applied_view_mode,
                        super::ViewMode::Outline
                            | super::ViewMode::FlatList
                            | super::ViewMode::List
                    )
                    && let Some(doc) = self.document.as_ref()
                    && let Some(key) = self.keyboard_row_key()
                    && self.row_selected(&key)
                    && self
                        .rows
                        .get(self.visible_rows.clone())
                        .is_some_and(|visible| {
                            visible.iter().any(|&row| super::row_is(doc, row, &key))
                        })
                {
                    continue;
                }
                // The frame stays in the margin, clear of the text.
                let margin = match pane {
                    Pane::Archive => f32::from(ARCHIVE_MARGIN),
                    Pane::Files | Pane::Inspector => 0.0,
                };
                ui.painter().rect_stroke(
                    rect.expand(margin - 2.0),
                    4.0,
                    egui::Stroke::new(1.5, workspace_selection_color(ui)),
                    egui::StrokeKind::Inside,
                );
            }
        }
    }
}
