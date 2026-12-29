//! The secondary windows where the platform has no toolkit of its own for
//! them: windows the workspace draws, on Linux and wherever a shell did not
//! take them over.
//!
//! They follow the system settings of GNOME and KDE: a list of pages with a
//! search field on the left, and the chosen page with its controls and one
//! line under each on the right. A list takes the keyboard as one control,
//! and its rows are reached with the arrow keys.

use arcforge_form::{
    Assistant, Control, Form, FormEvent, Order, Page, RadioOption, Row, Search, Table,
};
use std::sync::Arc;

use egui::accesskit::{Action, Live, Role, SortDirection};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::{FormHost, FormWindow};
use crate::appearance::{self, ContrastScroll as _};
use crate::row_menu::{MenuCommand, MenuEntry, popup_button};
use crate::{AlertParent, ArchiveWorkspace, keys};

const PAGES_WIDTH: f32 = 180.0;
/// The steps of an assistant have a second line that says what was chosen.
const STEPS_WIDTH: f32 = 200.0;
const STATE_LINE: f32 = 15.0;
const LABEL_WIDTH: f32 = 190.0;
const CHOICE_WIDTH: f32 = 270.0;
const DETAIL_HEIGHT: f32 = 130.0;
/// The same in an assistant, whose pages have more under a list.
const SHORT_DETAIL_HEIGHT: f32 = 76.0;

/// What the user did in this frame, and what must open over the window.
#[derive(Default)]
struct Outcome {
    events: Vec<FormEvent>,
    /// The choice button that was pressed, and the menu it opens.
    menu: Option<(Vec<MenuEntry>, egui::Response)>,
    /// What Return presses when it has the keyboard.
    buttons: Vec<egui::Id>,
    /// The keyboard starts in the radio buttons that are drawn next, at the
    /// one that is chosen.
    starts_in_radio: bool,
}

impl Outcome {
    /// The text that the user gave `row` in this frame. egui may draw a
    /// frame twice, and the form has the text from before it both times.
    fn typed(&self, row: u16) -> Option<&str> {
        self.events.iter().rev().find_map(|event| match event {
            FormEvent::Edit { row: edited, text } | FormEvent::Search { row: edited, text }
                if *edited == row =>
            {
                Some(text.as_str())
            }
            _ => None,
        })
    }
}

pub(in crate::forms) fn viewport(owner: egui::ViewportId, window: FormWindow) -> egui::ViewportId {
    let label = match window {
        FormWindow::Settings => "arcforge-settings",
        FormWindow::Activity => "arcforge-activity",
        FormWindow::Commands => "arcforge-commands",
        FormWindow::Filter => "arcforge-filter",
        FormWindow::Preset => "arcforge-preset",
        FormWindow::NewArchive => "arcforge-new-archive",
    };
    egui::ViewportId::from_hash_of((owner, label))
}

fn sizes(window: FormWindow) -> ([f32; 2], [f32; 2]) {
    match window {
        FormWindow::Settings => ([780.0, 560.0], [560.0, 360.0]),
        FormWindow::Activity => ([860.0, 600.0], [520.0, 360.0]),
        FormWindow::Commands => ([600.0, 480.0], [400.0, 300.0]),
        FormWindow::Filter => ([680.0, 780.0], [560.0, 400.0]),
        FormWindow::Preset => ([740.0, 560.0], [560.0, 360.0]),
        FormWindow::NewArchive => ([800.0, 640.0], [620.0, 420.0]),
    }
}

/// How often the archive window asks the system to show New Archive in front
/// of it, and the pause between.
const RAISE_TRIES: u8 = 10;
const RAISE_PAUSE: std::time::Duration = std::time::Duration::from_millis(200);

/// A window that a dialog of the system can belong to.
pub trait ParentWindow: HasWindowHandle + HasDisplayHandle {}

impl<T: HasWindowHandle + HasDisplayHandle> ParentWindow for T {}

/// What the app knows of the system's windows behind the viewports.
pub trait ViewportWindows {
    /// Lend the window of the viewport that is drawn now.
    fn lend(&self, id: egui::ViewportId, use_window: &mut dyn FnMut(&dyn ParentWindow));

    /// Keep `window` over `owner`, as a dialog, where the system lets a
    /// program do that.
    fn tie(&self, window: AlertParent, owner: AlertParent);
}

impl ArchiveWorkspace {
    /// Let the questions of a drawn window belong to it. Without this they
    /// belong to the archive window.
    pub fn set_viewport_windows(&mut self, windows: Arc<dyn ViewportWindows>) {
        self.forms.windows = Some(windows);
    }

    /// The system's window of this archive window, in each frame.
    pub fn set_own_window(&mut self, window: AlertParent) {
        self.forms.own_window = window;
    }

    /// The viewport of this archive window, also while New Archive is drawn.
    pub(crate) fn archive_viewport(&self, context: &egui::Context) -> egui::ViewportId {
        let own = viewport(self.forms.owner, FormWindow::NewArchive);
        if context.viewport_id() == own {
            self.forms.owner
        } else {
            context.viewport_id()
        }
    }

    /// New Archive stays over its archive window. Its window can be another
    /// one after it was closed.
    fn tie_new_archive(&mut self, viewport: egui::ViewportId) {
        let Some(windows) = self.forms.windows.clone() else {
            return;
        };
        windows.lend(viewport, &mut |window| {
            let window = AlertParent::of(window);
            if self.forms.tied != window.window {
                self.forms.tied = window.window;
                windows.tie(window, self.forms.own_window);
            }
        });
    }

    /// New Archive was asked for from outside, and there is no archive
    /// window yet: this window shows New Archive itself, and becomes the
    /// archive window when the archive is made. Where the platform shows
    /// New Archive, nothing changes.
    pub fn let_new_archive_stand_alone(&mut self) {
        self.forms.stands_alone =
            self.forms.host == FormHost::Drawn && self.new_archive_window_open();
    }

    /// This window shows New Archive and nothing else.
    pub(crate) fn new_archive_is_alone(&self) -> bool {
        self.forms.stands_alone && self.new_archive_window_open()
    }

    /// Draw New Archive in place of the archive window. False when that is
    /// not what this window shows.
    pub(crate) fn show_new_archive_alone(&mut self, ui: &mut egui::Ui) -> bool {
        if self.forms.stands_alone && self.new_archive.is_none() {
            self.forms.stands_alone = false;
            if self.has_nothing_to_show() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        let window = FormWindow::NewArchive;
        if !self.new_archive_is_alone() {
            return false;
        }
        self.sync_new_archive_window();
        let context = ui.ctx().clone();
        let Some(form) = self.form(window, &context) else {
            return false;
        };
        let mut query = String::new();
        let mut outcome = Outcome::default();
        self.show_drawn_menu(&context);
        let asks = self.new_archive_asks();
        if !asks && closes(&context, window, &form, &mut query, &mut outcome)
            || ui.input(|input| input.viewport().close_requested())
        {
            outcome.events.push(FormEvent::Closed);
        } else {
            keys::drop_modified_activation(&context, true);
            egui::CentralPanel::default().show(ui, |ui| {
                held_contents(ui, window, &form, asks, &mut query, &mut outcome);
            });
        }
        self.finish_drawn(window, outcome, context.viewport_id(), &context);
        true
    }

    /// The window that was drawn: open the menu of its pop-up button, and
    /// apply what the user did.
    fn finish_drawn(
        &mut self,
        window: FormWindow,
        outcome: Outcome,
        shown_in: egui::ViewportId,
        context: &egui::Context,
    ) {
        if let Some((entries, button)) = outcome.menu
            && !self.menu_open()
        {
            self.open_choice_menu_in(shown_in, entries, button.rect.left_bottom(), button.id);
        }
        // A text belongs to what was selected while it was typed, and
        // one frame can end it and select something else.
        let (edits, others): (Vec<_>, Vec<_>) =
            outcome.events.into_iter().partition(FormEvent::is_text);
        for event in edits.into_iter().chain(others) {
            self.apply_form_event(window, event, context);
        }
    }

    /// Keep the archive and any extraction draft alive behind Settings.
    /// The form model also drives the platform hosts, including the native
    /// confirmations for resets, files, passwords and external applications.
    pub(crate) fn show_settings_page(&mut self, ui: &mut egui::Ui) {
        if self.show_preset_review(ui) {
            self.show_drawn_menu(ui.ctx());
            return;
        }
        let window = FormWindow::Settings;
        let index = window as usize;
        let context = ui.ctx().clone();
        let Some(form) = self.form(window, &context) else {
            return;
        };
        if self.forms.settings_return.is_none() {
            self.forms.settings_return = context.memory(|memory| memory.focused());
        }
        let mut query = std::mem::take(&mut self.forms.queries[index]);
        let mut outcome = Outcome::default();
        let mut back =
            !self.menu_open() && closes(&context, window, &form, &mut query, &mut outcome);
        egui::Panel::top("settings-header").show(ui, |ui| {
            ui.add_space(6.);
            ui.horizontal(|ui| {
                back |= ui
                    .button(if self.document.is_some() {
                        "Back to archive"
                    } else {
                        "Back"
                    })
                    .clicked();
                ui.heading("Settings");
            });
            if let Some(recovery) = &self.settings_recovery {
                use crate::preferences::SettingsRecovery;
                let reading = matches!(recovery, SettingsRecovery::Reading(_));
                ui.label(match recovery {
                    SettingsRecovery::Unreadable => "ArcForge could not read settings.json. Changes and Activity stay in this session.",
                    SettingsRecovery::Reading(_) => "Reading settings.json…",
                    SettingsRecovery::Failed => "ArcForge still cannot read settings.json. Repair the file and retry. Changes and Activity stay in this session.",
                });
                ui.horizontal_wrapped(|ui| {
                    let reveal = crate::HelpItem::RevealSettings;
                    if ui.add_enabled(self.help_item_enabled(reveal), egui::Button::new("Open settings file location")).clicked() {
                        self.run_help(reveal, &context);
                    }
                    if ui.add_enabled(!reading, egui::Button::new("Retry")).clicked() {
                        self.retry_settings(&context);
                    }
                });
            }
            ui.add_space(6.);
        });
        egui::CentralPanel::default().show(ui, |ui| {
            contents(ui, window, &form, &mut query, &mut outcome);
        });
        self.forms.queries[index] = query;
        self.forms.activate[index] = false;
        if back {
            end_edits(&context, window, &form, &mut outcome);
            outcome.events.push(FormEvent::Closed);
        }
        let viewport = context.viewport_id();
        self.finish_drawn(window, outcome, viewport, &context);
        if !self.form_window_open(window) {
            if let Some(id) = self.forms.settings_return.take() {
                context.memory_mut(|memory| memory.request_focus(id));
            }
            let page = shown_page_id(viewport, window);
            context.data_mut(|data| data.remove::<usize>(page));
        }
        self.show_drawn_menu(&context);
    }

    /// Draw the open windows, unless the platform shows them.
    pub(crate) fn show_form_windows(&mut self, context: &egui::Context) {
        if self.forms.host != FormHost::Drawn {
            return;
        }
        self.sync_new_archive_window();
        self.reopen_forms(context);
        self.raise_new_archive(context);
        let owner = context.viewport_id();
        self.forms.owner = owner;
        for window in FormWindow::ALL {
            let id = viewport(owner, window);
            let activate = std::mem::take(&mut self.forms.activate[window as usize]);
            let Some(form) = self.form(window, context) else {
                self.close_drawn_menu_in(id);
                context.data_mut(|data| {
                    for viewport in [id, owner] {
                        data.remove::<usize>(shown_page_id(viewport, window));
                    }
                    // Whoever closed the window, its next one starts anew.
                    let typed = data.remove_temp::<Vec<egui::Id>>(typed_texts_id(window));
                    for text in typed.into_iter().flatten() {
                        data.remove::<String>(text);
                    }
                });
                continue;
            };
            let mut query = std::mem::take(&mut self.forms.queries[window as usize]);
            let (size, least) = sizes(window);
            let mut outcome = Outcome::default();
            let embedded = context.embed_viewports();
            if embedded {
                // A test without windows of the system, and egui in a page.
                let mut open = !closes(context, window, &form, &mut query, &mut outcome);
                let bounds = context.content_rect();
                egui::Window::new(&form.title)
                    .id(egui::Id::unique(("form", window)))
                    .open(&mut open)
                    .collapsible(false)
                    .constrain_to(bounds)
                    .fixed_size(egui::vec2(size[0], size[1]).min(bounds.size() * 0.9))
                    .show(context, |ui| {
                        contents(ui, window, &form, &mut query, &mut outcome)
                    });
                if !open {
                    end_edits(context, window, &form, &mut outcome);
                    outcome.events.push(FormEvent::Closed);
                }
            } else {
                if activate {
                    context.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
                }
                let builder = egui::ViewportBuilder::default()
                    .with_title(&form.title)
                    .with_inner_size(size)
                    .with_min_inner_size(least)
                    .with_transparent(false)
                    .with_app_id("org.stokaro.arcforge");
                context.show_viewport_immediate(id, builder, |ui, _| {
                    // Ctrl+Return creates in New Archive.
                    let creates = window == FormWindow::NewArchive;
                    keys::drop_modified_activation(ui.ctx(), creates);
                    crate::accessible_bounds::name_window(ui.ctx(), &form.title);
                    // The menu of a pop-up button here takes its keys first.
                    self.show_drawn_menu(ui.ctx());
                    if window == FormWindow::NewArchive {
                        self.tie_new_archive(ui.ctx().viewport_id());
                    }
                    let asks = self.question_window() == Some(window);
                    if asks {
                        let viewport = ui.ctx().viewport_id();
                        let context = ui.ctx().clone();
                        if let Some(windows) = self.forms.windows.clone() {
                            windows.lend(viewport, &mut |parent| {
                                self.service_native_picker(parent, &context);
                            });
                        }
                        if ui.input(|input| input.viewport().close_requested()) {
                            ui.ctx()
                                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
                        }
                    } else if closes(ui.ctx(), window, &form, &mut query, &mut outcome)
                        || ui.input(|input| input.viewport().close_requested())
                    {
                        end_edits(ui.ctx(), window, &form, &mut outcome);
                        outcome.events.push(FormEvent::Closed);
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        ui.ctx()
                            .send_viewport_cmd_to(owner, egui::ViewportCommand::Focus);
                        return;
                    }
                    egui::CentralPanel::default().show(ui, |ui| {
                        held_contents(ui, window, &form, asks, &mut query, &mut outcome);
                    });
                });
            }
            self.forms.queries[window as usize] = query;
            let shown_in = if embedded { context.viewport_id() } else { id };
            self.finish_drawn(window, outcome, shown_in, context);
        }
    }

    /// The archive window waits for New Archive. When it comes to the front,
    /// by a click or from the file manager, New Archive comes with it.
    fn raise_new_archive(&mut self, context: &egui::Context) {
        let (focused, now) =
            context.input(|input| (input.viewport().focused == Some(true), input.time));
        if !focused || !self.forms.new_archive {
            self.forms.raising = None;
            return;
        }
        // A window manager ignores this until it knows the new window, and
        // Wayland ignores it always.
        let (next, left) = self.forms.raising.unwrap_or((now, RAISE_TRIES));
        if left == 0 {
            return;
        }
        if now < next {
            // An intervening repaint consumes the previous wakeup. Keep
            // the same deadline while the owner still has the keyboard.
            context.request_repaint_after(std::time::Duration::from_secs_f64(next - now));
            return;
        }
        self.forms.activate[FormWindow::NewArchive as usize] = true;
        self.forms.raising = Some((now + RAISE_PAUSE.as_secs_f64(), left - 1));
        if left > 1 {
            context.request_repaint_after(RAISE_PAUSE);
        }
    }
}

/// The contents of a window that a question of the system can be over. It
/// takes nothing then, as the window under a sheet on macOS does.
fn held_contents(
    ui: &mut egui::Ui,
    window: FormWindow,
    form: &Form,
    asks: bool,
    query: &mut String,
    outcome: &mut Outcome,
) {
    if asks {
        ui.disable();
        ui.input_mut(|input| input.events.retain(|event| !crate::is_held(event)));
    }
    contents(ui, window, form, query, outcome);
    if asks {
        *outcome = Outcome::default();
    }
}

/// Whether a key closes the window. Escape ends a search first, as it does
/// in the settings of GNOME and KDE.
fn closes(
    context: &egui::Context,
    window: FormWindow,
    form: &Form,
    query: &mut String,
    outcome: &mut Outcome,
) -> bool {
    if egui::Popup::is_any_open(context) {
        return false;
    }
    let none = egui::Modifiers::NONE;
    if context.input_mut(|input| keys::consume(input, none, egui::Key::Escape)) {
        if !query.is_empty() {
            query.clear();
            return false;
        }
        let page = form.current().map_or(&[][..], |page| &page.rows);
        let searched = page.iter().find(|row| match &row.control {
            Control::Table(table) => table
                .search
                .as_ref()
                .is_some_and(|one| !one.text.is_empty()),
            _ => false,
        });
        if let Some(row) = searched {
            outcome.events.push(FormEvent::Search {
                row: row.key,
                text: String::new(),
            });
            // Escape took the keyboard from the field.
            context.memory_mut(|memory| memory.request_focus(table_search_id(window, row.key)));
        }
        return searched.is_none();
    }
    context.input_mut(|input| keys::consume(input, egui::Modifiers::COMMAND, egui::Key::W))
}

/// The id of a text field. It also holds a text that counts only when the
/// user ends the editing, until then.
fn text_id(window: FormWindow, key: u16) -> egui::Id {
    egui::Id::unique(("form-text", window, key))
}

/// The fields of a window that have a text which is still typed.
fn typed_texts_id(window: FormWindow) -> egui::Id {
    egui::Id::unique(("form-typed-texts", window))
}

/// The id of a table's list.
fn list_id(window: FormWindow, key: u16) -> egui::Id {
    egui::Id::unique(("form-list", window, key))
}

/// The id of a table's own search field.
fn table_search_id(window: FormWindow, key: u16) -> egui::Id {
    egui::Id::unique(("form-table-search", window, key))
}

/// Report the texts that are still being typed in a window that closes.
/// There is no OK button, so closing saves them.
fn end_edits(context: &egui::Context, window: FormWindow, form: &Form, outcome: &mut Outcome) {
    for row in form.pages.iter().flat_map(|page| &page.rows) {
        if let Control::Text { value, .. } = &row.control
            && let Some(text) =
                context.data_mut(|data| data.remove_temp::<String>(text_id(window, row.key)))
            && text != *value
        {
            let row = row.key;
            outcome.events.push(FormEvent::Edit { row, text });
        }
    }
}

fn contents(
    ui: &mut egui::Ui,
    window: FormWindow,
    form: &Form,
    query: &mut String,
    outcome: &mut Outcome,
) {
    if let Some(assistant) = &form.assistant {
        assistant_window(ui, window, form, assistant, outcome);
    } else if form.is_table() {
        table_window(ui, window, form, query, outcome);
    } else if let [page] = form.pages.as_slice() {
        // The title of the window names the page.
        page_rows(ui, window, page, outcome);
    } else {
        pages_window(ui, window, form, query, outcome);
    }
}

/// A search field that is ready to type in when its window opens. Ctrl+F
/// returns to it, and Down goes to `list`, the list it searches.
fn search_field(
    ui: &mut egui::Ui,
    window: FormWindow,
    form: &Form,
    query: &mut String,
    list: Option<egui::Id>,
) {
    let id = egui::Id::unique(("form-search", window));
    if ui.input_mut(|input| keys::consume(input, egui::Modifiers::COMMAND, egui::Key::F)) {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    if let Some(list) = list
        && ui.memory(|memory| memory.has_focus(id))
        && ui.input_mut(|input| keys::consume(input, egui::Modifiers::NONE, egui::Key::ArrowDown))
    {
        ui.memory_mut(|memory| memory.request_focus(list));
    }
    let response = ui.add(
        egui::TextEdit::singleline(query)
            .id(id)
            .desired_width(f32::INFINITY)
            .hint_text(&form.search_hint),
    );
    appearance::editor_outline(ui, &response);
    ui.ctx()
        .accesskit_node_builder(id, |node| node.set_label(form.search_hint.as_str()));
    let opened = id.with("opened");
    let frame = ui.ctx().cumulative_frame_nr_for(ui.ctx().viewport_id());
    let last: Option<u64> = ui.data_mut(|data| {
        let last = data.get_temp(opened);
        data.insert_temp(opened, frame);
        last
    });
    // The first frame after the window was closed, or the first ever.
    if last.is_none_or(|last| last + 1 < frame) {
        response.request_focus();
    }
}

fn pages_window(
    ui: &mut egui::Ui,
    window: FormWindow,
    form: &Form,
    query: &mut String,
    outcome: &mut Outcome,
) {
    egui::Panel::left(egui::Id::unique(("form-pages", window)))
        .exact_size(PAGES_WIDTH)
        .resizable(false)
        .show(ui, |ui| {
            let list = egui::Id::unique(("form-page-list", window));
            search_field(ui, window, form, query, Some(list));
            ui.add_space(8.0);
            let current = query.trim().is_empty().then_some(form.page);
            if let Some(page) = page_list(ui, list, form, current) {
                query.clear();
                outcome.events.push(FormEvent::Page(page));
            }
        });
    let found;
    let page = if query.trim().is_empty() {
        form.current()
    } else {
        found = form.results(query);
        Some(&found)
    };
    let Some(page) = page else { return };
    egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(14, 2))
        .show(ui, |ui| page_contents(ui, window, page, outcome));
}

/// The steps at the side, the page with its question, and the buttons under
/// both.
fn assistant_window(
    ui: &mut egui::Ui,
    window: FormWindow,
    form: &Form,
    assistant: &Assistant,
    outcome: &mut Outcome,
) {
    let dropped: Vec<_> = ui.input(|input| {
        let files = input.raw.dropped_files.iter();
        files.map(|file| file.path().to_path_buf()).collect()
    });
    if !dropped.is_empty() && !assistant.locked {
        outcome.events.push(FormEvent::Files(dropped));
    }
    let context = ui.ctx().clone();
    let free = !egui::Popup::is_any_open(&context);
    // egui would take it as a click on what has the keyboard.
    let create = free
        && ui.input_mut(|input| keys::consume(input, egui::Modifiers::COMMAND, egui::Key::Enter));
    // Return presses a button that has the keyboard. Anything else has no use
    // for it, and Return goes on, as it does in a dialog of the system.
    let pushed = egui::Id::unique(("form-push-buttons", window));
    let buttons: Vec<egui::Id> = ui.data(|data| data.get_temp(pushed)).unwrap_or_default();
    let focused = ui.memory(|memory| memory.focused());
    let on_button = focused.is_some_and(|id| buttons.contains(&id));
    let pressed = free
        && !on_button
        && ui.input_mut(|input| keys::consume(input, egui::Modifiers::NONE, egui::Key::Enter));

    // Tab goes in the order in which egui draws: the page, the buttons, the
    // steps. So the panels need their sizes from the frame before.
    let around = egui::Id::unique(("form-panels", window));
    let before: Option<egui::Vec2> = ui.data(|data| data.get_temp(around));
    let now = if let Some(panels) = before {
        if !assistant.locked {
            start_on_the_page(ui, window, form, outcome);
        }
        let mut place = ui.available_rect_before_wrap();
        place.min.x += panels.x;
        place.max.y -= panels.y;
        let mut inner = ui.new_child(egui::UiBuilder::new().id_salt("form-page").max_rect(place));
        inner.set_clip_rect(place.intersect(ui.clip_rect()));
        assistant_page(&mut inner, window, form, outcome);
        assistant_panels(ui, window, form, assistant, outcome)
    } else {
        let panels = assistant_panels(ui, window, form, assistant, outcome);
        assistant_page(ui, window, form, outcome);
        panels
    };
    if before.is_none_or(|before| (before - now).abs().max_elem() > 0.5) {
        ui.data_mut(|data| data.insert_temp(around, now));
        context.request_discard("the panels have their sizes now");
    }
    let drawn = std::mem::take(&mut outcome.buttons);
    ui.data_mut(|data| data.insert_temp(pushed, drawn));

    // The page comes first: what was pressed there counts before Return.
    // Another page changes no answer, so Create counts beside it. A slow frame
    // can hold both.
    let beside =
        |event: &FormEvent| event.is_text() || create && matches!(event, FormEvent::Page(_));
    if (pressed || create) && !assistant.locked && outcome.events.iter().all(beside) {
        let saves = assistant
            .enter
            .filter(|(field, _)| pressed && focused == Some(text_id(window, *field)));
        match form.next_page() {
            _ if let Some((_, row)) = saves => outcome.events.push(FormEvent::Press { row }),
            Some(next) if !create => outcome.events.push(FormEvent::Page(next)),
            _ if assistant.can_finish => outcome.events.push(FormEvent::Finish),
            _ => {}
        }
    }
    let leaves = |event: &FormEvent| {
        matches!(
            event,
            FormEvent::Page(_) | FormEvent::Detail(_) | FormEvent::Finish
        )
    };
    if pressed || outcome.events.iter().any(leaves) {
        end_edits(&context, window, form, outcome);
    }
}

/// The page that was on screen in the last frame of a window.
fn shown_page_id(viewport: egui::ViewportId, window: FormWindow) -> egui::Id {
    egui::Id::unique(("form-shown-page", viewport, window))
}

/// Give the keyboard to the first field of a page that comes on screen, unless
/// the user moves in the list of steps.
fn start_on_the_page(ui: &egui::Ui, window: FormWindow, form: &Form, outcome: &mut Outcome) {
    let shown = shown_page_id(ui.ctx().viewport_id(), window);
    let before: Option<usize> = ui.data(|data| data.get_temp(shown));
    let place = if form.brief().is_some() {
        usize::MAX
    } else {
        form.page
    };
    if before == Some(place) {
        return;
    }
    ui.data_mut(|data| data.insert_temp(shown, place));
    if let Some(brief) = form.brief()
        && let Some(Row {
            control: Control::Text { value, .. },
            ..
        }) = form.row(brief.focus)
    {
        use egui::text::{CCursor, CCursorRange};
        let id = text_id(window, brief.focus);
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(
            CCursor::new(0),
            CCursor::new(value.chars().count()),
        )));
        egui::TextEdit::store_state(ui.ctx(), id, state);
        ui.memory_mut(|memory| memory.request_focus(id));
        return;
    }
    let steps = egui::Id::unique(("form-page-list", window));
    let rows = form.current().map_or(&[][..], |page| &page.rows);
    let silent = |row: &&Row| {
        matches!(
            row.control,
            Control::Heading | Control::Note { button: None, .. }
        )
    };
    let first = rows.iter().find(|row| !silent(row));
    ui.memory_mut(|memory| {
        if memory.focused() == Some(steps) {
            return;
        }
        // The list, and not the views over it.
        if let Some(row) = first
            && matches!(row.control, Control::Table(_))
        {
            memory.request_focus(list_id(window, row.key));
            return;
        }
        if let Some(focused) = memory.focused() {
            memory.surrender_focus(focused);
        }
        if first.is_some_and(|row| matches!(row.control, Control::Radio { .. })) {
            outcome.starts_in_radio = true;
            return;
        }
        memory.move_focus(egui::FocusDirection::Next);
    });
}

fn assistant_page(ui: &mut egui::Ui, window: FormWindow, form: &Form, outcome: &mut Outcome) {
    let Some(page) = form.current() else { return };
    egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(14, 2))
        .show(ui, |ui| {
            let question = egui::RichText::new(&page.question).heading();
            let title = ui.label(appearance::strong(ui, question));
            ui.ctx().accesskit_node_builder(title.id, |node| {
                node.set_role(Role::Heading);
            });
            ui.add_space(8.0);
            page_rows(ui, window, page, outcome);
        });
}

/// The buttons and the steps. Returns the width of the steps and the height of
/// the buttons.
fn assistant_panels(
    ui: &mut egui::Ui,
    window: FormWindow,
    form: &Form,
    assistant: &Assistant,
    outcome: &mut Outcome,
) -> egui::Vec2 {
    let buttons = egui::Panel::bottom(egui::Id::unique(("form-buttons", window)))
        .resizable(false)
        .show(ui, |ui| {
            assistant_buttons(ui, window, form, assistant, outcome)
        });
    if form.brief().is_some() {
        return egui::vec2(0.0, buttons.response.rect.height());
    }
    let steps = egui::Panel::left(egui::Id::unique(("form-pages", window)))
        .exact_size(STEPS_WIDTH)
        .resizable(false)
        .show(ui, |ui| {
            // The ring around the first step needs this.
            ui.add_space(4.0);
            let list = egui::Id::unique(("form-page-list", window));
            let page = page_list(ui, list, form, Some(form.page));
            if let Some(page) = page.filter(|_| !assistant.locked) {
                outcome.events.push(FormEvent::Page(page));
            }
        });
    egui::vec2(steps.response.rect.width(), buttons.response.rect.height())
}

/// Cancel at the left, then the status, and the others at the right. Tab
/// reaches them in this order.
fn assistant_buttons(
    ui: &mut egui::Ui,
    window: FormWindow,
    form: &Form,
    assistant: &Assistant,
    outcome: &mut Outcome,
) {
    let next = form.next_page();
    // How wide the buttons at the right were in the last frame.
    let wide = egui::Id::unique(("form-buttons-right", window));
    let right: f32 = ui.data(|data| data.get_temp(wide)).unwrap_or(0.0);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let cancel = ui.button("Cancel");
        if cancel.clicked() {
            outcome.events.push(FormEvent::Closed);
        }
        let spacing = ui.spacing().item_spacing.x;
        let room = (ui.available_width() - right - spacing).max(0.0);
        let height = ui.spacing().interact_size.y;
        ui.allocate_ui_with_layout(
            egui::vec2(room, height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(room);
                let text = egui::RichText::new(&assistant.status).small();
                let status = ui.add(egui::Label::new(text).truncate());
                ui.ctx().accesskit_node_builder(status.id, |node| {
                    node.set_role(Role::Status);
                    node.set_live(Live::Polite);
                    node.set_label(form.spoken_status());
                });
            },
        );
        let left = ui.cursor().left();
        let detail = form.detail_button();
        let back = egui::Button::new(detail.map_or(assistant.back.as_str(), |(text, _)| text));
        let back = ui.add_enabled(
            (form.page > 0 || detail.is_some()) && !assistant.locked,
            back,
        );
        if back.clicked() {
            if let Some((_, steps)) = detail {
                outcome.events.push(FormEvent::Detail(steps));
            } else {
                outcome.events.push(FormEvent::Page(form.page - 1));
            }
        }
        outcome.buttons.extend([cancel.id, back.id]);
        if form.brief().is_none() {
            let forward = default_button(ui, &assistant.forward, next.is_some());
            let forward = ui.add_enabled(next.is_some() && !assistant.locked, forward);
            if forward.clicked()
                && let Some(next) = next
            {
                outcome.events.push(FormEvent::Page(next));
            }
            outcome.buttons.push(forward.id);
        }
        let finish = default_button(ui, &assistant.finish, next.is_none());
        let finish = ui.add_enabled(assistant.can_finish, finish);
        if finish.clicked() {
            outcome.events.push(FormEvent::Finish);
        }
        let now = finish.rect.right() - left;
        if (now - right).abs() > 0.5 {
            ui.data_mut(|data| data.insert_temp(wide, now));
            ui.ctx().request_discard("the buttons have their width now");
        }
        outcome.buttons.push(finish.id);
    });
    ui.add_space(4.0);
}

/// The button that Return presses has the accent color.
fn default_button<'a>(ui: &egui::Ui, title: &'a str, default: bool) -> egui::Button<'a> {
    if default {
        let colors = ui.visuals().selection;
        egui::Button::new(egui::RichText::new(title).color(colors.stroke.color))
            .fill(colors.bg_fill)
    } else {
        egui::Button::new(title)
    }
}

/// The pages as one control: Tab reaches the list, and the arrow keys change
/// the page. Returns the page the user chose. A search shows no page, so
/// `current` is `None`.
fn page_list(
    ui: &mut egui::Ui,
    id: egui::Id,
    form: &Form,
    current: Option<usize>,
) -> Option<usize> {
    let states = form.assistant.is_some();
    let state_line = if states { STATE_LINE } else { 0.0 };
    let line = ui.spacing().interact_size.y + 6.0 + state_line;
    let gap = ui.spacing().item_spacing.y;
    let count = form.pages.len();
    let height = count as f32 * (line + gap) - gap;
    let (outer, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    let list = ui.interact(outer, id, egui::Sense::click());
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_role(Role::TabList);
        node.set_label(if states { "Steps" } else { "Pages" });
        node.set_size_of_set(count);
        node.add_action(Action::Focus);
    });
    let mut chosen = list_keys(ui, id, current, count, count);
    for (index, page) in form.pages.iter().enumerate() {
        let rect = egui::Rect::from_min_size(
            outer.min + egui::vec2(0.0, index as f32 * (line + gap)),
            egui::vec2(outer.width(), line),
        );
        let selected = current == Some(index);
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .id_salt((id, index))
                .max_rect(rect)
                .layout(egui::Layout::top_down_justified(egui::Align::Min)),
        );
        let title = if states { "" } else { page.title.as_str() };
        let response = row.add_sized(
            rect.size(),
            egui::Button::selectable(selected, title)
                .right_text(egui::Atoms::default())
                .sense(egui::Sense::CLICK),
        );
        if states {
            step_texts(&mut row, rect, page, selected);
        }
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_role(Role::Tab);
            node.clear_toggled();
            node.set_selected(selected);
            if states {
                node.set_label(format!("{}, {}", page.title, page.state));
            }
            node.set_position_in_set(index + 1);
            node.add_action(Action::Click);
            node.add_action(Action::Focus);
        });
        if selected {
            let active = response.id.accesskit_id();
            ui.ctx()
                .accesskit_node_builder(id, |node| node.set_active_descendant(active));
        }
        // While a search hides the page, the ring is on the whole list.
        if selected && list.has_focus() {
            focus_ring(ui, rect.expand(2.0));
        }
        if response.clicked() || crate::focus_requested(ui, response.id) {
            chosen = Some(index);
            ui.memory_mut(|memory| memory.request_focus(id));
        }
    }
    if current.is_none() && list.has_focus() {
        focus_ring(ui, outer);
    }
    chosen.filter(|chosen| Some(*chosen) != current)
}

/// The name of a step, and under it what was chosen there.
fn step_texts(ui: &mut egui::Ui, rect: egui::Rect, page: &Page, selected: bool) {
    let colors = ui.visuals();
    let (name, state) = if selected {
        (colors.selection.stroke.color, colors.selection.stroke.color)
    } else {
        (colors.text_color(), colors.weak_text_color())
    };
    let (top, bottom) = rect
        .shrink2(egui::vec2(0.0, 3.0))
        .split_top_bottom_at_y(rect.bottom() - STATE_LINE - 5.0);
    cell_text(ui, top, egui::RichText::new(&page.title).color(name));
    cell_text(
        ui,
        bottom,
        egui::RichText::new(&page.state).small().color(state),
    );
}

fn focus_ring(ui: &egui::Ui, rect: egui::Rect) {
    ui.painter().rect_stroke(
        rect,
        6,
        egui::Stroke::new(2.0, ui.visuals().selection.bg_fill),
        egui::StrokeKind::Outside,
    );
}

fn page_contents(ui: &mut egui::Ui, window: FormWindow, page: &Page, outcome: &mut Outcome) {
    ui.label(appearance::strong(
        ui,
        egui::RichText::new(&page.title).heading(),
    ));
    ui.add_space(8.0);
    // A table that has the page for itself takes its height.
    if let [
        row @ Row {
            control: Control::Table(table),
            ..
        },
    ] = page.rows.as_slice()
    {
        note(ui, &row.detail);
        ui.add_space(6.0);
        table_contents(ui, window, row, table, None, ui.available_height(), outcome);
        return;
    }
    page_rows(ui, window, page, outcome);
}

/// The height of a list that shares its page, and the least one of a list
/// that takes the rest of it.
const LIST_HEIGHT: f32 = 190.0;
/// The same for a list with few rows.
const SHORT_LIST_HEIGHT: f32 = 144.0;

fn page_rows(ui: &mut egui::Ui, window: FormWindow, page: &Page, outcome: &mut Outcome) {
    const BETWEEN: f32 = 12.0;
    let room = ui.available_height();
    // A scroll bar that is shown stands beside the page, not over its lists.
    let over = ui.spacing().scroll.floating_allocated_width;
    ui.spacing_mut().scroll.floating_allocated_width = 12.0;
    egui::ScrollArea::vertical()
        .id_salt(("form-page", window, &page.title))
        .auto_shrink([false, false])
        .show_contrasted(ui, |ui| {
            ui.spacing_mut().scroll.floating_allocated_width = over;
            let top = ui.cursor().top();
            // What the last row leaves under itself, so that a page that
            // fits has no scroll bar.
            let under = BETWEEN + ui.spacing().item_spacing.y;
            // The last list takes what the rows after it leave. Their height
            // is that of the last frame.
            let is_list = |row: &Row| matches!(row.control, Control::Table(_));
            let last = page.rows.len().saturating_sub(1);
            let filling = page.rows.iter().rposition(is_list).unwrap_or(last);
            let below = egui::Id::unique(("form-below", window, &page.title, page.rows.len()));
            let after: f32 = ui.data(|data| data.get_temp(below)).unwrap_or(0.0);
            let mut end = top;
            for (index, row) in page.rows.iter().enumerate() {
                let rest =
                    (index == filling).then(|| room - (ui.cursor().top() - top) - under - after);
                form_row(ui, window, row, rest, outcome);
                ui.add_space(BETWEEN);
                if index == filling {
                    end = ui.cursor().top();
                }
            }
            let now = ui.cursor().top() - end;
            if (now - after).abs() > 0.5 {
                ui.data_mut(|data| data.insert_temp(below, now));
                ui.ctx().request_repaint();
            }
            appearance::reveal_focus(ui);
        });
}

/// The line under a control that says what it changes.
fn note(ui: &mut egui::Ui, text: &str) {
    if !text.is_empty() {
        ui.add(egui::Label::new(egui::RichText::new(text).small().weak()).wrap());
    }
}

/// Let a screen reader say the note of `row` with its control.
fn describe(ui: &egui::Ui, control: egui::Id, row: &Row) {
    if !row.detail.is_empty() {
        ui.ctx()
            .accesskit_node_builder(control, |node| node.set_description(row.detail.as_str()));
    }
}

/// One row of a page. `rest` is the height the page has left for the last
/// one, which a table takes.
fn form_row(
    ui: &mut egui::Ui,
    window: FormWindow,
    row: &Row,
    rest: Option<f32>,
    outcome: &mut Outcome,
) {
    match &row.control {
        Control::Heading => {
            ui.add_space(4.0);
            ui.label(appearance::strong(ui, row.label.as_str()));
        }
        Control::Toggle(on) => {
            let mut on = *on;
            let box_width = ui.spacing().icon_width + ui.spacing().icon_spacing;
            let label = appearance::window_text(ui, row.label.as_str());
            let toggle = ui.add_enabled(row.enabled, egui::Checkbox::new(&mut on, label));
            describe(ui, toggle.id, row);
            if toggle.changed() {
                outcome.events.push(FormEvent::Toggle { row: row.key, on });
            }
            ui.horizontal(|ui| {
                ui.add_space(box_width);
                ui.vertical(|ui| note(ui, &row.detail));
            });
        }
        Control::Choice { options, selected } => labeled(ui, row, |ui| {
            let value = options.get(*selected).map_or("", String::as_str);
            let button = popup_button(ui, row.enabled, &row.label, value, Some(CHOICE_WIDTH));
            describe(ui, button.id, row);
            outcome.buttons.push(button.id);
            if button.clicked() {
                let entries = options
                    .iter()
                    .enumerate()
                    .map(|(option, title)| MenuEntry::Item {
                        title: title.clone(),
                        enabled: true,
                        checked: Some(option == *selected),
                        radio: true,
                        shortcut: None,
                        command: MenuCommand::ChooseInForm {
                            window,
                            row: row.key,
                            option,
                        },
                    })
                    .collect();
                outcome.menu = Some((entries, button));
            }
        }),
        Control::Button { title } => labeled(ui, row, |ui| {
            let button = ui.add_enabled(row.enabled, egui::Button::new(title));
            describe(ui, button.id, row);
            outcome.buttons.push(button.id);
            if button.clicked() {
                outcome.events.push(FormEvent::Press { row: row.key });
            }
        }),
        Control::Text { value, hint, live } => labeled(ui, row, |ui| {
            let value = outcome.typed(row.key).unwrap_or(value).to_owned();
            if let Some(text) = text_field(ui, window, row, &value, hint, *live) {
                outcome.events.push(FormEvent::Edit { row: row.key, text });
            }
        }),
        Control::Radio { options, selected } => radio(ui, row, options, *selected, outcome),
        Control::Scale {
            stops,
            selected,
            ends,
        } => scale(ui, row, stops, *selected, ends, outcome),
        Control::Disclosure(open) => {
            let id = egui::Id::unique(("form-disclosure", window, row.key));
            outcome.buttons.push(id);
            if disclosure(ui, id, &row.label, *open) && row.enabled {
                outcome.events.push(FormEvent::Toggle {
                    row: row.key,
                    on: !open,
                });
            }
        }
        Control::Note { warning, button } => {
            if notice(ui, row, *warning, button.as_deref(), outcome) {
                outcome.events.push(FormEvent::Press { row: row.key });
            }
        }
        // egui would keep the text and its undo history in ordinary memory,
        // so the password is typed in a prompt of the system.
        Control::NewPassword(fields) => labeled(ui, row, |ui| {
            let button = ui.add_enabled(row.enabled, egui::Button::new(&fields.button));
            describe(ui, button.id, row);
            outcome.buttons.push(button.id);
            if button.clicked() {
                outcome.events.push(FormEvent::Press { row: row.key });
            }
        }),
        Control::Table(table) => {
            let top = ui.cursor().top();
            // The question of the page names the list already.
            if window != FormWindow::NewArchive {
                ui.label(appearance::window_text(ui, row.label.as_str()));
            }
            note(ui, &row.detail);
            ui.add_space(4.0);
            let list = if table.short {
                SHORT_LIST_HEIGHT
            } else {
                LIST_HEIGHT
            };
            let height = rest.map_or(list, |rest| (rest - (ui.cursor().top() - top)).max(list));
            table_contents(ui, window, row, table, None, height, outcome);
        }
    }
}

/// Radio buttons with a line under each. The arrow keys move between them.
fn radio(
    ui: &mut egui::Ui,
    row: &Row,
    options: &[RadioOption],
    selected: Option<usize>,
    outcome: &mut Outcome,
) {
    let mut chosen = None;
    let mut buttons = Vec::new();
    let group = ui.vertical(|ui| {
        for (index, option) in options.iter().enumerate() {
            let text = appearance::window_text(ui, option.title.as_str());
            let on = selected == Some(index);
            let button = ui.add_enabled(
                option.enabled && row.enabled,
                egui::RadioButton::new(on, text),
            );
            ui.ctx().accesskit_node_builder(button.id, |node| {
                node.set_position_in_set(index + 1);
                node.set_size_of_set(options.len());
                if !option.detail.is_empty() {
                    node.set_description(option.detail.as_str());
                }
            });
            if button.clicked() {
                chosen = Some(index);
            }
            ui.horizontal(|ui| {
                ui.add_space(ui.spacing().icon_width + ui.spacing().icon_spacing);
                ui.vertical(|ui| note(ui, &option.detail));
            });
            ui.add_space(4.0);
            buttons.push(button);
        }
    });
    ui.ctx().accesskit_node_builder(group.response.id, |node| {
        node.set_role(Role::RadioGroup);
        node.set_label(row.label.as_str());
    });
    if std::mem::take(&mut outcome.starts_in_radio)
        && let Some(button) = buttons.get(selected.unwrap_or_default())
    {
        button.request_focus();
    }
    if let Some(at) = buttons.iter().position(egui::Response::has_focus) {
        let id = buttons[at].id;
        ui.memory_mut(|memory| {
            let arrows = egui::EventFilter {
                vertical_arrows: true,
                ..Default::default()
            };
            memory.set_focus_lock_filter(id, arrows);
        });
        let none = egui::Modifiers::NONE;
        let (up, down) = ui.input_mut(|input| {
            (
                keys::consume(input, none, egui::Key::ArrowUp),
                keys::consume(input, none, egui::Key::ArrowDown),
            )
        });
        if up || down {
            keep_the_keyboard(ui);
        }
        let can = |index: &usize| options[*index].enabled;
        let next = if up {
            (0..at).rev().find(can)
        } else if down {
            (at + 1..options.len()).find(can)
        } else {
            None
        };
        if let Some(next) = next {
            chosen = Some(next);
            ui.memory_mut(|memory| memory.request_focus(buttons[next].id));
        }
    }
    if let Some(option) = chosen.filter(|chosen| Some(*chosen) != selected) {
        outcome.events.push(FormEvent::Choose {
            row: row.key,
            option,
        });
    }
}

/// A slider with one stop for each option, and its name beside the label.
fn scale(
    ui: &mut egui::Ui,
    row: &Row,
    stops: &[String],
    selected: usize,
    ends: &[String; 2],
    outcome: &mut Outcome,
) {
    let name = stops.get(selected).map_or("", String::as_str);
    ui.horizontal(|ui| {
        ui.label(appearance::window_text(ui, row.label.as_str()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(appearance::strong(ui, name));
        });
    });
    let mut stop = selected;
    ui.spacing_mut().slider_width = ui.available_width();
    let last = stops.len().saturating_sub(1);
    let slider = ui.add_enabled(
        row.enabled,
        egui::Slider::new(&mut stop, 0..=last)
            .step_by(1.0)
            .show_value(false),
    );
    ui.ctx().accesskit_node_builder(slider.id, |node| {
        node.set_label(row.label.as_str());
        node.set_value(name);
    });
    describe(ui, slider.id, row);
    if stop != selected {
        outcome.events.push(FormEvent::Choose {
            row: row.key,
            option: stop,
        });
    }
    ui.horizontal(|ui| {
        let end = |text: &str| egui::RichText::new(text).small().weak();
        ui.label(end(&ends[0]));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(end(&ends[1]));
        });
    });
    note(ui, &row.detail);
}

/// The title of rows that are shown on demand. True when it was pressed.
fn disclosure(ui: &mut egui::Ui, id: egui::Id, title: &str, open: bool) -> bool {
    let height = ui.spacing().interact_size.y;
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    let response = ui.interact(rect, id, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    ui.ctx()
        .accesskit_node_builder(id, |node| node.set_expanded(open));
    if response.has_focus() {
        focus_ring(ui, rect);
    }
    let (icon, text) = rect.split_left_right_at_x(rect.left() + 18.0);
    let mark = response.clone().with_new_rect(egui::Rect::from_center_size(
        icon.center(),
        egui::Vec2::splat(12.0),
    ));
    egui::collapsing_header::paint_default_icon(ui, if open { 1.0 } else { 0.0 }, &mark);
    let title = appearance::strong(ui, title);
    cell_text(ui, text.expand2(egui::vec2(7.0, 0.0)), title);
    response.clicked()
}

/// A text on a surface of its own, with a button that is a way out. True
/// when it was pressed.
fn notice(
    ui: &mut egui::Ui,
    row: &Row,
    warning: bool,
    button: Option<&str>,
    outcome: &mut Outcome,
) -> bool {
    let mut pressed = false;
    let frame = egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(12, 8));
    let shown = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let text = |ui: &mut egui::Ui| {
            ui.vertical(|ui| {
                let label = appearance::window_text(ui, row.label.as_str());
                ui.add(egui::Label::new(label).wrap());
                note(ui, &row.detail);
            });
        };
        match button {
            None => text(ui),
            Some(title) => {
                let font = egui::TextStyle::Button.resolve(ui.style());
                let words =
                    ui.painter()
                        .layout_no_wrap(title.to_owned(), font, egui::Color32::PLACEHOLDER);
                let spacing = ui.spacing();
                let taken =
                    words.size().x + 2.0 * spacing.button_padding.x + spacing.item_spacing.x;
                let width = (ui.available_width() - taken).max(0.0);
                ui.horizontal(|ui| {
                    ui.scope(|ui| {
                        ui.set_width(width);
                        text(ui);
                    });
                    let button = ui.add_enabled(row.enabled, egui::Button::new(title));
                    ui.ctx().accesskit_node_builder(button.id, |node| {
                        node.set_description(row.label.as_str());
                    });
                    outcome.buttons.push(button.id);
                    pressed = button.clicked();
                });
            }
        }
    });
    if warning {
        let rect = shown.response.rect;
        let bar = egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height()));
        ui.painter()
            .rect_filled(bar, 1.5, ui.visuals().warn_fg_color);
    }
    pressed
}

/// A label on the left, the control beside it, and the note under that.
fn labeled(ui: &mut egui::Ui, row: &Row, control: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal_top(|ui| {
        let height = crate::extract_into::control_height(ui);
        ui.allocate_ui_with_layout(
            egui::vec2(LABEL_WIDTH, height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(LABEL_WIDTH);
                let text = appearance::window_text(ui, row.label.as_str());
                ui.add(egui::Label::new(text).wrap());
            },
        );
        ui.vertical(|ui| {
            control(ui);
            note(ui, &row.detail);
        });
    });
}

/// A field whose text counts while it is typed if it is `live`. Otherwise it
/// counts when the user leaves the field or presses Return, as a settings
/// file should not get every letter. Returns the new text.
fn text_field(
    ui: &mut egui::Ui,
    window: FormWindow,
    row: &Row,
    value: &str,
    hint: &str,
    live: bool,
) -> Option<String> {
    let id = text_id(window, row.key);
    let mut text = ui
        .data(|data| data.get_temp::<String>(id))
        .unwrap_or_else(|| value.to_owned());
    let response = ui
        .add_enabled_ui(row.enabled, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut text)
                    .id(id)
                    .desired_width(CHOICE_WIDTH + 40.0)
                    .hint_text(hint),
            )
        })
        .inner;
    appearance::editor_outline(ui, &response);
    ui.ctx()
        .accesskit_node_builder(id, |node| node.set_label(row.label.as_str()));
    describe(ui, id, row);
    if live {
        // The next frame's form has this text, so nothing is kept here.
        (text != value).then_some(text)
    } else if response.has_focus() {
        ui.data_mut(|data| {
            // Only what somebody typed is kept. The value can change while
            // the field has the keyboard.
            if text == value {
                data.remove_temp::<String>(id);
            } else {
                data.insert_temp(id, text);
                let typed: &mut Vec<egui::Id> =
                    data.get_temp_mut_or_default(typed_texts_id(window));
                if !typed.contains(&id) {
                    typed.push(id);
                }
            }
        });
        None
    } else {
        let edited = ui.data_mut(|data| data.remove_temp::<String>(id)).is_some();
        (edited && response.lost_focus() && text != value).then_some(text)
    }
}

fn table_window(
    ui: &mut egui::Ui,
    window: FormWindow,
    form: &Form,
    query: &mut String,
    outcome: &mut Outcome,
) {
    let Some(row) = form.pages.first().and_then(|page| page.rows.first()) else {
        return;
    };
    let Control::Table(table) = &row.control else {
        return;
    };
    let before = query.clone();
    // In a window that chooses a row, the arrow keys work in the field.
    let list = form.accept.is_none().then(|| list_id(window, row.key));
    search_field(ui, window, form, query, list);
    ui.add_space(6.0);
    let shown = table.matching(query);
    if let Some(accept) = &form.accept {
        choose_from_search(
            ui,
            row,
            table,
            &shown,
            before != *query,
            accept.button,
            outcome,
        );
    }
    let height = ui.available_height();
    table_contents(ui, window, row, table, Some(&shown), height, outcome);
}

/// In a window that chooses a row, typing selects the first match that can
/// run, the arrow keys move from there, and Return runs it, all without
/// leaving the search field.
fn choose_from_search(
    ui: &egui::Ui,
    row: &Row,
    table: &Table,
    shown: &[usize],
    typed: bool,
    accept: u16,
    outcome: &mut Outcome,
) {
    let place = table
        .selected
        .and_then(|selected| shown.iter().position(|index| *index == selected));
    let runs = |place: &usize| table.rows[shown[*place]].enabled;
    let moved = if typed || place.is_none() {
        (0..shown.len()).find(runs)
    } else {
        place
    };
    if moved != place {
        outcome.events.push(FormEvent::Select {
            row: row.key,
            item: moved.map(|place| table.rows[shown[place]].key),
        });
        ui.ctx().request_repaint();
    }
    let chosen = moved.filter(runs);
    if !egui::Popup::is_any_open(ui.ctx())
        && ui.input_mut(|input| keys::consume(input, egui::Modifiers::NONE, egui::Key::Enter))
        && let Some(place) = chosen
    {
        outcome.events.push(FormEvent::TableButton {
            row: row.key,
            button: accept,
            item: Some(table.rows[shown[place]].key),
        });
    }
}

/// The table's own search field. Down goes to `list`. Returns the text in it
/// now, which the form of the next frame has too.
fn table_search(
    ui: &mut egui::Ui,
    window: FormWindow,
    row: &Row,
    search: &Search,
    list: egui::Id,
    outcome: &mut Outcome,
) -> String {
    let id = table_search_id(window, row.key);
    let before = outcome.typed(row.key).unwrap_or(&search.text).to_owned();
    let mut text = before.clone();
    if ui.memory(|memory| memory.has_focus(id))
        && ui.input_mut(|input| keys::consume(input, egui::Modifiers::NONE, egui::Key::ArrowDown))
    {
        ui.memory_mut(|memory| memory.request_focus(list));
    }
    let response = ui.add_enabled(
        row.enabled,
        egui::TextEdit::singleline(&mut text)
            .id(id)
            .desired_width(f32::INFINITY)
            .hint_text(&search.hint),
    );
    appearance::editor_outline(ui, &response);
    ui.ctx()
        .accesskit_node_builder(id, |node| node.set_label(search.hint.as_str()));
    if text != before {
        outcome.events.push(FormEvent::Search {
            row: row.key,
            text: text.clone(),
        });
        ui.ctx().request_repaint();
    }
    text
}

/// The search field, the filters, the list, the selected row's text and the
/// buttons, within `height`.
fn table_contents(
    ui: &mut egui::Ui,
    window: FormWindow,
    row: &Row,
    table: &Table,
    shown: Option<&[usize]>,
    height: f32,
    outcome: &mut Outcome,
) {
    let top = ui.cursor().top();
    let list = list_id(window, row.key);
    let query = table.search.as_ref().map(|search| {
        let text = table_search(ui, window, row, search, list, outcome);
        ui.add_space(4.0);
        text
    });
    if !table.filters.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                node.set_role(Role::RadioGroup);
                node.set_label("Show");
            });
            for (filter, title) in table.filters.iter().enumerate() {
                let view = ui.selectable_label(table.filter == filter, title);
                outcome.buttons.push(view.id);
                if view.clicked() {
                    outcome.events.push(FormEvent::Filter {
                        row: row.key,
                        filter,
                    });
                }
            }
        });
        ui.add_space(4.0);
    }
    let gap = ui.spacing().item_spacing.y;
    let mut below = 0.0;
    if !table.buttons.is_empty() {
        below += crate::extract_into::control_height(ui) + gap + 6.0;
    }
    let detail = if window == FormWindow::NewArchive {
        SHORT_DETAIL_HEIGHT
    } else {
        DETAIL_HEIGHT
    };
    if table.shows_detail {
        below += detail + gap + 6.0;
    }
    let all: Vec<usize>;
    let shown = match shown {
        Some(shown) => shown,
        None => {
            all = table.matching(query.as_deref().unwrap_or_default());
            &all
        }
    };
    let room = (height - (ui.cursor().top() - top) - below).max(80.0);
    table_list(ui, window, row, table, shown, room, outcome);
    if table.shows_detail {
        ui.add_space(6.0);
        detail_field(ui, window, row, table, detail);
    }
    if !table.buttons.is_empty() {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for button in &table.buttons {
                let shown = ui.add_enabled(button.enabled, egui::Button::new(&button.title));
                outcome.buttons.push(shown.id);
                if shown.clicked() {
                    outcome.events.push(FormEvent::TableButton {
                        row: row.key,
                        button: button.key,
                        item: table.selection().map(|row| row.key),
                    });
                }
            }
        });
    }
}

/// While this is set, a report shows its last lines first, for a capture of
/// them.
#[cfg(feature = "native-capture")]
pub(crate) fn show_detail_end(context: &egui::Context, end: bool) {
    context.data_mut(|data| data.insert_temp(egui::Id::unique("form-detail-end"), end));
}

/// The selected row's report, which can be selected and copied.
fn detail_field(ui: &mut egui::Ui, window: FormWindow, row: &Row, table: &Table, height: f32) {
    let selection = table.selection();
    let detail = selection.map_or("", |row| row.detail.as_str());
    egui::Frame::new()
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.set_height(height - 10.0);
            let area = egui::ScrollArea::vertical();
            #[cfg(feature = "native-capture")]
            let area = area.stick_to_bottom(
                ui.data(|data| data.get_temp(egui::Id::unique("form-detail-end")))
                    .unwrap_or(false),
            );
            area
                // Another row starts at the top of its text.
                .id_salt(("form-detail", window, row.key, selection.map(|row| row.key)))
                .auto_shrink([false, false])
                .show_contrasted(ui, |ui| {
                    let mut text = detail;
                    let response = ui.add(
                        egui::TextEdit::multiline(&mut text)
                            .id(egui::Id::unique(("form-detail-text", window, row.key)))
                            .frame(egui::Frame::NONE)
                            .desired_width(f32::INFINITY)
                            .hint_text("Select a row to see its details."),
                    );
                    ui.ctx().accesskit_node_builder(response.id, |node| {
                        node.set_label("Details");
                        // The text can be read and copied, not changed.
                        node.clear_disabled();
                        node.set_read_only();
                    });
                });
        });
}

fn table_list(
    ui: &mut egui::Ui,
    window: FormWindow,
    row: &Row,
    table: &Table,
    shown: &[usize],
    height: f32,
    outcome: &mut Outcome,
) {
    let id = list_id(window, row.key);
    let width = ui.available_width();
    let line = ui.text_style_height(&egui::TextStyle::Body) + 8.0;
    let titled = table.columns.iter().any(|column| !column.title.is_empty());
    let (outer, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let list = ui.interact(outer, id, egui::Sense::click());
    ui.painter().rect(
        outer,
        4,
        ui.visuals().extreme_bg_color,
        if list.has_focus() {
            egui::Stroke::new(2.0, ui.visuals().selection.bg_fill)
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke
        },
        egui::StrokeKind::Inside,
    );
    let columns = table.columns.len().max(1);
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_role(Role::ListBox);
        node.set_label(row.label.as_str());
        node.set_size_of_set(shown.len());
        node.add_action(Action::Focus);
    });
    describe(ui, id, row);
    let place = table
        .selected
        .and_then(|selected| shown.iter().position(|index| *index == selected));
    let moved = list_keys(ui, id, place, shown.len(), (height / line) as usize);
    if list.has_focus() && table.checkable {
        let toggle =
            ui.input_mut(|input| keys::consume(input, egui::Modifiers::NONE, egui::Key::Space));
        if toggle && let Some(selected) = table.selection() {
            outcome.events.push(FormEvent::Check {
                row: row.key,
                item: selected.key,
                on: !selected.checked,
            });
        }
    }
    if list.has_focus()
        && let Some(delete) = table.delete
        && table
            .buttons
            .iter()
            .any(|it| it.key == delete && it.enabled)
        && ui.input_mut(|input| keys::consume(input, egui::Modifiers::NONE, egui::Key::Delete))
    {
        outcome.events.push(FormEvent::TableButton {
            row: row.key,
            button: delete,
            item: table.selection().map(|row| row.key),
        });
    }
    let mut chosen = moved;
    let mut inner = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("form-list-contents", window, row.key))
            // The rows leave room for the ring of the focused list.
            .max_rect(outer.shrink(2.0))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    let ui = &mut inner;
    ui.spacing_mut().item_spacing.y = 0.0;
    let bar = ui.spacing().scroll.allocated_width();
    let cells = |rect: egui::Rect| -> Vec<egui::Rect> {
        let mut left = rect.left();
        let room = rect.width() - bar;
        (0..columns)
            .map(|index| {
                let share = table
                    .columns
                    .get(index)
                    .map_or(100.0, |column| f32::from(column.width));
                let cell = egui::Rect::from_min_size(
                    egui::pos2(left, rect.top()),
                    egui::vec2(room * share / 100.0, rect.height()),
                );
                left = cell.right();
                cell
            })
            .collect()
    };
    if titled {
        let (header, _) =
            ui.allocate_exact_size(egui::vec2(width - 4.0, line), egui::Sense::hover());
        for (index, mut cell) in cells(header).into_iter().enumerate() {
            if table.sortable && column_title(ui, id, table, index, &mut cell) {
                outcome.events.push(FormEvent::Sort {
                    row: row.key,
                    order: table.order_after_click(index),
                });
                ui.ctx().request_repaint();
            }
            let title = table.columns.get(index).map_or("", |column| &column.title);
            let text = appearance::strong(ui, egui::RichText::new(title).small());
            cell_text(ui, cell, text);
        }
        if table.sortable {
            announce_order(ui, id, table);
        }
        ui.painter().hline(
            header.x_range(),
            header.bottom(),
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
    }
    if shown.is_empty() {
        ui.add_space(12.0);
        ui.vertical_centered(|ui| ui.weak(&table.empty));
        return;
    }
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(("form-list-rows", window, row.key))
        .auto_shrink([false, false]);
    // Keep the row the arrow keys chose on screen, also in a new order.
    let reveal = ui.data_mut(|data| {
        let last = data.get_temp::<(Option<u32>, Option<Order>)>(id.with("selected"));
        let now = (table.selection().map(|row| row.key), table.order);
        data.insert_temp(id.with("selected"), now);
        (last != Some(now)).then_some(place).flatten()
    });
    if let Some(place) = reveal {
        let offset = ui.data(|data| data.get_temp::<f32>(id.with("offset")));
        let offset = offset.unwrap_or(0.0);
        let room = ui.available_height();
        let top = place as f32 * line;
        if top < offset {
            scroll = scroll.vertical_scroll_offset(top);
        } else if top + line > offset + room {
            scroll = scroll.vertical_scroll_offset(top + line - room);
        }
    }
    let output = scroll.show_rows_contrasted(ui, line, shown.len(), |ui, rows| {
        for place in rows {
            let item = &table.rows[shown[place]];
            let (rect, _) = ui
                .allocate_exact_size(egui::vec2(ui.available_width(), line), egui::Sense::hover());
            // The list is one Tab stop, so a row only takes clicks.
            let response = ui.interact(rect, id.with(item.key), egui::Sense::CLICK);
            let selected = table.selected == Some(shown[place]);
            let colors = ui.visuals();
            let text = if selected {
                colors.selection.stroke.color
            } else if item.enabled {
                colors.text_color()
            } else {
                colors.weak_text_color()
            };
            if selected {
                ui.painter().rect_filled(rect, 3, colors.selection.bg_fill);
            } else if response.hovered() {
                let fill = colors.widgets.hovered.weak_bg_fill;
                ui.painter().rect_filled(rect, 3, fill);
            }
            let mut first = rect;
            if table.checkable {
                let (check, rest) = rect.split_left_right_at_x(rect.left() + 26.0);
                first = rest;
                let area = egui::Rect::from_center_size(check.center(), egui::vec2(16.0, 16.0));
                // Not a control of its own: the row says whether it is on,
                // and Space changes it.
                let mark = ui.interact(area, id.with((item.key, "check")), egui::Sense::CLICK);
                ui.ctx()
                    .accesskit_node_builder(mark.id, |node| node.set_hidden());
                paint_check(ui, &mark, item.checked);
                if mark.clicked() {
                    outcome.events.push(FormEvent::Check {
                        row: row.key,
                        item: item.key,
                        on: !item.checked,
                    });
                }
            }
            for (cell, value) in cells(first).into_iter().zip(&item.cells) {
                cell_text(ui, cell, egui::RichText::new(value).color(text));
            }
            let name = item
                .cells
                .iter()
                .filter(|cell| !cell.is_empty())
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::ListBoxOption, item.enabled, &name)
            });
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_selected(selected);
                node.set_position_in_set(place + 1);
                if table.checkable {
                    node.set_toggled(item.checked.into());
                }
                node.add_action(Action::Click);
                node.add_action(Action::Focus);
            });
            if selected {
                let active = response.id.accesskit_id();
                ui.ctx()
                    .accesskit_node_builder(id, |node| node.set_active_descendant(active));
            }
            let reader = crate::focus_requested(ui, response.id);
            if response.clicked() || reader {
                chosen = Some(place);
                ui.memory_mut(|memory| memory.request_focus(id));
            }
            if response.double_clicked()
                && let Some(button) = table
                    .buttons
                    .first()
                    .filter(|_| window == FormWindow::Commands)
            {
                outcome.events.push(FormEvent::TableButton {
                    row: row.key,
                    button: button.key,
                    item: Some(item.key),
                });
            }
        }
    });
    ui.data_mut(|data| data.insert_temp(id.with("offset"), output.state.clamped_offset().y));
    if let Some(place) = chosen.filter(|chosen| Some(*chosen) != place) {
        outcome.events.push(FormEvent::Select {
            row: row.key,
            item: Some(table.rows[shown[place]].key),
        });
        ui.ctx().request_repaint();
    }
}

/// The title of a column that sorts the rows: a button like the headings of
/// GTK and Qt lists, which Tab reaches. An arrow marks the order and leaves
/// `cell` the room for the title. True when the user pressed it.
fn column_title(
    ui: &egui::Ui,
    list: egui::Id,
    table: &Table,
    index: usize,
    cell: &mut egui::Rect,
) -> bool {
    let id = list.with(("column", index));
    let response = ui.interact(*cell, id, egui::Sense::click());
    let title = table.columns.get(index).map_or("", |column| &column.title);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ColumnHeader, true, title));
    let order = table.order.filter(|order| order.column == index);
    ui.ctx().accesskit_node_builder(id, |node| {
        node.add_action(Action::Click);
        node.add_action(Action::Focus);
        if let Some(order) = order {
            node.set_sort_direction(if order.descending {
                SortDirection::Descending
            } else {
                SortDirection::Ascending
            });
        }
    });
    if response.hovered() {
        let fill = ui.visuals().widgets.hovered.weak_bg_fill;
        ui.painter().rect_filled(*cell, 3, fill);
    }
    if response.has_focus() {
        focus_ring(ui, cell.shrink(2.0));
    }
    if let Some(order) = order {
        let room = cell.shrink2(egui::vec2(7.0, 0.0));
        let room = crate::paint_sort_mark(ui, room, order.descending);
        cell.max.x = room.max.x + 7.0;
    }
    response.clicked()
}

/// Let a screen reader say a new order. The rows move, but the control with
/// the keyboard stays the same.
fn announce_order(ui: &egui::Ui, list: egui::Id, table: &Table) {
    let id = list.with("order");
    ui.interact(
        egui::Rect::from_min_size(ui.min_rect().min, egui::Vec2::ZERO),
        id,
        egui::Sense::hover(),
    );
    ui.ctx()
        .accesskit_node_builder(id, |node| match table.order_name() {
            Some(name) => {
                node.set_role(Role::Status);
                node.set_live(Live::Polite);
                node.set_label(name);
            }
            None => node.set_hidden(),
        });
}

/// A check box as egui's own looks.
fn paint_check(ui: &egui::Ui, response: &egui::Response, on: bool) {
    let visuals = ui.style().interact(response);
    let area = response.rect.shrink(1.0);
    ui.painter().rect(
        area,
        visuals.corner_radius,
        visuals.bg_fill,
        visuals.bg_stroke,
        egui::StrokeKind::Inside,
    );
    if on {
        let mark = area.shrink(3.0);
        ui.painter().line(
            vec![
                egui::pos2(mark.left(), mark.center().y),
                egui::pos2(mark.center().x, mark.bottom()),
                egui::pos2(mark.right(), mark.top()),
            ],
            visuals.fg_stroke,
        );
    }
}

/// One line of text, cut at the end of its cell.
fn cell_text(ui: &mut egui::Ui, cell: egui::Rect, text: egui::RichText) {
    let mut ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(cell.shrink2(egui::vec2(7.0, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let label = ui.add(egui::Label::new(text).selectable(false).truncate());
    // The row has the text of its cells as its name.
    ui.ctx()
        .accesskit_node_builder(label.id, |node| node.set_hidden());
}

/// The place in a list of `count` rows the keyboard moves to. In a window
/// with a search field that chooses, the arrow keys work from there too.
fn list_keys(
    ui: &egui::Ui,
    id: egui::Id,
    place: Option<usize>,
    count: usize,
    page: usize,
) -> Option<usize> {
    let focused = ui.memory(|memory| memory.focused());
    let search = focused == Some(egui::Id::unique(("form-search", FormWindow::Commands)));
    if count == 0 || !(focused == Some(id) || search && is_commands(ui)) {
        return None;
    }
    if focused == Some(id) {
        // Up and Down move in the list, not to the next control.
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    vertical_arrows: true,
                    ..Default::default()
                },
            );
        });
    }
    let last = count - 1;
    let none = egui::Modifiers::NONE;
    let target = ui.input_mut(|input| {
        let mut target = None;
        for (key, next) in [
            (egui::Key::ArrowDown, place.map_or(0, |place| place + 1)),
            (
                egui::Key::ArrowUp,
                place.map_or(0, |place| place.saturating_sub(1)),
            ),
            (egui::Key::PageDown, place.unwrap_or(0) + page.max(1)),
            (
                egui::Key::PageUp,
                place.unwrap_or(0).saturating_sub(page.max(1)),
            ),
        ] {
            if keys::consume(input, none, key) {
                target = Some(next.min(last));
            }
        }
        // Home and End belong to the text while the search field has focus.
        if !search {
            for (key, next) in [(egui::Key::Home, 0), (egui::Key::End, last)] {
                if keys::consume(input, none, key) {
                    target = Some(next);
                }
            }
        }
        target
    });
    if target.is_some() {
        keep_the_keyboard(ui);
    }
    target
}

/// An arrow key was used here. In the first frame after a control got the
/// keyboard egui would go on to another one as well.
fn keep_the_keyboard(ui: &egui::Ui) {
    ui.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
}

fn is_commands(ui: &egui::Ui) -> bool {
    ui.ctx().viewport_id() == viewport(ui.ctx().parent_viewport_id(), FormWindow::Commands)
        || ui.ctx().embed_viewports()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With a button beside it the note took all the height that was left,
    /// and the rows after it were out of sight.
    #[test]
    fn a_note_is_as_tall_as_its_text_with_a_button_and_without_one() {
        let row = Row {
            key: 1,
            label: "ZIP cannot hide names. 7z and RAR can.".into(),
            enabled: true,
            ..Row::heading("")
        };
        let height = |button: Option<&str>| {
            let context = egui::Context::default();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            };
            let mut height = 0.0;
            let mut output = context.run_ui(input, |ui| {
                let top = ui.cursor().top();
                notice(ui, &row, false, button, &mut Outcome::default());
                height = ui.cursor().top() - top;
            });
            output.textures_delta.clear();
            height
        };
        let plain = height(None);
        assert!(plain > 10.0);
        assert!(height(Some("Use 7z")) < plain + 20.0);
    }
}
