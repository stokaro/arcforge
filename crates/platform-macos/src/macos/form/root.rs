//! The views around the page of a form window: the list of pages with its
//! search field, or the page alone.

use std::cell::RefCell;
use std::rc::Rc;

use arcforge_form::{Assistant, Form, Page};
use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSAutoresizingMaskOptions, NSBorderType, NSBox, NSBoxType, NSButton, NSColor,
    NSFont, NSImage, NSImageView, NSLineBreakMode, NSScrollView, NSSearchField,
    NSSplitViewController, NSSplitViewItem, NSTableCellView, NSTableColumn, NSTableView,
    NSTableViewRowSizeStyle, NSTableViewStyle, NSTextField, NSToolbar, NSToolbarDisplayMode,
    NSToolbarItemIdentifier, NSToolbarSidebarTrackingSeparatorItemIdentifier,
    NSUserInterfaceItemIdentification, NSView, NSViewController, NSWindowStyleMask,
    NSWindowToolbarStyle,
};
use objc2_foundation::{MainThreadMarker, NSArray, NSPoint, NSRect, NSSize, NSString};

use super::host::FormHost;
use super::page::{place, text_size};
use super::parts::{FormTable, add_scroller};
use super::{PAGES_TAG, rect, select_row, text, view};

const SIDEBAR_WIDTH: f64 = 208.0;
const SIDEBAR_MARGIN: f64 = 10.0;

/// The part of the window a view lays out.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Area {
    /// The search field over the list of pages.
    Sidebar,
    /// The scroll view with the page.
    Content,
    /// The page itself. The content area lays it out.
    Document,
}

/// The tags of the buttons under an assistant.
pub(super) const CANCEL: isize = 1;
pub(super) const BACK: isize = 2;
pub(super) const FORWARD: isize = 3;
pub(super) const FINISH: isize = 4;

/// The space around the buttons under an assistant and between them.
const FOOTER_MARGIN: f64 = 20.0;
const BETWEEN_BUTTONS: f64 = 12.0;
const LEAST_BUTTON: f64 = 80.0;
/// A row of the list of steps has two lines.
const STEP_HEIGHT: f64 = 42.0;

define_class!(
    // SAFETY: NSView allows subclasses. This one is initialized with
    // initWithFrame:, has no custom Drop, and changes only its layout.
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[ivars = (Weak<FormHost>, Area)]
    pub(super) struct AreaView;

    impl AreaView {
        // SAFETY: The signature matches NSView's property getter.
        #[unsafe(method(isFlipped))]
        fn flipped(&self) -> bool {
            true
        }

        // SAFETY: The signature matches NSView's method.
        #[unsafe(method(layout))]
        fn lay_out(&self) {
            // SAFETY: NSView requires its subclasses to call this method.
            let _: () = unsafe { msg_send![super(self), layout] };
            let (host, area) = self.ivars();
            if let Some(host) = host.load() {
                match area {
                    Area::Sidebar => host.lay_out_sidebar(),
                    Area::Content => host.lay_out_content(),
                    Area::Document => {}
                }
            }
        }

        // SAFETY: The signature matches NSView's method.
        #[unsafe(method(setFrameSize:))]
        fn resize(&self, size: NSSize) {
            // SAFETY: NSView implements the overridden method.
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            if self.ivars().1 != Area::Document {
                self.setNeedsLayout(true);
            }
        }
    }
);

impl AreaView {
    fn new(host: &FormHost, area: Area) -> Retained<Self> {
        let allocated = Self::alloc(host.mtm()).set_ivars((Weak::new(host), area));
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(400.0, 400.0));
        // SAFETY: This is NSView's designated initializer.
        unsafe { msg_send![super(allocated), initWithFrame: frame] }
    }
}

/// What the form needs: a list of pages, one page, or one table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Kind {
    Pages,
    Page,
    Table,
    /// Steps with buttons under them.
    Assistant,
    Brief,
}

impl Kind {
    pub(super) fn of(form: &Form) -> Self {
        if form.brief().is_some() {
            Self::Brief
        } else if form.assistant.is_some() {
            Self::Assistant
        } else if form.pages.len() > 1 {
            Self::Pages
        } else if form.is_table() {
            Self::Table
        } else {
            Self::Page
        }
    }

    /// The name under which macOS keeps the frame of the window. More Options
    /// changes the kind of an open window. Each of the two has a size of its
    /// own, and its title bar counts for the frame of only one of them.
    pub(super) fn frame_name(self, identifier: &str) -> Retained<NSString> {
        let kind = match self {
            Self::Brief => "Brief",
            Self::Assistant => "Steps",
            Self::Pages | Self::Page | Self::Table => "",
        };
        text(&format!("{identifier}{kind}"))
    }

    /// The window's first size and its smallest one.
    fn sizes(self) -> (NSSize, NSSize) {
        match self {
            Self::Pages => (NSSize::new(800.0, 540.0), NSSize::new(680.0, 400.0)),
            Self::Brief => (NSSize::new(660.0, 516.0), NSSize::new(540.0, 380.0)),
            Self::Page => (NSSize::new(640.0, 740.0), NSSize::new(480.0, 400.0)),
            Self::Table => (NSSize::new(720.0, 480.0), NSSize::new(480.0, 320.0)),
            Self::Assistant => (NSSize::new(840.0, 640.0), NSSize::new(720.0, 440.0)),
        }
    }
}

/// The views that stay while pages come and go.
pub(super) struct Root {
    pub(super) kind: Kind,
    pub(super) search: Option<Retained<NSSearchField>>,
    pub(super) sidebar: Option<Sidebar>,
    pub(super) content: Retained<AreaView>,
    pub(super) scroll: Retained<NSScrollView>,
    pub(super) document: Retained<AreaView>,
    footer: Option<Footer>,
    /// Keeps the two view controllers of a window with pages.
    _split: Option<Retained<NSSplitViewController>>,
}

pub(super) struct Sidebar {
    pub(super) view: Retained<AreaView>,
    pub(super) scroll: Retained<NSScrollView>,
    pub(super) table: Retained<FormTable>,
    /// The titles, states and symbols in the list.
    pub(super) pages: RefCell<Vec<(String, String, &'static str)>>,
}

/// The buttons under an assistant, and the line beside them.
struct Footer {
    line: Retained<NSBox>,
    status: Retained<NSTextField>,
    cancel: Retained<NSButton>,
    back: Retained<NSButton>,
    forward: Retained<NSButton>,
    finish: Retained<NSButton>,
}

impl Footer {
    fn new(host: &FormHost, content: &NSView) -> Self {
        let mtm = host.mtm();
        let button = |title: &str, tag: isize, name: &str| {
            // SAFETY: The host outlives the window's use of the button, which
            // holds it weakly, and the action takes one NSButton sender.
            let button = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &text(title),
                    Some(host),
                    Some(sel!(formStep:)),
                    mtm,
                )
            };
            button.setTag(tag);
            button.setAccessibilityIdentifier(Some(&text(name)));
            button
        };
        let status = NSTextField::wrappingLabelWithString(&text(""), mtm);
        status.setSelectable(false);
        status.setMaximumNumberOfLines(2);
        status.setFont(Some(&NSFont::systemFontOfSize(
            NSFont::smallSystemFontSize(),
        )));
        status.setTextColor(Some(&NSColor::secondaryLabelColor()));
        status.setAccessibilityIdentifier(Some(&text("status")));
        let line = NSBox::new(mtm);
        line.setBoxType(NSBoxType::Separator);
        line.setAccessibilityElement(false);
        let footer = Self {
            line,
            status,
            cancel: button("Cancel", CANCEL, "cancel"),
            back: button("", BACK, "back"),
            forward: button("", FORWARD, "forward"),
            finish: button("", FINISH, "finish"),
        };
        content.addSubview(&footer.line);
        content.addSubview(&footer.status);
        for button in [
            &footer.cancel,
            &footer.back,
            &footer.forward,
            &footer.finish,
        ] {
            content.addSubview(button);
        }
        footer
    }

    fn apply_editor(&self, editor: &arcforge_form::Editor) {
        self.back.setHidden(true);
        self.forward.setHidden(true);
        self.finish.setTitle(&text("Save"));
        self.finish.setEnabled(editor.can_save);
        self.finish.setKeyEquivalent(&text("\r"));
        self.status.setStringValue(&text(&editor.status));
        self.status.setToolTip(Some(&text(&editor.status)));
    }

    fn apply(&self, form: &Form, assistant: &Assistant) {
        let next = form.next_page();
        let detail = form.detail_button();
        self.back.setHidden(assistant.question.is_some());
        self.forward.setHidden(form.brief().is_some());
        for (button, title, enabled) in [
            (
                &self.back,
                detail.map_or(assistant.back.as_str(), |(text, _)| text),
                (detail.is_some() || form.page > 0) && !assistant.locked,
            ),
            (
                &self.forward,
                &assistant.forward,
                next.is_some() && !assistant.locked,
            ),
            (&self.finish, &assistant.finish, assistant.can_finish),
        ] {
            if button.title().to_string() != title {
                button.setTitle(&text(title));
            }
            if button.isEnabled() != enabled {
                button.setEnabled(enabled);
            }
        }
        // Return presses the button that goes on, and on the last page the
        // one that does the work.
        let (default, other) = if next.is_some() {
            (&self.forward, &self.finish)
        } else {
            (&self.finish, &self.forward)
        };
        if default.keyEquivalent().to_string() != "\r" {
            other.setKeyEquivalent(&text(""));
            default.setKeyEquivalent(&text("\r"));
        }
        if self.status.stringValue().to_string() != assistant.status {
            self.status.setStringValue(&text(&assistant.status));
            // The line is cut after two lines.
            self.status.setToolTip(Some(&text(&assistant.status)));
        }
    }

    /// Lay the buttons out over the bottom of `width` by `height`. Returns
    /// the height that is left for the page.
    fn lay_out(&self, width: f64, height: f64) -> f64 {
        let tall = self.finish.intrinsicContentSize().height;
        let top = height - FOOTER_MARGIN - tall;
        let mut right = width - FOOTER_MARGIN;
        for button in [&self.finish, &self.forward, &self.back] {
            if button.isHidden() {
                continue;
            }
            let wide = button.intrinsicContentSize().width.max(LEAST_BUTTON).ceil();
            place(button, rect(right - wide, top, wide, tall));
            right -= wide + BETWEEN_BUTTONS;
        }
        let cancel = self.cancel.intrinsicContentSize().width.max(LEAST_BUTTON);
        place(&self.cancel, rect(FOOTER_MARGIN, top, cancel, tall));
        let left = FOOTER_MARGIN + cancel + BETWEEN_BUTTONS;
        let room = (right - left).max(0.0);
        // A narrow assistant can leave only a few letters between
        // Cancel and Back. Keep the buttons still and give longer
        // messages the full width of the page above them.
        let edge = if self.status.intrinsicContentSize().width > room {
            let across = (width - 2.0 * FOOTER_MARGIN).max(0.0);
            let text = text_size(&self.status, across).height;
            let y = top - BETWEEN_BUTTONS - text;
            place(&self.status, rect(FOOTER_MARGIN, y, across, text));
            y - BETWEEN_BUTTONS
        } else {
            let text = text_size(&self.status, room).height;
            let middle = top + ((tall - text) / 2.0).round();
            place(&self.status, rect(left, middle, room, text));
            top - FOOTER_MARGIN + 4.0
        };
        self.line.setFrame(rect(0.0, edge, width, 1.0));
        edge
    }
}

impl FormHost {
    /// The title, the search hint and the list of pages.
    pub(super) fn refresh_frame(
        &self,
        root: &Root,
        form: &Form,
        page: &Page,
        place: Option<usize>,
        subtitle: &str,
    ) {
        let window = self.window();
        // A window with pages is named after its page, as System Settings is.
        let title = match root.kind {
            Kind::Pages => &page.title,
            Kind::Page | Kind::Table | Kind::Assistant | Kind::Brief => &form.title,
        };
        if window.title().to_string() != *title {
            window.setTitle(&text(title));
        }
        if window.subtitle().to_string() != subtitle {
            window.setSubtitle(&text(subtitle));
        }
        if let Some(field) = &root.search
            && field
                .placeholderString()
                .is_none_or(|hint| hint.to_string() != form.search_hint)
        {
            let hint = text(&form.search_hint);
            field.setPlaceholderString(Some(&hint));
            field.setAccessibilityLabel(Some(&hint));
        }
        if let (Some(footer), Some(assistant)) = (&root.footer, &form.assistant) {
            footer.apply(form, assistant);
            root.content.setNeedsLayout(true);
        }
        if let (Some(footer), Some(editor)) = (&root.footer, &form.editor) {
            footer.apply_editor(editor);
            root.content.setNeedsLayout(true);
        }
        let Some(sidebar) = &root.sidebar else {
            return;
        };
        let pages: Vec<_> = form
            .pages
            .iter()
            .map(|page| (page.title.clone(), page.state.clone(), page.symbol))
            .collect();
        if *sidebar.pages.borrow() != pages {
            sidebar.pages.replace(pages);
            sidebar.table.reloadData();
        }
        let open = form.assistant.as_ref().is_none_or(|it| !it.locked);
        if sidebar.table.isEnabled() != open {
            sidebar.table.setEnabled(open);
        }
        // No page is selected beside the results, so a click on any page
        // goes there.
        sidebar.table.setAllowsEmptySelection(place.is_none());
        if let Some(index) = place {
            if sidebar.table.selectedRow() != index as isize {
                select_row(&sidebar.table, Some(index));
                sidebar.table.scrollRowToVisible(index as isize);
            }
        } else {
            // SAFETY: nil is a valid sender.
            unsafe { sidebar.table.deselectAll(None) };
        }
    }

    /// Lay the page out for the size of its scroll view.
    pub(super) fn lay_out_content(&self) {
        let (Some(root), Some(shown)) = (self.root(), self.shown()) else {
            return;
        };
        let mut bounds = root.content.bounds();
        let top = root.content.safeAreaInsets().top;
        if let Some(footer) = &root.footer {
            bounds.size.height = footer.lay_out(bounds.size.width, bounds.size.height);
        }
        if root.scroll.frame() != bounds {
            root.scroll.setFrame(bounds);
        }
        let height = (bounds.size.height - top).max(0.0);
        // A scroller that takes space appears or goes with the height of
        // the page, which follows its width.
        for _ in 0..2 {
            let width = root.scroll.contentSize().width;
            let used = shown.lay_out(width, height, top > 0.0 && root.sidebar.is_some());
            let size = NSSize::new(width, used.max(height));
            if root.document.frame().size != size {
                root.document.setFrameSize(size);
            }
            if root.scroll.contentSize().width == width {
                break;
            }
        }
    }

    fn lay_out_sidebar(&self) {
        let Some(root) = self.root() else {
            return;
        };
        let Some(sidebar) = &root.sidebar else {
            return;
        };
        let bounds = sidebar.view.bounds();
        let top = sidebar.view.safeAreaInsets().top;
        let Some(search) = &root.search else {
            // The steps have no search field over them.
            let top = top.max(SIDEBAR_MARGIN);
            let height = (bounds.size.height - top).max(0.0);
            sidebar
                .scroll
                .setFrame(rect(0.0, top, bounds.size.width, height));
            sidebar.table.sizeLastColumnToFit();
            return;
        };
        let height = search.intrinsicContentSize().height;
        let width = (bounds.size.width - 2.0 * SIDEBAR_MARGIN).max(0.0);
        search.setFrame(rect(SIDEBAR_MARGIN, top, width, height));
        let list = top + height + SIDEBAR_MARGIN;
        sidebar.scroll.setFrame(rect(
            0.0,
            list,
            bounds.size.width,
            (bounds.size.height - list).max(0.0),
        ));
        sidebar.table.sizeLastColumnToFit();
    }

    /// The views around the page, for the kind of the current form.
    pub(super) fn build_root(&self) {
        let mtm = self.mtm();
        let window = self.window();
        let kind = Kind::of(&self.form());
        let (first, least) = kind.sizes();
        let reused = self.root().is_some();
        let old = window.frame();
        if reused {
            // The next lines must not change the saved frame of the old kind.
            window.setFrameAutosaveName(&text(""));
        }
        let size = if reused {
            // More Options adds a sidebar and another button. AppKit
            // accepts a programmatic size below the new content minimum.
            let current = window.contentRectForFrameRect(window.frame()).size;
            NSSize::new(
                current.width.max(least.width),
                current.height.max(least.height),
            )
        } else {
            first
        };
        if let Some(old) = window.contentView() {
            self.ivars().retired.borrow_mut().push(old);
        }

        let content = AreaView::new(self, Area::Content);
        let document = AreaView::new(self, Area::Document);
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), content.bounds());
        add_scroller(&scroll);
        scroll.setDrawsBackground(false);
        scroll.setBorderType(NSBorderType::NoBorder);
        scroll.setDocumentView(Some(&document));
        content.addSubview(&scroll);

        let search = matches!(kind, Kind::Pages | Kind::Table).then(|| self.search_field("search"));
        let footer = (matches!(kind, Kind::Assistant | Kind::Brief)
            || self.form().editor.is_some())
        .then(|| Footer::new(self, &content));
        let (sidebar, split) = if matches!(kind, Kind::Pages | Kind::Assistant) {
            let sidebar = self.sidebar(search.as_deref(), kind == Kind::Assistant);
            let split = split_controller(mtm, &sidebar.view, &content, size);
            window.setStyleMask(window.styleMask() | NSWindowStyleMask::FullSizeContentView);
            window.setContentViewController(Some(&split));
            let toolbar = NSToolbar::initWithIdentifier(
                NSToolbar::alloc(mtm),
                &text("org.stokaro.arcforge.form"),
            );
            toolbar.setDelegate(Some(ProtocolObject::from_ref(self)));
            toolbar.setAllowsUserCustomization(false);
            toolbar.setDisplayMode(NSToolbarDisplayMode::IconOnly);
            window.setToolbarStyle(NSWindowToolbarStyle::Unified);
            window.setToolbar(Some(&toolbar));
            (Some(sidebar), Some(split))
        } else {
            window.setToolbar(None);
            window.setContentViewController(None);
            window.setStyleMask(window.styleMask() & !NSWindowStyleMask::FullSizeContentView);
            window.setContentView(Some(&content));
            (None, None)
        };
        window.setExcludedFromWindowsMenu(matches!(
            kind,
            Kind::Pages | Kind::Assistant | Kind::Brief
        ));
        window.setContentMinSize(least);
        window.setContentSize(size);
        if reused
            && let Some(identifier) = window.identifier()
            && !identifier.is_empty()
        {
            // AppKit also applies the frame that it has under the name.
            window.setFrameAutosaveName(&kind.frame_name(&identifier.to_string()));
        }
        // Take the size, and leave the top of the window where it is. A sheet
        // stays on its owner by itself.
        if reused && window.sheetParent().is_none() {
            let size = window.frame().size;
            let origin = NSPoint::new(old.mid().x - size.width / 2.0, old.max().y - size.height);
            window.setFrameOrigin(origin);
        }
        self.ivars().root.replace(Some(Rc::new(Root {
            kind,
            search,
            sidebar,
            content,
            scroll,
            document,
            footer,
            _split: split,
        })));
    }

    pub(super) fn search_field(&self, identifier: &str) -> Retained<NSSearchField> {
        let field = NSSearchField::new(self.mtm());
        field.setSendsSearchStringImmediately(true);
        field.setAccessibilityIdentifier(Some(&text(identifier)));
        // SAFETY: The host outlives the window's use of the field, AppKit
        // holds both weakly, and the action takes one NSSearchField sender.
        unsafe {
            NSSearchField::setDelegate(&field, Some(ProtocolObject::from_ref(self)));
            field.setTarget(Some(self));
            field.setAction(Some(sel!(formSearch:)));
        }
        field
    }

    /// The list of pages, as a source list.
    fn sidebar(&self, search: Option<&NSSearchField>, steps: bool) -> Sidebar {
        let mtm = self.mtm();
        let view = AreaView::new(self, Area::Sidebar);
        let frame = rect(0.0, 0.0, SIDEBAR_WIDTH, 300.0);
        let table = FormTable::new(self, frame);
        table.setTag(PAGES_TAG);
        table.setHeaderView(None);
        table.setStyle(NSTableViewStyle::SourceList);
        table.setRowSizeStyle(NSTableViewRowSizeStyle::Default);
        table.setAllowsMultipleSelection(false);
        if steps {
            table.setRowSizeStyle(NSTableViewRowSizeStyle::Custom);
            table.setRowHeight(STEP_HEIGHT);
        }
        table.setAccessibilityLabel(Some(&text(if steps { "Steps" } else { "Pages" })));
        table.setAccessibilityIdentifier(Some(&text("pages")));
        let column = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &text("page"));
        table.addTableColumn(&column);
        // SAFETY: The host implements both protocols for this table and
        // outlives the window's use of it; AppKit holds it weakly.
        unsafe {
            table.setDataSource(Some(ProtocolObject::from_ref(self)));
            table.setDelegate(Some(ProtocolObject::from_ref(self)));
        }
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), frame);
        add_scroller(&scroll);
        scroll.setDrawsBackground(false);
        scroll.setBorderType(NSBorderType::NoBorder);
        scroll.setDocumentView(Some(&table));
        if let Some(search) = search {
            view.addSubview(search);
        }
        view.addSubview(&scroll);
        Sidebar {
            view,
            scroll,
            table,
            pages: RefCell::new(Vec::new()),
        }
    }

    /// A row of the list of pages: its symbol and its title.
    pub(super) fn page_cell(&self, table: &NSTableView, row: usize) -> Option<Retained<NSView>> {
        let mtm = self.mtm();
        let form = self.form();
        let page = form.pages.get(row)?;
        let cell = NSTableCellView::initWithFrame(
            NSTableCellView::alloc(mtm),
            rect(0.0, 0.0, SIDEBAR_WIDTH, table.rowHeight()),
        );
        let title = NSTextField::labelWithString(&text(&page.title), mtm);
        title.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        title.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        let image =
            NSImage::imageWithSystemSymbolName_accessibilityDescription(&text(page.symbol), None)
                .map(|image| NSImageView::imageViewWithImage(&image, mtm));
        // The title says it. VoiceOver would add the name of the symbol.
        if let Some(cell) = image.as_ref().and_then(|image| image.cell()) {
            cell.setAccessibilityElement(false);
        }
        if form.assistant.is_some() {
            return Some(step_cell(&cell, &title, image.as_deref(), &page.state));
        }
        // SAFETY: The cell retains both views as its subviews and lays them
        // out for the list's row size.
        unsafe {
            if let Some(image) = &image {
                image.setFrame(rect(2.0, 4.0, 20.0, 20.0));
                cell.addSubview(image);
                cell.setImageView(Some(image));
            }
            title.setFrame(rect(28.0, 5.0, SIDEBAR_WIDTH - 32.0, 17.0));
            cell.addSubview(&title);
            cell.setTextField(Some(&title));
        }
        Some(Retained::into_super(cell))
    }
}

/// The name of a step, and under it what was chosen there.
fn step_cell(
    cell: &NSTableCellView,
    title: &NSTextField,
    image: Option<&NSImageView>,
    state: &str,
) -> Retained<NSView> {
    let detail = NSTextField::labelWithString(&text(state), cell.mtm());
    detail.setFont(Some(&NSFont::systemFontOfSize(
        NSFont::smallSystemFontSize(),
    )));
    detail.setTextColor(Some(&NSColor::secondaryLabelColor()));
    detail.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    detail.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    let wide = SIDEBAR_WIDTH - 36.0;
    detail.setFrame(rect(30.0, 5.0, wide, 14.0));
    title.setFrame(rect(30.0, 20.0, wide, 17.0));
    // SAFETY: The cell retains these views as its subviews.
    unsafe {
        if let Some(image) = image {
            image.setFrame(rect(2.0, 11.0, 20.0, 20.0));
            cell.addSubview(image);
            cell.setImageView(Some(image));
        }
        cell.addSubview(title);
        cell.addSubview(&detail);
        cell.setTextField(Some(title));
    }
    view(cell)
}

/// A split view with the source list at its fixed width beside the page.
fn split_controller(
    mtm: MainThreadMarker,
    sidebar: &NSView,
    content: &NSView,
    size: NSSize,
) -> Retained<NSSplitViewController> {
    let controller = |view: &NSView| {
        let controller = NSViewController::new(mtm);
        controller.setView(view);
        controller
    };
    let list = NSSplitViewItem::sidebarWithViewController(&controller(sidebar));
    list.setMinimumThickness(SIDEBAR_WIDTH);
    list.setMaximumThickness(SIDEBAR_WIDTH);
    list.setCanCollapse(false);
    let page = NSSplitViewItem::splitViewItemWithViewController(&controller(content));
    let split = NSSplitViewController::new(mtm);
    split.addSplitViewItem(&list);
    split.addSplitViewItem(&page);
    split.view().setFrameSize(size);
    split
}

pub(super) fn toolbar_items() -> Retained<NSArray<NSToolbarItemIdentifier>> {
    // SAFETY: AppKit exports this constant from macOS 11.
    let separator = unsafe { NSToolbarSidebarTrackingSeparatorItemIdentifier };
    NSArray::from_slice(&[separator])
}
