use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadOnly, runtime::Sel, sel};
use objc2_app_kit::{
    NSBackingStoreType, NSBorderType, NSButton, NSButtonCell, NSColor, NSControlStateValueOff,
    NSControlStateValueOn, NSFont, NSPanel, NSPopUpButton, NSScrollView, NSTableCellView,
    NSTableColumn, NSTableView, NSTableViewStyle, NSTextField, NSTextView, NSView, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSIndexSet, NSPoint, NSRange, NSRect, NSSize, NSString};

use super::ShellTarget;
use super::extraction_form::accessibility_label;
use crate::{FilenameReviewForm, FilenameReviewRows};

const WIDTH: f64 = 584.0;
const HEIGHT: f64 = 464.0;
const INSET: f64 = 24.0;
const BODY: f64 = WIDTH - 2.0 * INSET;

pub(super) struct FilenameReviewSheet {
    panel: Retained<NSPanel>,
    title: Retained<NSTextField>,
    explanation: Retained<NSTextField>,
    encoding_label: Retained<NSTextField>,
    scope: Retained<NSPopUpButton>,
    encoding: Retained<NSPopUpButton>,
    recovery: Retained<NSButton>,
    remember: Retained<NSButton>,
    reset: Retained<NSButton>,
    forget: Retained<NSButton>,
    apply: Retained<NSButton>,
    cancel: Retained<NSButton>,
    table: Retained<NSTableView>,
    detail: Retained<NSTextView>,
    status: Retained<NSTextField>,
    rows: RefCell<Option<FilenameReviewRows>>,
}

impl FilenameReviewSheet {
    pub(super) fn new(target: &ShellTarget) -> Self {
        let mtm = target.mtm();
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            rect(0.0, 0.0, WIDTH, HEIGHT),
            NSWindowStyleMask::Titled | NSWindowStyleMask::DocModalWindow,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: The shell retains its panel until after the sheet is ended.
        unsafe { panel.setReleasedWhenClosed(false) };
        let content = panel.contentView().expect("a sheet has a content view");

        let title = label(&content, mtm, "", rect(INSET, 420.0, BODY, 24.0));
        title.setFont(Some(&NSFont::boldSystemFontOfSize(17.0)));
        let explanation = label(&content, mtm, "", rect(INSET, 393.0, BODY, 20.0));
        explanation.setTextColor(Some(&NSColor::secondaryLabelColor()));
        label(&content, mtm, "Scope", beside(INSET, 118.0, 356.0, 24.0));
        let encoding_label = label(&content, mtm, "", beside(INSET, 118.0, 324.0, 24.0));
        let scope = popup(
            &content,
            target,
            rect(144.0, 356.0, 416.0, 24.0),
            sel!(filenameScopeChanged:),
        );
        accessibility_label(&scope, "Scope");
        let encoding = popup(
            &content,
            target,
            rect(144.0, 324.0, 416.0, 24.0),
            sel!(filenameEncodingChanged:),
        );
        let recovery = checkbox(
            &content,
            target,
            "Override filename metadata",
            rect(146.0, 296.0, 332.0, 20.0),
            sel!(filenameRecoveryChanged:),
        );
        recovery.setToolTip(Some(&NSString::from_str(
            "Use this encoding even when the archive declares a different one.",
        )));
        let remember = checkbox(
            &content,
            target,
            "Remember for this archive",
            rect(INSET, 45.0, 225.0, 22.0),
            sel!(filenameRememberChanged:),
        );
        let forget = button(
            &content,
            target,
            "Forget Remembered Choice",
            rect(258.0, 44.0, 220.0, 24.0),
            sel!(forgetFilenameReview:),
        );
        let reset = button(
            &content,
            target,
            "Reset",
            rect(INSET, 14.0, 80.0, 24.0),
            sel!(resetFilenameReview:),
        );
        let cancel = button(
            &content,
            target,
            "Cancel",
            rect(346.0, 14.0, 80.0, 24.0),
            sel!(cancelFilenameReview:),
        );
        let apply = button(
            &content,
            target,
            "Apply",
            rect(434.0, 14.0, 126.0, 24.0),
            sel!(applyFilenameReview:),
        );
        cancel.setKeyEquivalent(&NSString::from_str("\u{1b}"));
        apply.setKeyEquivalent(&NSString::from_str("\r"));
        let default_cell = apply
            .cell()
            .and_then(|cell| cell.downcast::<NSButtonCell>().ok());
        panel.setDefaultButtonCell(default_cell.as_deref());
        panel.setInitialFirstResponder(Some(&encoding));

        let scroll =
            NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(INSET, 196.0, BODY, 90.0));
        scroll.setBorderType(NSBorderType::BezelBorder);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        let table = NSTableView::initWithFrame(NSTableView::alloc(mtm), rect(0.0, 0.0, BODY, 90.0));
        table.setStyle(NSTableViewStyle::Plain);
        table.setUsesAlternatingRowBackgroundColors(true);
        accessibility_label(&table, "Paths");
        for heading in ["Current Path", "Proposed Path"] {
            let column = NSTableColumn::initWithIdentifier(
                NSTableColumn::alloc(mtm),
                &NSString::from_str(heading),
            );
            column.setTitle(&NSString::from_str(heading));
            column.setWidth((BODY - 11.0) / 2.0);
            table.addTableColumn(&column);
        }
        // SAFETY: Both properties are weak. The shell retains its target
        // through presentation and detaches the sheet before destruction.
        unsafe {
            table.setDataSource(Some(ProtocolObject::from_ref(target)));
            table.setDelegate(Some(ProtocolObject::from_ref(target)));
        }
        scroll.setDocumentView(Some(&table));
        content.addSubview(&scroll);

        let status = label(&content, mtm, "", rect(INSET, 171.0, BODY, 19.0));
        status.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let details =
            NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(INSET, 71.0, BODY, 100.0));
        details.setDrawsBackground(false);
        details.setHasVerticalScroller(true);
        details.setAutohidesScrollers(true);
        let detail = NSTextView::initWithFrame(NSTextView::alloc(mtm), rect(0.0, 0.0, BODY, 100.0));
        accessibility_label(&detail, "Selected path");
        detail.setEditable(false);
        detail.setSelectable(true);
        detail.setDrawsBackground(false);
        detail.setVerticallyResizable(true);
        detail.setHorizontallyResizable(false);
        detail.setMaxSize(NSSize::new(BODY, 1_000_000.0));
        detail.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        super::show_scrolled_text(&details, &detail);
        content.addSubview(&details);
        panel.recalculateKeyViewLoop();

        Self {
            panel,
            title,
            explanation,
            encoding_label,
            scope,
            encoding,
            recovery,
            remember,
            reset,
            forget,
            apply,
            cancel,
            table,
            detail,
            status,
            rows: RefCell::new(None),
        }
    }

    pub(super) fn update(&self, parent: &NSWindow, form: FilenameReviewForm<'_>) {
        let (title, explanation, label, recovery) = if form.conversion {
            (
                "Convert Filenames to UTF-8",
                "Stage an undoable conversion. Save As writes the converted archive.",
                "Entry Comments",
                "Override comment metadata",
            )
        } else {
            (
                "Filename Encoding",
                "Choose how ArcForge reads filenames in this archive.",
                "Encoding",
                "Override filename metadata",
            )
        };
        set_label(&self.title, title);
        set_label(&self.explanation, explanation);
        set_label(&self.encoding_label, label);
        accessibility_label(&self.encoding, label);
        set_label(&self.status, form.summary);
        self.recovery.setTitle(&NSString::from_str(recovery));
        self.apply.setTitle(&NSString::from_str(if form.conversion {
            "Stage Conversion"
        } else {
            "Apply"
        }));
        set_options(&self.scope, form.scopes, form.scope);
        set_options(&self.encoding, form.encodings, form.encoding);
        self.scope.setEnabled(!form.applying);
        self.encoding.setEnabled(!form.applying);
        self.recovery.setEnabled(!form.applying && form.can_recover);
        self.recovery.setState(check_state(form.recovery));
        self.remember.setHidden(form.conversion);
        self.remember
            .setEnabled(!form.applying && form.can_remember);
        self.remember.setState(check_state(form.remember));
        self.forget.setHidden(!form.can_forget);
        self.forget.setEnabled(!form.applying && form.can_forget);
        self.reset.setHidden(form.conversion);
        self.reset.setEnabled(!form.applying);
        self.apply.setEnabled(form.can_apply);
        self.set_rows(form.rows);
        if self.panel.sheetParent().is_none() && parent.attachedSheet().is_none() {
            parent.beginSheet_completionHandler(&self.panel, None);
        }
    }

    fn set_rows(&self, rows: Option<FilenameReviewRows>) {
        if self.rows.borrow().as_ref().map(|rows| rows.identity)
            == rows.as_ref().map(|rows| rows.identity)
        {
            return;
        }
        self.rows.replace(rows);
        self.table.reloadData();
        if self.row_count() > 0 && self.table.selectedRow() < 0 {
            self.table
                .selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(0), false);
            self.table.scrollRowToVisible(0);
        }
        self.update_details();
    }

    pub(super) fn row_count(&self) -> isize {
        self.rows
            .borrow()
            .as_ref()
            .map_or(0, |rows| rows.count as isize)
    }

    pub(super) fn path_cell(&self, index: isize, proposed: bool) -> Option<Retained<NSView>> {
        let index = usize::try_from(index).ok()?;
        let path = (self.rows.borrow().as_ref()?.path)(index, proposed)?;
        let text = NSString::from_str(&path);
        let label = NSTextField::labelWithString(&text, self.panel.mtm());
        label.setToolTip(Some(&text));
        label.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        Some(table_cell(self.panel.mtm(), &label))
    }

    pub(super) fn update_details(&self) {
        let detail = usize::try_from(self.table.selectedRow())
            .ok()
            .and_then(|index| (self.rows.borrow().as_ref()?.detail)(index));
        self.detail
            .setString(&NSString::from_str(detail.as_deref().unwrap_or("")));
        self.detail.scrollRangeToVisible(NSRange::new(0, 0));
    }

    pub(super) fn close_if_key(&self) -> bool {
        if self.panel.isKeyWindow() {
            click(&self.cancel);
            return true;
        }
        false
    }

    pub(super) fn is_visible(&self) -> bool {
        self.panel.isVisible()
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn window_number(&self) -> Option<isize> {
        self.is_visible().then(|| self.panel.windowNumber())
    }

    pub(super) fn dismiss(&self) {
        if let Some(parent) = self.panel.sheetParent() {
            parent.endSheet(&self.panel);
            self.panel.orderOut(None);
        }
        self.set_rows(None);
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn capture(&self, action: crate::FilenameReviewAction) -> bool {
        use crate::FilenameReviewAction::*;
        if !self.panel.isVisible() {
            return false;
        }
        match action {
            Scope(index) => activate_option(&self.scope, index),
            Encoding(index) => activate_option(&self.encoding, index),
            Remember(value) if self.remember.isEnabled() => {
                self.remember.setState(check_state(!value));
                click(&self.remember);
                true
            }
            Reset if self.reset.isEnabled() => {
                click(&self.reset);
                true
            }
            Apply if self.apply.isEnabled() => {
                click(&self.apply);
                true
            }
            Cancel if self.cancel.isEnabled() => {
                click(&self.cancel);
                true
            }
            _ => false,
        }
    }
}

pub(super) fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

pub(super) fn label(
    parent: &NSView,
    mtm: MainThreadMarker,
    value: &str,
    frame: NSRect,
) -> Retained<NSTextField> {
    let field = NSTextField::labelWithString(&NSString::from_str(value), mtm);
    field.setFrame(frame);
    parent.addSubview(&field);
    field
}

/// The frame of a label in front of a control of `height` at `y`. A label
/// draws its text at the top of its frame, and a button, pop-up button or
/// field centers its text, so the label is as high as its line and centered
/// beside the control.
pub(super) fn beside(x: f64, width: f64, y: f64, height: f64) -> NSRect {
    const LINE: f64 = 16.0;
    rect(x, y + (height - LINE) / 2.0, width, LINE)
}

/// A table cell that centers `field` in its row. A label that is the cell
/// itself fills the row and draws its text at the top.
pub(super) fn table_cell(mtm: MainThreadMarker, field: &NSTextField) -> Retained<NSView> {
    // Constraints place a label by its text, which the frame insets. With the
    // inset the text starts below the text of the column heading.
    const INSET: f64 = 2.0;
    let cell = NSTableCellView::new(mtm);
    cell.addSubview(field);
    // SAFETY: The cell does not retain its text field, but the field is its
    // subview and nothing removes it, so it lives as long as the cell.
    unsafe { cell.setTextField(Some(field)) };
    field.setTranslatesAutoresizingMaskIntoConstraints(false);
    for constraint in [
        field
            .leadingAnchor()
            .constraintEqualToAnchor_constant(&cell.leadingAnchor(), INSET),
        field
            .trailingAnchor()
            .constraintEqualToAnchor_constant(&cell.trailingAnchor(), -INSET),
        field
            .centerYAnchor()
            .constraintEqualToAnchor(&cell.centerYAnchor()),
    ] {
        constraint.setActive(true);
    }
    Retained::into_super(cell)
}

pub(super) fn set_label(field: &NSTextField, value: &str) {
    if field.stringValue().to_string() != value {
        field.setStringValue(&NSString::from_str(value));
        field.setToolTip(Some(&NSString::from_str(value)));
    }
}

pub(super) fn popup(
    parent: &NSView,
    target: &ShellTarget,
    frame: NSRect,
    action: Sel,
) -> Retained<NSPopUpButton> {
    let control =
        NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(target.mtm()), frame, false);
    // These are form choices. ShellTarget validates toolbar commands by
    // tag, which would disable every untagged choice when the menu opens.
    // The form sets availability, including individual disabled items.
    control.setAutoenablesItems(false);
    // SAFETY: Each selector is implemented on the retained shell target and
    // accepts the single NSPopUpButton sender from AppKit.
    unsafe {
        control.setTarget(Some(target));
        control.setAction(Some(action));
    }
    parent.addSubview(&control);
    control
}

pub(super) fn button(
    parent: &NSView,
    target: &ShellTarget,
    title: &str,
    frame: NSRect,
    action: Sel,
) -> Retained<NSButton> {
    // SAFETY: Each selector on ShellTarget accepts the single NSButton sender.
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(title),
            Some(target),
            Some(action),
            target.mtm(),
        )
    };
    button.setFrame(frame);
    parent.addSubview(&button);
    button
}

pub(super) fn checkbox(
    parent: &NSView,
    target: &ShellTarget,
    title: &str,
    frame: NSRect,
    action: Sel,
) -> Retained<NSButton> {
    // SAFETY: Each selector on ShellTarget accepts the single NSButton sender.
    let button = unsafe {
        NSButton::checkboxWithTitle_target_action(
            &NSString::from_str(title),
            Some(target),
            Some(action),
            target.mtm(),
        )
    };
    button.setFrame(frame);
    parent.addSubview(&button);
    button
}

pub(super) fn check_state(value: bool) -> isize {
    if value {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    }
}

pub(super) fn set_options(control: &NSPopUpButton, options: &[impl AsRef<str>], chosen: usize) {
    let existing = control.itemTitles();
    if existing.len() != options.len()
        || existing
            .iter()
            .zip(options)
            .any(|(item, label)| item.to_string() != label.as_ref())
    {
        control.removeAllItems();
        for option in options {
            control.addItemWithTitle(&NSString::from_str(option.as_ref()));
        }
    }
    if control.indexOfSelectedItem() != chosen as isize {
        control.selectItemAtIndex(chosen as isize);
    }
}

#[cfg(feature = "native-capture")]
fn activate_option(control: &NSPopUpButton, index: usize) -> bool {
    if !control.isEnabled() || index as isize >= control.numberOfItems() {
        return false;
    }
    control.selectItemAtIndex(index as isize);
    // SAFETY: This popup uses the target and one-argument selector installed
    // above. Capture invokes the same action AppKit uses for a menu choice.
    unsafe { control.sendAction_to(control.action(), control.target().as_deref()) }
}

fn click(button: &NSButton) {
    // SAFETY: The button's action is configured above for a one-object sender.
    unsafe { button.performClick(None) };
}
