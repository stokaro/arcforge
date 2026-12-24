//! AppKit conflict review with lazy table rows and a native action popup.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{
    NSBackingStoreType, NSBorderType, NSButton, NSButtonCell, NSColor, NSFont, NSLineBreakMode,
    NSPanel, NSPopUpButton, NSScrollView, NSTableColumn, NSTableView, NSTableViewStyle,
    NSTextField, NSTextView, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSSize, NSString};

use super::ShellTarget;
use super::extraction_form::accessibility_label;
use super::filename_review::{button, label, popup, rect, set_label, set_options, table_cell};
use crate::{
    Command, ExtractionConflictChoice, ExtractionConflictForm, ExtractionConflictIntent,
    ExtractionConflictRows,
};

const WIDTH: f64 = 590.0;
const HEIGHT: f64 = 397.0;
const INSET: f64 = 20.0;
const BODY: f64 = WIDTH - 2.0 * INSET;
/// The default line fragment padding of a text view less a label's inset.
const NOTICE_OFFSET: f64 = 3.0;
const BACK: isize = 1;
const CANCEL: isize = 2;
const CONTINUE: isize = 3;
const FIRST_BULK: isize = 4;
const UNCHOSEN: &str = "Choose an action";
/// The buttons after "Apply to all" follow each other, and a title that is
/// wider than the others makes its button wider.
const BULK_LEFT: f64 = 112.0;
const BULK_BOTTOM: f64 = 222.0;
const BULK_WIDTH: f64 = 100.0;
const BULK_HEIGHT: f64 = 26.0;
const BULK_GAP: f64 = 6.0;
const BULK: [ExtractionConflictChoice; 3] = [
    ExtractionConflictChoice::Replace,
    ExtractionConflictChoice::KeepBoth,
    ExtractionConflictChoice::Skip,
];

impl ExtractionConflictChoice {
    fn label(self) -> &'static str {
        match self {
            Self::Replace => "Replace",
            Self::KeepNewer => "Replace if newer",
            Self::KeepBoth => "Keep both",
            Self::NewName => "Use new name",
            Self::Skip => "Skip",
            Self::Merge => "Merge",
        }
    }
}

pub(super) struct ConflictSheet {
    panel: Retained<NSPanel>,
    heading: Retained<NSTextField>,
    destination: Retained<NSTextField>,
    summary: Retained<NSTextField>,
    notice: Retained<NSTextView>,
    table: Retained<NSTableView>,
    action: Retained<NSPopUpButton>,
    chosen: Retained<NSTextField>,
    bulk_label: Retained<NSTextField>,
    bulk: [Retained<NSButton>; 3],
    apply: Retained<NSButton>,
    rows: RefCell<Option<ExtractionConflictRows>>,
}

impl ConflictSheet {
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
        panel.setTitle(&NSString::from_str("Extraction Conflicts"));
        let content = panel.contentView().expect("a sheet has a content view");
        let heading = label(&content, mtm, "", rect(INSET, 356.0, BODY, 24.0));
        heading.setFont(Some(&NSFont::boldSystemFontOfSize(17.0)));
        let destination = label(&content, mtm, "", rect(INSET, 332.0, BODY, 18.0));
        if let Some(cell) = destination.cell() {
            cell.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        }
        let summary = label(&content, mtm, "", rect(INSET, 306.0, BODY, 19.0));
        summary.setTextColor(Some(&NSColor::secondaryLabelColor()));
        // A text view starts its lines 5 points in and a label 2 points in,
        // so the view begins 3 points further left to align the notice with
        // the lines above it. It uses their font and size as well.
        let notice_width = BODY + NOTICE_OFFSET;
        let notice_scroll = NSScrollView::initWithFrame(
            NSScrollView::alloc(mtm),
            rect(INSET - NOTICE_OFFSET, 251.0, notice_width, 48.0),
        );
        notice_scroll.setHasVerticalScroller(true);
        notice_scroll.setAutohidesScrollers(true);
        notice_scroll.setDrawsBackground(false);
        let notice =
            NSTextView::initWithFrame(NSTextView::alloc(mtm), rect(0.0, 0.0, notice_width, 48.0));
        accessibility_label(&notice, "Note");
        notice.setEditable(false);
        notice.setSelectable(true);
        notice.setDrawsBackground(false);
        notice.setVerticallyResizable(true);
        notice.setHorizontallyResizable(false);
        notice.setMaxSize(NSSize::new(notice_width, 1_000_000.0));
        notice.setTextContainerInset(NSSize::new(0.0, 1.0));
        notice.setFont(Some(&NSFont::systemFontOfSize(NSFont::systemFontSize())));
        super::show_scrolled_text(&notice_scroll, &notice);
        content.addSubview(&notice_scroll);

        // Labels sit 3 points lower than their row's frame so that their
        // text shares a baseline with the button and pop-up titles beside them.
        let bulk_label = label(
            &content,
            mtm,
            "Apply to all",
            rect(INSET, 223.0, 90.0, 20.0),
        );
        let bulk = std::array::from_fn(|index| {
            let button = button(
                &content,
                target,
                "",
                rect(BULK_LEFT, BULK_BOTTOM, BULK_WIDTH, BULK_HEIGHT),
                sel!(extractConflictButton:),
            );
            button.setTag(FIRST_BULK + index as isize);
            button
        });
        let scroll =
            NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(INSET, 92.0, BODY, 123.0));
        scroll.setBorderType(NSBorderType::BezelBorder);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        let table =
            NSTableView::initWithFrame(NSTableView::alloc(mtm), rect(0.0, 0.0, BODY, 123.0));
        table.setStyle(NSTableViewStyle::Plain);
        table.setUsesAlternatingRowBackgroundColors(true);
        accessibility_label(&table, "Items that need a choice");
        for (index, (heading, width)) in [("Path", 285.0), ("Reason", 108.0), ("Action", 146.0)]
            .into_iter()
            .enumerate()
        {
            let column = NSTableColumn::initWithIdentifier(
                NSTableColumn::alloc(mtm),
                &NSString::from_str(&index.to_string()),
            );
            column.setTitle(&NSString::from_str(heading));
            column.setWidth(width);
            table.addTableColumn(&column);
        }
        // SAFETY: The target holds the delegates for this table on the main
        // thread. The shell dismisses the sheet before destroying its target.
        unsafe {
            table.setDataSource(Some(ProtocolObject::from_ref(target)));
            table.setDelegate(Some(ProtocolObject::from_ref(target)));
        }
        scroll.setDocumentView(Some(&table));
        content.addSubview(&scroll);

        label(
            &content,
            mtm,
            "Action for selection",
            rect(INSET, 58.0, 154.0, 20.0),
        );
        let action = popup(
            &content,
            target,
            rect(176.0, 58.0, 182.0, 25.0),
            sel!(extractConflictChoice:),
        );
        accessibility_label(&action, "Action for selection");
        let chosen = label(&content, mtm, "", rect(367.0, 60.0, WIDTH - 387.0, 18.0));
        chosen.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let back = button(
            &content,
            target,
            "Back",
            rect(INSET, 14.0, 83.0, 28.0),
            sel!(extractConflictButton:),
        );
        back.setTag(BACK);
        let cancel = button(
            &content,
            target,
            "Cancel",
            rect(WIDTH - 247.0, 14.0, 83.0, 28.0),
            sel!(extractConflictButton:),
        );
        cancel.setTag(CANCEL);
        cancel.setKeyEquivalent(&NSString::from_str("\u{1b}"));
        let apply = button(
            &content,
            target,
            "Extract",
            rect(WIDTH - 156.0, 14.0, 136.0, 28.0),
            sel!(extractConflictButton:),
        );
        apply.setTag(CONTINUE);
        apply.setKeyEquivalent(&NSString::from_str("\r"));
        let cell = apply
            .cell()
            .and_then(|cell| cell.downcast::<NSButtonCell>().ok());
        panel.setDefaultButtonCell(cell.as_deref());
        panel.setInitialFirstResponder(Some(&table));
        panel.recalculateKeyViewLoop();
        Self {
            panel,
            heading,
            destination,
            summary,
            notice,
            table,
            action,
            chosen,
            bulk_label,
            bulk,
            apply,
            rows: RefCell::new(None),
        }
    }

    pub(super) fn update(&self, parent: &NSWindow, form: ExtractionConflictForm<'_>) {
        set_label(&self.heading, form.heading);
        set_label(&self.destination, form.destination);
        set_label(&self.summary, form.summary);
        if self.notice.string().to_string() != form.notice {
            self.notice.setString(&NSString::from_str(form.notice));
        }
        set_label(&self.chosen, form.chosen);
        self.apply.setTitle(&NSString::from_str(form.action));
        self.apply.setEnabled(form.can_continue);
        let previous = self
            .rows
            .borrow()
            .as_ref()
            .map(|rows| (rows.serial, rows.revision));
        let current = (form.rows.serial, form.rows.revision);
        if previous != Some(current) {
            let preferred = if previous.is_some_and(|(serial, _)| serial == current.0) {
                self.table.selectedRow().max(0)
            } else {
                0
            };
            self.rows.replace(Some(form.rows));
            self.table.reloadData();
            if preferred < self.row_count() {
                self.select_row(preferred as usize);
            }
        }
        self.bulk_label
            .setHidden(!form.bulk.into_iter().any(|enabled| enabled));
        let mut left = BULK_LEFT;
        for (index, (button, choice)) in self.bulk.iter().zip(BULK).enumerate() {
            let choice = match choice {
                ExtractionConflictChoice::KeepBoth if form.new_names => {
                    ExtractionConflictChoice::NewName
                }
                choice => choice,
            };
            button.setHidden(!form.bulk[index]);
            button.setTitle(&NSString::from_str(choice.label()));
            if form.bulk[index] {
                button.sizeToFit();
                let width = button.frame().size.width.max(BULK_WIDTH);
                button.setFrame(rect(left, BULK_BOTTOM, width, BULK_HEIGHT));
                left += width + BULK_GAP;
            }
        }
        self.update_action();
        if self.panel.sheetParent().is_none() && parent.attachedSheet().is_none() {
            parent.beginSheet_completionHandler(&self.panel, None);
        }
    }

    fn select_row(&self, row: usize) {
        let rows = objc2_foundation::NSIndexSet::indexSetWithIndex(row);
        self.table
            .selectRowIndexes_byExtendingSelection(&rows, false);
    }

    pub(super) fn row_count(&self) -> isize {
        self.rows
            .borrow()
            .as_ref()
            .map_or(0, |rows| rows.count as isize)
    }

    pub(super) fn owns_table(&self, table: &NSTableView) -> bool {
        std::ptr::eq(table, &*self.table)
    }

    pub(super) fn cell(&self, column: &NSTableColumn, row: isize) -> Option<Retained<NSView>> {
        let row = usize::try_from(row).ok()?;
        let item = (self.rows.borrow().as_ref()?.row)(row)?;
        let index = column.identifier().to_string().parse::<usize>().ok()?;
        let value = match index {
            0 => item.path.as_str(),
            1 => item.reason,
            2 => item
                .choice
                .map_or(UNCHOSEN, ExtractionConflictChoice::label),
            _ => return None,
        };
        let text = NSString::from_str(value);
        let field = NSTextField::labelWithString(&text, self.panel.mtm());
        field.setToolTip(Some(&text));
        if let Some(cell) = field.cell() {
            cell.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        }
        Some(table_cell(self.panel.mtm(), &field))
    }

    fn selected_row(&self) -> Option<(usize, crate::ExtractionConflictRow)> {
        let row = usize::try_from(self.table.selectedRow()).ok()?;
        Some((row, (self.rows.borrow().as_ref()?.row)(row)?))
    }

    pub(super) fn update_action(&self) {
        let Some((_, item)) = self.selected_row() else {
            set_options(&self.action, &["Select an item"], 0);
            self.action.setEnabled(false);
            return;
        };
        let mut labels = vec![UNCHOSEN];
        labels.extend(
            item.allowed
                .iter()
                .copied()
                .map(ExtractionConflictChoice::label),
        );
        let selected = item
            .allowed
            .iter()
            .position(|choice| Some(*choice) == item.choice)
            .map_or(0, |index| index + 1);
        set_options(&self.action, &labels, selected);
        if let Some(placeholder) = self.action.itemAtIndex(0) {
            placeholder.setEnabled(false);
        }
        self.action.setEnabled(!item.allowed.is_empty());
    }

    pub(super) fn changed_choice(&self, sender: &NSPopUpButton) -> Option<Command> {
        let (row, item) = self.selected_row()?;
        let index = usize::try_from(sender.indexOfSelectedItem())
            .ok()?
            .checked_sub(1)?;
        self.command(ExtractionConflictIntent::Choose {
            row,
            choice: *item.allowed.get(index)?,
        })
    }

    pub(super) fn pressed(&self, button: &NSButton) -> Option<Command> {
        self.command(match button.tag() {
            BACK => ExtractionConflictIntent::Back,
            CANCEL => ExtractionConflictIntent::Cancel,
            CONTINUE => ExtractionConflictIntent::Continue,
            tag if !button.isHidden() => ExtractionConflictIntent::ApplyToAll(
                *BULK.get(usize::try_from(tag - FIRST_BULK).ok()?)?,
            ),
            _ => return None,
        })
    }

    fn command(&self, intent: ExtractionConflictIntent) -> Option<Command> {
        Some(Command::ExtractionConflict {
            serial: self.rows.borrow().as_ref()?.serial,
            intent,
        })
    }

    pub(super) fn cancel_command(&self) -> Option<Command> {
        self.command(ExtractionConflictIntent::Cancel)
    }

    pub(super) fn is_visible(&self) -> bool {
        self.panel.sheetParent().is_some() && self.panel.isVisible()
    }

    pub(super) fn is_key(&self) -> bool {
        self.panel.isKeyWindow()
    }

    pub(super) fn dismiss(&self) {
        if let Some(parent) = self.panel.sheetParent() {
            parent.endSheet(&self.panel);
            self.panel.orderOut(None);
        }
        self.rows.take();
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn window_numbers(&self) -> Option<(isize, isize)> {
        self.is_visible().then_some(())?;
        Some((
            self.panel.windowNumber(),
            self.panel.sheetParent()?.windowNumber(),
        ))
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn owns_window(&self, window: &NSWindow) -> bool {
        std::ptr::eq(&**self.panel, window)
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn capture_choice(&self, row: usize, choice: ExtractionConflictChoice) -> bool {
        if !self.is_visible() || row >= self.row_count() as usize {
            return false;
        }
        self.select_row(row);
        let Some((_, item)) = self.selected_row() else {
            return false;
        };
        let Some(position) = item.allowed.iter().position(|&allowed| allowed == choice) else {
            return false;
        };
        self.action.selectItemAtIndex((position + 1) as isize);
        // SAFETY: The popup's target and one-object selector are set in new().
        unsafe {
            self.action
                .sendAction_to(self.action.action(), self.action.target().as_deref())
        }
    }
}
