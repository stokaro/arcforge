//! The views that a table of a form is made of.

use objc2::rc::{Retained, Weak};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBorderType, NSControl, NSEvent, NSEventModifierFlags, NSFont,
    NSLayoutManager, NSLineBreakMode, NSPopUpButton, NSScrollView, NSSegmentSwitchTracking,
    NSSegmentedControl, NSTableCellView, NSTableView, NSTextField, NSTextView,
    NSUserInterfaceItemIdentification, NSView,
};
use objc2_foundation::{MainThreadMarker, NSObjectProtocol, NSRect, NSSize};

use super::host::FormHost;
use super::page::set_options;
use super::{rect, text};

pub(super) const ROW_HEIGHT: f64 = 24.0;
/// More choices than this go in a pop-up.
const SEGMENTS: usize = 5;

pub(super) enum Filter {
    Segments(Retained<NSSegmentedControl>),
    PopUp(Retained<NSPopUpButton>),
}

impl Filter {
    pub(super) fn view(&self) -> &NSControl {
        match self {
            Self::Segments(view) => view,
            Self::PopUp(view) => view,
        }
    }
}

define_class!(
    // SAFETY: NSTableView allows subclasses. This one is initialized with
    // initWithFrame:, has no custom Drop, and adds a few keys.
    #[unsafe(super = NSTableView)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Weak<FormHost>]
    pub(super) struct FormTable;

    impl FormTable {
        // SAFETY: The signature matches NSResponder's method.
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let held = event.modifierFlags()
                & (NSEventModifierFlags::Shift
                    | NSEventModifierFlags::Control
                    | NSEventModifierFlags::Option
                    | NSEventModifierFlags::Command);
            let key = event.charactersIgnoringModifiers().map(|key| key.to_string());
            let taken = held.is_empty()
                && self.ivars().load().is_some_and(|host| match key.as_deref() {
                    Some("\r" | "\u{3}") => host.accept_row(self.tag()),
                    Some(" ") => self.toggle_selected(&host),
                    Some("\u{7f}" | "\u{f728}") => host.delete_row(self.tag()),
                    // A table keeps Escape to itself, even when it has no
                    // edit to end.
                    Some("\u{1b}") => {
                        host.cancel();
                        true
                    }
                    _ => false,
                });
            if !taken {
                // SAFETY: NSTableView implements the overridden method.
                let _: () = unsafe { msg_send![super(self), keyDown: event] };
            }
        }
    }
);

impl FormTable {
    pub(super) fn new(host: &FormHost, frame: NSRect) -> Retained<Self> {
        let allocated = Self::alloc(host.mtm()).set_ivars(Weak::new(host));
        // SAFETY: This is NSTableView's designated initializer.
        unsafe { msg_send![super(allocated), initWithFrame: frame] }
    }

    /// The space bar presses the check box of the selected row.
    fn toggle_selected(&self, host: &FormHost) -> bool {
        let check = host
            .with_pane(self.tag(), |pane| pane.selected_check())
            .flatten();
        if let Some(check) = &check {
            // SAFETY: nil is a valid sender.
            unsafe { check.performClick(None) };
        }
        check.is_some()
    }
}

/// Give `scroll` its scroll bar, which Tab passes over.
pub(super) fn add_scroller(scroll: &NSScrollView) {
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    if let Some(bar) = scroll.verticalScroller() {
        bar.setRefusesFirstResponder(true);
    }
}

/// A scroll view with the border of a list.
pub(super) fn bordered(mtm: MainThreadMarker, document: &NSView) -> Retained<NSScrollView> {
    let scroll =
        NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(0.0, 0.0, 400.0, 200.0));
    add_scroller(&scroll);
    scroll.setBorderType(NSBorderType::BezelBorder);
    scroll.setDocumentView(Some(document));
    scroll
}

/// A read-only text that can be selected and copied.
pub(super) fn detail_view(mtm: MainThreadMarker) -> (Retained<NSScrollView>, Retained<NSTextView>) {
    let frame = rect(0.0, 0.0, 400.0, 100.0);
    let view = NSTextView::initWithFrame(NSTextView::alloc(mtm), frame);
    view.setEditable(false);
    view.setSelectable(true);
    view.setRichText(false);
    view.setVerticallyResizable(true);
    view.setHorizontallyResizable(false);
    view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    view.setMaxSize(NSSize::new(1_000_000.0, 1_000_000.0));
    view.setTextContainerInset(NSSize::new(3.0, 6.0));
    view.setFont(Some(&NSFont::systemFontOfSize(NSFont::systemFontSize())));
    (bordered(mtm, &view), view)
}

/// The largest height of `scroll`, up to `height`, that does not cut the last
/// line of the text in it.
pub(super) fn whole_lines(scroll: &NSScrollView, view: &NSTextView, height: f64) -> f64 {
    let Some(font) = view.font() else {
        return height;
    };
    let line = NSLayoutManager::new().defaultLineHeightForFont(&font);
    let border = scroll.frame().size.height - scroll.contentSize().height;
    let around = border + view.textContainerInset().height;
    around + ((height - around) / line).floor().max(1.0) * line
}

/// Lay out the text of `view` as far as `bottom`. AppKit can leave that for
/// later, and the view ends where the layout does until then.
pub(super) fn lay_out_text(view: &NSTextView, bottom: f64) {
    let area = rect(0.0, 0.0, view.frame().size.width, bottom);
    // TextKit 2 came with macOS 12, and an Intel process can still have
    // TextKit 1. To ask a view for its layout manager would turn TextKit 2
    // off.
    if view.respondsToSelector(sel!(textLayoutManager))
        && let Some(manager) = view.textLayoutManager()
    {
        manager.ensureLayoutForBounds(area);
    } else {
        // SAFETY: The view keeps both, and they are retained here as well.
        let parts = unsafe { (view.layoutManager(), view.textContainer()) };
        if let (Some(manager), Some(container)) = parts {
            manager.ensureLayoutForBoundingRect_inTextContainer(area, &container);
        }
    }
    view.layoutSubtreeIfNeeded();
}

pub(super) fn new_filter(mtm: MainThreadMarker, filters: &[String]) -> Filter {
    if filters.len() <= SEGMENTS {
        let view = NSSegmentedControl::new(mtm);
        view.setTrackingMode(NSSegmentSwitchTracking::SelectOne);
        view.setSegmentCount(filters.len() as isize);
        Filter::Segments(view)
    } else {
        let view = NSPopUpButton::initWithFrame_pullsDown(
            NSPopUpButton::alloc(mtm),
            rect(0.0, 0.0, 120.0, 25.0),
            false,
        );
        set_options(&view, filters);
        Filter::PopUp(view)
    }
}

/// True when a title changed.
pub(super) fn apply_filter(filter: &Filter, titles: &[String], selected: usize) -> bool {
    let selected = isize::try_from(selected).unwrap_or(-1);
    match filter {
        Filter::Segments(view) => {
            let mut changed = false;
            for (index, title) in titles.iter().enumerate() {
                let index = index as isize;
                if view
                    .labelForSegment(index)
                    .is_none_or(|old| old.to_string() != *title)
                {
                    view.setLabel_forSegment(&text(title), index);
                    changed = true;
                }
            }
            if view.selectedSegment() != selected {
                view.setSelectedSegment(selected.min(view.segmentCount() - 1));
            }
            changed
        }
        Filter::PopUp(view) => {
            let changed = view
                .itemTitles()
                .iter()
                .zip(titles)
                .any(|(old, new)| old.to_string() != *new);
            if changed {
                set_options(view, titles);
            }
            if view.indexOfSelectedItem() != selected {
                view.selectItemAtIndex(selected.min(view.numberOfItems() - 1));
            }
            changed
        }
    }
}

pub(super) fn new_cell(
    mtm: MainThreadMarker,
    identifier: &str,
    width: f64,
) -> Retained<NSTableCellView> {
    let cell = NSTableCellView::initWithFrame(
        NSTableCellView::alloc(mtm),
        rect(0.0, 0.0, width, ROW_HEIGHT),
    );
    cell.setIdentifier(Some(&text(identifier)));
    cell
}

pub(super) fn text_cell(mtm: MainThreadMarker, column: &str) -> Retained<NSTableCellView> {
    let cell = new_cell(mtm, column, 100.0);
    let field = NSTextField::labelWithString(&text("X"), mtm);
    field.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    field.setAllowsExpansionToolTips(true);
    let height = field.intrinsicContentSize().height;
    field.setFrame(rect(
        0.0,
        ((ROW_HEIGHT - height) / 2.0).round(),
        100.0,
        height,
    ));
    field.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    cell.addSubview(&field);
    // SAFETY: The cell retains the field as its subview.
    unsafe { cell.setTextField(Some(&field)) };
    cell
}
