//! Document-modal destination and extraction options built with AppKit controls.

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadOnly, msg_send, sel};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSButton, NSButtonCell, NSColor,
    NSControlStateValueOn, NSFont, NSLineBreakMode, NSPanel, NSPopUpButton, NSTextField, NSView,
    NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSSize, NSString};

use super::ShellTarget;
use super::filename_review::{
    beside, button, check_state, checkbox, label, popup, rect, set_label, set_options,
};
use crate::{Command, ExtractionForm, ExtractionFormAction as Action};

const WIDTH: f64 = 516.0;
const HEIGHT: f64 = 398.0;
const LIMITS_HEIGHT: f64 = 62.0;
const POLICY_HEIGHT: f64 = 28.0;
const NOTE_Y: f64 = 53.0;
const MIN_NOTE_HEIGHT: f64 = 42.0;
const DEFAULT_NOTE_HEIGHT: f64 = 58.0;
const INSET: f64 = 20.0;
const BODY: f64 = WIDTH - 2.0 * INSET;
const VALUE_X: f64 = 145.0;
const VALUE_WIDTH: f64 = WIDTH - VALUE_X - INSET;
const LABEL_WIDTH: f64 = 120.0;
const POPUP_HEIGHT: f64 = 26.0;

const SCOPE: isize = 0;
const PLACEMENT: isize = 1;
const FIRST_POLICY: isize = 2;
const FILTER_CHOICE: isize = 5;
const CHOOSE: isize = 0;
const FLATTEN: isize = 1;
const SKIP_EMPTY: isize = 2;
const LIMITS: isize = 3;
const CONTINUE: isize = 4;
const CANCEL: isize = 5;
const OPTIONS: isize = 6;
const SHOW_ALL: isize = 7;
const EDIT_FILTER: isize = 8;
const REMOVE_FILTER: isize = 9;
const EDIT_AFTER: isize = 10;
const REVEAL_AFTER: isize = 11;
const NOTIFY_AFTER: isize = 12;
const PROGRAMS_AFTER: isize = 13;
const KEEP_DOWNLOAD_MARK: isize = 14;

pub(super) struct ExtractionSheet {
    panel: Retained<NSPanel>,
    serial: Cell<Option<u64>>,
    visible_policies: Cell<usize>,
    expanded: Cell<bool>,
    destination: Vec<Retained<NSView>>,
    filter_labels: [Retained<NSTextField>; 3],
    filter_choice: Retained<NSPopUpButton>,
    include: Retained<NSTextField>,
    exclude: Retained<NSTextField>,
    edit_filter: Retained<NSButton>,
    remove_filter: Retained<NSButton>,
    edit_after: Retained<NSButton>,
    reveal: Retained<NSButton>,
    notify: Retained<NSButton>,
    programs: Retained<NSButton>,
    options: Retained<NSButton>,
    show_all: Retained<NSButton>,
    scope_label: Retained<NSTextField>,
    title: Retained<NSTextField>,
    scope: Retained<NSPopUpButton>,
    parent: Retained<NSTextField>,
    placement: Retained<NSPopUpButton>,
    folder_name: Retained<NSTextField>,
    flatten: Retained<NSButton>,
    skip_empty: Retained<NSButton>,
    keep_download_mark: Retained<NSButton>,
    policies: [(Retained<NSTextField>, Retained<NSPopUpButton>); 3],
    note: Retained<NSTextField>,
    limits_toggle: Retained<NSButton>,
    limits: Retained<NSTextField>,
    accept: Retained<NSButton>,
}

impl ExtractionSheet {
    pub(super) fn new(target: &ShellTarget) -> Self {
        let mtm = target.mtm();
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            rect(0.0, 0.0, WIDTH, HEIGHT),
            NSWindowStyleMask::Titled | NSWindowStyleMask::DocModalWindow,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: The shell retains the panel until the modal session ends.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setTitle(&NSString::from_str("Extract"));
        let content = panel.contentView().expect("a sheet has a content view");
        let title = label(&content, mtm, "", rect(INSET, 354.0, BODY, 24.0));
        title.setFont(Some(&NSFont::boldSystemFontOfSize(17.0)));

        let row = |y, height| beside(INSET, LABEL_WIDTH, y, height);
        label(&content, mtm, "Where", row(322.0, 26.0));
        let parent = label(
            &content,
            mtm,
            "",
            beside(VALUE_X, VALUE_WIDTH - 92.0, 322.0, 26.0),
        );
        if let Some(cell) = parent.cell() {
            cell.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        }
        let choose = button(
            &content,
            target,
            "Choose…",
            rect(WIDTH - 108.0, 322.0, 88.0, 26.0),
            sel!(runExtractionFormButton:),
        );
        choose.setTag(CHOOSE);
        label(&content, mtm, "Placement", row(291.0, POPUP_HEIGHT));
        let placement = extraction_popup(&content, target, PLACEMENT, 291.0, "Placement");
        label(&content, mtm, "Folder name", row(260.0, 24.0));
        let text_field = |y, name: &str, hint: &str| {
            let field = NSTextField::initWithFrame(
                NSTextField::alloc(mtm),
                rect(VALUE_X, y, VALUE_WIDTH, 24.0),
            );
            field.setUsesSingleLineMode(true);
            field.setMaximumNumberOfLines(1);
            field.setPlaceholderString(Some(&NSString::from_str(hint)));
            if let Some(cell) = field.cell() {
                cell.setWraps(false);
                cell.setScrollable(true);
            }
            // SAFETY: The shell retains its delegate while the panel exists.
            unsafe { field.setDelegate(Some(ProtocolObject::from_ref(target))) };
            accessibility_label(&field, name);
            content.addSubview(&field);
            field
        };
        let folder_name = text_field(260.0, "Folder name", "Folder name");
        // The three filter rows replace the destination controls in this
        // same sheet. Keep the title, summary and default buttons in place.
        let title_view: &NSView = &title;
        let destination = content
            .subviews()
            .into_iter()
            .filter(|view| !std::ptr::eq(&**view, title_view))
            .collect();
        let filter_labels = [
            label(&content, mtm, "Saved filter", row(322.0, POPUP_HEIGHT)),
            label(&content, mtm, "Include", row(291.0, 24.0)),
            label(&content, mtm, "Exclude", row(260.0, 24.0)),
        ];
        let filter_choice =
            extraction_popup(&content, target, FILTER_CHOICE, 322.0, "Saved filter");
        let include = text_field(291.0, "Include", "*.png");
        let exclude = text_field(260.0, "Exclude", "First light.png");
        let reveal = option_checkbox(
            &content,
            target,
            "Show the extracted files in Finder",
            REVEAL_AFTER,
            322.0,
        );
        let notify = option_checkbox(&content, target, "Show a notification", NOTIFY_AFTER, 291.0);
        let programs = option_checkbox(
            &content,
            target,
            "Run approved programs from the preset",
            PROGRAMS_AFTER,
            260.0,
        );
        let scope_label = label(&content, mtm, "Scope", row(227.0, POPUP_HEIGHT));
        let scope = extraction_popup(&content, target, SCOPE, 227.0, "Scope");
        let flatten = option_checkbox(
            &content,
            target,
            "Leave out the archive’s folders",
            FLATTEN,
            199.0,
        );
        let skip_empty = option_checkbox(
            &content,
            target,
            "Leave out empty folders",
            SKIP_EMPTY,
            174.0,
        );
        skip_empty.setFrame(rect(INSET, 174.0, 226.0, 23.0));
        let keep_download_mark = option_checkbox(
            &content,
            target,
            "Keep the download mark",
            KEEP_DOWNLOAD_MARK,
            174.0,
        );
        keep_download_mark.setFrame(rect(258.0, 174.0, 238.0, 23.0));
        let policies = std::array::from_fn(|slot| {
            let y = if slot == 1 { 117.0 } else { 145.0 };
            (
                label(&content, mtm, "", row(y, POPUP_HEIGHT)),
                extraction_popup(&content, target, FIRST_POLICY + slot as isize, y, ""),
            )
        });
        let note = NSTextField::wrappingLabelWithString(&NSString::from_str(""), mtm);
        note.setFrame(rect(INSET, NOTE_Y, BODY, DEFAULT_NOTE_HEIGHT));
        note.setPreferredMaxLayoutWidth(BODY);
        note.setTextColor(Some(&NSColor::secondaryLabelColor()));
        note.setFont(Some(&NSFont::systemFontOfSize(
            NSFont::smallSystemFontSize(),
        )));
        content.addSubview(&note);

        // Fields follow the top edge when the limits disclosure grows the sheet.
        for view in &content.subviews() {
            view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinYMargin);
        }
        note.setAutoresizingMask(NSAutoresizingMaskOptions::empty());
        let limits = NSTextField::wrappingLabelWithString(&NSString::from_str(""), mtm);
        limits.setFrame(rect(INSET, 73.0, BODY, 56.0));
        limits.setFont(Some(&NSFont::systemFontOfSize(
            NSFont::smallSystemFontSize(),
        )));
        limits.setTextColor(Some(&NSColor::secondaryLabelColor()));
        limits.setHidden(true);
        content.addSubview(&limits);
        let limits_toggle =
            option_checkbox(&content, target, "Show Extraction Limits", LIMITS, 47.0);
        limits_toggle.setFrame(rect(INSET, 47.0, 204.0, 23.0));
        let edit_filter = button(
            &content,
            target,
            "Filters…",
            rect(234.0, 44.0, 126.0, 28.0),
            sel!(runExtractionFormButton:),
        );
        edit_filter.setTag(EDIT_FILTER);
        let remove_filter = button(
            &content,
            target,
            "Remove Filter",
            rect(366.0, 44.0, 130.0, 28.0),
            sel!(runExtractionFormButton:),
        );
        remove_filter.setTag(REMOVE_FILTER);
        let edit_after = button(
            &content,
            target,
            "After Extraction…",
            rect(344.0, 44.0, 152.0, 28.0),
            sel!(runExtractionFormButton:),
        );
        edit_after.setTag(EDIT_AFTER);
        let options = button(
            &content,
            target,
            "More Options",
            rect(INSET, 14.0, 146.0, 28.0),
            sel!(runExtractionFormButton:),
        );
        options.setTag(OPTIONS);
        let show_all = button(
            &content,
            target,
            "Show All…",
            rect(174.0, 14.0, 105.0, 28.0),
            sel!(runExtractionFormButton:),
        );
        show_all.setTag(SHOW_ALL);
        let cancel = button(
            &content,
            target,
            "Cancel",
            rect(WIDTH - 211.0, 14.0, 86.0, 28.0),
            sel!(runExtractionFormButton:),
        );
        cancel.setTag(CANCEL);
        cancel.setKeyEquivalent(&NSString::from_str("\u{1b}"));
        let accept = button(
            &content,
            target,
            "Continue…",
            rect(WIDTH - 117.0, 14.0, 97.0, 28.0),
            sel!(runExtractionFormButton:),
        );
        accept.setTag(CONTINUE);
        accept.setKeyEquivalent(&NSString::from_str("\r"));
        let cell = accept
            .cell()
            .and_then(|cell| cell.downcast::<NSButtonCell>().ok());
        panel.setDefaultButtonCell(cell.as_deref());
        panel.setInitialFirstResponder(Some(&placement));
        panel.recalculateKeyViewLoop();

        Self {
            panel,
            serial: Cell::new(None),
            visible_policies: Cell::new(0),
            expanded: Cell::new(false),
            destination,
            filter_labels,
            filter_choice,
            include,
            exclude,
            edit_filter,
            remove_filter,
            edit_after,
            reveal,
            notify,
            programs,
            options,
            show_all,
            scope_label,
            title,
            scope,
            parent,
            placement,
            folder_name,
            flatten,
            skip_empty,
            keep_download_mark,
            policies,
            note,
            limits_toggle,
            limits,
            accept,
        }
    }

    pub(super) fn update(&self, parent: &NSWindow, form: ExtractionForm<'_>) {
        if self.serial.get() != Some(form.serial) {
            self.dismiss();
            self.serial.set(Some(form.serial));
        }
        let filtering = form.filter.is_some();
        let choosing_after = form.after.is_some();
        let editing = filtering || choosing_after;
        let was_after = !self.reveal.isHidden();
        let switching = self.filter_choice.isHidden() == filtering || was_after != choosing_after;
        if switching {
            self.panel.makeFirstResponder(None);
        }
        let expanded = form.expanded && !editing;
        self.expanded.set(expanded);
        for field in &self.destination {
            field.setHidden(editing);
        }
        for label in &self.filter_labels {
            label.setHidden(!filtering);
        }
        self.filter_choice.setHidden(!filtering);
        self.include.setHidden(!filtering);
        self.exclude.setHidden(!filtering);
        self.reveal.setHidden(!choosing_after);
        self.notify.setHidden(!choosing_after);
        self.programs.setHidden(
            form.after
                .as_ref()
                .is_none_or(|after| after.programs.is_none()),
        );
        if let Some(after) = &form.after {
            self.reveal.setState(check_state(after.reveal));
            self.notify.setState(check_state(after.notify));
            self.programs
                .setState(check_state(after.programs == Some(true)));
        }
        self.options.setHidden(editing);
        self.show_all.setHidden(editing);
        self.edit_filter
            .setHidden(editing || !form.can_filter || !(expanded || form.filter_active));
        self.remove_filter.setHidden(editing || !form.filter_active);
        self.edit_after
            .setHidden(!(expanded && form.can_choose_after));
        // Keep a full-size native checkbox and three buttons on one row.
        // The short sheet retains the filter controls only.
        if expanded && form.can_choose_after {
            self.limits_toggle.setTitle(&NSString::from_str("Limits"));
            self.limits_toggle.setFrame(rect(INSET, 47.0, 70.0, 23.0));
            self.edit_filter.setFrame(rect(92.0, 44.0, 120.0, 28.0));
            self.remove_filter.setFrame(rect(216.0, 44.0, 124.0, 28.0));
        } else {
            self.limits_toggle
                .setTitle(&NSString::from_str("Show Extraction Limits"));
            self.limits_toggle.setFrame(rect(INSET, 47.0, 204.0, 23.0));
            self.edit_filter.setFrame(rect(234.0, 44.0, 126.0, 28.0));
            self.remove_filter.setFrame(rect(366.0, 44.0, 130.0, 28.0));
        }
        self.edit_filter
            .setTitle(&NSString::from_str(if form.filter_active {
                "Edit Filters…"
            } else {
                "Filters…"
            }));
        if let Some(filter) = &form.filter {
            set_options(&self.filter_choice, filter.names, filter.selected);
            for (field, text) in [
                (&self.include, filter.include),
                (&self.exclude, filter.exclude),
            ] {
                field.setEnabled(filter.selected == 0);
                if field.currentEditor().is_none() {
                    set_label(field, if filter.selected == 0 { text } else { "" });
                }
            }
        }
        self.options.setTitle(&NSString::from_str(if form.expanded {
            "Fewer Options"
        } else {
            "More Options"
        }));
        // A preset starts with the entire archive, even with highlighted
        // rows. Let the user narrow it before leaving the short sheet.
        let show_scope = expanded || (!editing && form.selected != 0);
        self.scope_label.setHidden(!show_scope);
        self.scope.setHidden(!show_scope);
        self.flatten.setHidden(!expanded);
        self.skip_empty.setHidden(!expanded);
        self.keep_download_mark.setHidden(!expanded);
        self.limits_toggle.setHidden(!expanded);
        let show_limits = expanded && form.show_limits;
        self.limits_toggle.setState(check_state(show_limits));
        self.limits.setHidden(!show_limits);
        set_label(
            &self.title,
            if !editing {
                form.title
            } else if choosing_after {
                "After Extraction"
            } else if form.all {
                "Filter Archive"
            } else {
                "Filter Selected Files"
            },
        );
        let scopes = [
            format!("Selected ({})", form.selected),
            format!("All Entries ({})", form.total),
        ];
        set_options(&self.scope, &scopes, usize::from(form.all));
        if let Some(selected) = self.scope.itemAtIndex(0) {
            selected.setEnabled(form.selected != 0);
        }
        if self.parent.stringValue().to_string() != form.parent {
            let path = NSString::from_str(form.parent);
            self.parent.setStringValue(&path);
            self.parent.setToolTip(Some(&path));
        }
        let placements = [
            format!("Directly in “{}”", form.parent_name),
            "In a New Folder".into(),
        ];
        set_options(&self.placement, &placements, usize::from(form.new_folder));
        self.folder_name.setEnabled(form.new_folder);
        if self.folder_name.currentEditor().is_none() {
            set_label(&self.folder_name, form.folder_name);
        }
        self.flatten.setState(check_state(form.flatten));
        self.skip_empty
            .setState(check_state(form.skip_empty_folders));
        self.skip_empty.setEnabled(!form.flatten);
        self.keep_download_mark
            .setState(check_state(form.keep_download_mark));
        for (slot, (label, popup)) in self.policies.iter().enumerate() {
            let policy = form.policies.iter().find(|policy| policy.slot == slot);
            label.setHidden(!expanded || policy.is_none());
            popup.setHidden(!expanded || policy.is_none());
            if let Some(policy) = policy {
                set_label(label, policy.title);
                accessibility_label(popup, policy.title);
                set_options(popup, policy.choices, policy.selected);
            }
        }
        let folder_error = form.folder_error.filter(|_| !editing);
        let note_color = if folder_error.is_some() {
            NSColor::systemRedColor()
        } else {
            NSColor::secondaryLabelColor()
        };
        self.note.setTextColor(Some(&note_color));
        set_label(&self.note, folder_error.unwrap_or(form.note));
        set_label(&self.limits, form.limits);
        self.visible_policies.set(form.policies.len());
        self.resize();
        self.accept.setTitle(&NSString::from_str(if editing {
            "Apply"
        } else {
            form.action
        }));
        if switching && self.panel.sheetParent().is_some() {
            self.panel.recalculateKeyViewLoop();
            if choosing_after {
                self.panel.makeFirstResponder(Some(&self.reveal));
            } else if filtering && self.include.isEnabled() {
                self.panel.makeFirstResponder(Some(&self.include));
            } else if filtering {
                self.panel.makeFirstResponder(Some(&self.filter_choice));
            } else if !self.edit_after.isHidden() && was_after {
                self.panel.makeFirstResponder(Some(&self.edit_after));
            } else {
                self.panel.makeFirstResponder(Some(&self.edit_filter));
            }
        }
        self.accept.setEnabled(form.can_continue);
        self.show_all.setEnabled(form.can_continue);
        if self.panel.sheetParent().is_none() && parent.attachedSheet().is_none() {
            // AppKit applies the initial first responder only the first time a
            // window appears. Start from it on every later use too.
            if self.placement.canBecomeKeyView() {
                self.panel.makeFirstResponder(Some(&self.placement));
            }
            parent.beginSheet_completionHandler(&self.panel, None);
        }
    }

    pub(super) fn dismiss(&self) {
        self.serial.set(None);
        if let Some(parent) = self.panel.sheetParent() {
            // The panel is used again. A field editor that stayed open would
            // keep the old folder name in the next form.
            self.panel.makeFirstResponder(None);
            parent.endSheet(&self.panel);
            self.panel.orderOut(None);
        }
        self.show_limits(false);
    }

    pub(super) fn is_key(&self) -> bool {
        self.panel.isKeyWindow()
    }

    pub(super) fn cancel_command(&self) -> Option<Command> {
        self.command(Action::Cancel)
    }

    pub(super) fn is_visible(&self) -> bool {
        self.panel.sheetParent().is_some() && self.panel.isVisible()
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn window_numbers(&self) -> Option<(isize, isize)> {
        if !self.panel.isVisible() {
            return None;
        }
        let parent = self.panel.sheetParent()?;
        Some((self.panel.windowNumber(), parent.windowNumber()))
    }

    /// The text in the folder name field, or in its editor while it has one.
    #[cfg(feature = "native-capture")]
    pub(super) fn shown_folder_name(&self) -> String {
        self.folder_name
            .currentEditor()
            .map_or_else(|| self.folder_name.stringValue(), |editor| editor.string())
            .to_string()
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn capture_continue(&self, window_number: isize) -> bool {
        if !self.is_visible()
            || self.panel.windowNumber() != window_number
            || !self.accept.isEnabled()
        {
            return false;
        }
        // SAFETY: The installed action accepts the NSButton sender from AppKit.
        unsafe { self.accept.performClick(None) };
        true
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn owns(&self, window: &NSWindow) -> bool {
        std::ptr::eq(&**self.panel, window)
    }

    fn command(&self, action: Action) -> Option<Command> {
        self.serial
            .get()
            .map(|serial| Command::ExtractionForm { serial, action })
    }

    pub(super) fn changed_popup(&self, sender: &NSPopUpButton) -> Option<Command> {
        let choice = usize::try_from(sender.indexOfSelectedItem()).ok()?;
        self.command(match sender.tag() {
            SCOPE => Action::ScopeAll(choice != 0),
            PLACEMENT => Action::NewFolder(choice != 0),
            FILTER_CHOICE => Action::FilterChoice(choice),
            slot => Action::ConflictChoice {
                slot: usize::try_from(slot - FIRST_POLICY).ok()?,
                choice,
            },
        })
    }

    pub(super) fn changed_text(
        &self,
        object: Option<&objc2::runtime::AnyObject>,
    ) -> Option<Command> {
        let field = object?.downcast_ref::<NSTextField>()?;
        let action = if std::ptr::eq(field, &*self.folder_name) {
            Action::FolderName
        } else if std::ptr::eq(field, &*self.include) {
            Action::Include
        } else if std::ptr::eq(field, &*self.exclude) {
            Action::Exclude
        } else {
            return None;
        };
        let draft = field
            .currentEditor()
            .map_or_else(|| field.stringValue(), |editor| editor.string());
        self.command(action(draft.to_string()))
    }

    pub(super) fn button_pressed(&self, sender: &NSButton) -> Option<Command> {
        let checked = sender.state() == NSControlStateValueOn;
        self.command(match sender.tag() {
            OPTIONS => Action::Options(!self.expanded.get()),
            SHOW_ALL => Action::ShowAll,
            EDIT_FILTER => Action::EditFilter,
            REMOVE_FILTER => Action::RemoveFilter,
            EDIT_AFTER => Action::EditAfter,
            REVEAL_AFTER => Action::RevealAfter(checked),
            NOTIFY_AFTER => Action::NotifyAfter(checked),
            PROGRAMS_AFTER => Action::ProgramsAfter(checked),
            CHOOSE => Action::ChooseParent,
            FLATTEN => Action::Flatten(checked),
            SKIP_EMPTY => Action::SkipEmptyFolders(checked),
            KEEP_DOWNLOAD_MARK => Action::KeepDownloadMark(checked),
            LIMITS => Action::ShowLimits(checked),
            CONTINUE if !self.filter_choice.isHidden() => Action::ApplyFilter,
            CONTINUE if !self.reveal.isHidden() => Action::ApplyAfter,
            CONTINUE => Action::Continue,
            CANCEL => Action::Cancel,
            _ => return None,
        })
    }

    fn show_limits(&self, show: bool) {
        self.limits_toggle.setState(check_state(show));
        self.limits.setHidden(!show);
        self.resize();
    }

    fn resize(&self) {
        let note_height = self
            .note
            .cell()
            .map_or(DEFAULT_NOTE_HEIGHT, |cell| {
                cell.cellSizeForBounds(rect(0.0, 0.0, BODY, 200.0)).height
            })
            .ceil()
            .max(MIN_NOTE_HEIGHT);
        let limits = if self.limits.isHidden() {
            0.0
        } else {
            LIMITS_HEIGHT
        };
        let unused_policies = 2_usize.saturating_sub(self.visible_policies.get()) as f64;
        // The destination controls stay anchored to the top. Keep the
        // 33-point row below Folder Name when the user can change scope.
        let (body, extra) = if self.expanded.get() {
            (HEIGHT - unused_policies * POLICY_HEIGHT, 23.0 + limits)
        } else {
            (
                HEIGHT - 144.0 + if self.scope.isHidden() { 0.0 } else { 33.0 },
                if self.edit_filter.isHidden() {
                    0.0
                } else {
                    23.0
                },
            )
        };
        let height = body + extra + note_height - DEFAULT_NOTE_HEIGHT;
        self.note
            .setFrame(rect(INSET, NOTE_Y + extra, BODY, note_height));
        if self
            .panel
            .contentView()
            .is_some_and(|content| content.frame().size.height != height)
        {
            self.panel.setContentSize(NSSize::new(WIDTH, height));
        }
    }
}

fn extraction_popup(
    parent: &NSView,
    target: &ShellTarget,
    tag: isize,
    y: f64,
    title: &str,
) -> Retained<NSPopUpButton> {
    let control = popup(
        parent,
        target,
        rect(VALUE_X, y, VALUE_WIDTH, POPUP_HEIGHT),
        sel!(changeExtractionFormChoice:),
    );
    control.setTag(tag);
    accessibility_label(&control, title);
    control
}

fn option_checkbox(
    parent: &NSView,
    target: &ShellTarget,
    title: &str,
    tag: isize,
    y: f64,
) -> Retained<NSButton> {
    let control = checkbox(
        parent,
        target,
        title,
        rect(INSET, y, 320.0, 23.0),
        sel!(runExtractionFormButton:),
    );
    control.setTag(tag);
    control
}

pub(super) fn accessibility_label(view: &NSView, label: &str) {
    let label = NSString::from_str(label);
    // SAFETY: The supplied views implement the AppKit accessibility label setter.
    unsafe {
        let _: () = msg_send![view, setAccessibilityLabel: &*label];
    }
}
