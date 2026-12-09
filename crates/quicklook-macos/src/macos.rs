//! Audited AppKit and Quick Look boundary of the extension. See ../README.md.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::ffi::{CString, c_char, c_int};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr;
use std::rc::Rc;
use std::time::Instant;

use std::sync::Arc;

use arcforge_core::archive::{
    ArchivePreviewModel, PreviewFailure, PreviewOutcome, PreviewRequests, PreviewState,
    PreviewTicket,
};
use block2::{Block, RcBlock};
use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier, MainThreadBound};
use objc2::rc::{Allocated, Retained, Weak};
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class,
    extern_protocol, msg_send, sel,
};
use objc2_app_kit::{
    NSAccessibility, NSBox, NSBoxType, NSButton, NSColor, NSControlSize, NSControlStateValueOff,
    NSControlStateValueOn, NSControlTextEditingDelegate, NSFont, NSFontWeightRegular,
    NSFontWeightSemibold, NSImage, NSImageScaling, NSImageSymbolConfiguration, NSImageSymbolScale,
    NSImageView, NSLayoutAttribute, NSLayoutConstraint, NSLineBreakMode, NSMenu, NSMenuItem,
    NSOutlineView, NSOutlineViewDataSource, NSOutlineViewDelegate, NSProgressIndicator,
    NSProgressIndicatorStyle, NSResponder, NSRunningApplication, NSScrollView, NSStackView,
    NSStackViewDistribution, NSStackViewGravity, NSTableCellView, NSTableColumn,
    NSTableColumnResizingOptions, NSTableViewColumnAutoresizingStyle, NSTableViewDataSource,
    NSTableViewDelegate, NSTableViewStyle, NSTextAlignment, NSTextField,
    NSUserInterfaceItemIdentification, NSUserInterfaceLayoutOrientation, NSView, NSViewController,
    NSWorkspace, NSWorkspaceOpenConfiguration,
};
use objc2_foundation::{
    NSArray, NSBundle, NSByteCountFormatter, NSByteCountFormatterCountStyle,
    NSByteCountFormatterUnits, NSCoder, NSDate, NSDateFormatter, NSDateFormatterStyle,
    NSEdgeInsets, NSError, NSHomeDirectory, NSMutableIndexSet, NSNotification, NSNumber,
    NSNumberFormatter, NSNumberFormatterStyle, NSObject, NSSize, NSString, NSTimeZone, NSURL,
    NSUnderlyingErrorKey, NSUserDefaults,
};
use objc2_uniform_type_identifiers::UTType;

use crate::columns::{Column, ItemKind, Settings, item_kind, name_width_to_fill};
use crate::load::{load, shown_diagnostic};
use crate::outline::{Expansion, VisibleTree, is_folder};
use crate::text::{self, CivilTime, DateStyle, Formats, StateMessage};

#[cfg(feature = "render-scenes")]
pub(crate) mod render;

// QLPreviewingController lives in QuickLookUI. Linking it registers the
// protocol, which the controller class adopts below.
#[link(name = "QuickLookUI", kind = "framework")]
unsafe extern "C" {}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {
    /// The app extension entry point. It connects to the host and runs the
    /// main run loop; Xcode makes it the entry symbol of extension targets.
    fn NSExtensionMain(argc: c_int, argv: *mut *mut c_char) -> c_int;
}

unsafe extern "C" {
    /// libSystem's syslog(3). The unified log keeps its text readable,
    /// where NSLog's text is redacted as private.
    fn syslog(priority: c_int, format: *const c_char, ...);
}

const LOG_USER_NOTICE: c_int = (1 << 3) | 5;

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    /// LaunchServices' kind string for a file type or extension: Finder's
    /// Kind, such as "Plain Text Document" where the content type's own
    /// description is "text". Deprecated since macOS 10.10, and still the
    /// only interface that gives Finder's string without a file on disk.
    /// The string follows the Create rule; `CFStringRef` is toll-free
    /// bridged to `NSString`.
    fn LSCopyKindStringForTypeInfo(
        in_type: u32,
        in_creator: u32,
        in_extension: *const NSString,
        out_kind_string: *mut *mut NSString,
    ) -> i32;
}

/// HFS file types LaunchServices names: a folder, and an alias, which is
/// what Finder calls a symbolic link in Kind.
const FOLDER_FILE_TYPE: u32 = u32::from_be_bytes(*b"fold");
const ALIAS_FILE_TYPE: u32 = u32::from_be_bytes(*b"alis");
const UNKNOWN: u32 = 0;

/// Record a lifecycle step in the unified log, where Console and
/// `log show --predicate 'process == "arcforge-quicklook"'` find it. Steps
/// carry request numbers, states and counts, never file names or paths.
fn log(message: &str) {
    let Ok(text) = CString::new(format!("ArcForge Quick Look: {message}")) else {
        return;
    };
    // SAFETY: The format has exactly one %s conversion, matched by one
    // NUL-terminated string that outlives the call.
    unsafe { syslog(LOG_USER_NOTICE, c"%s".as_ptr(), text.as_ptr()) };
}

extern_protocol!(
    #[allow(
        clippy::missing_safety_doc,
        reason = "objc2's protocol macro obscures the documented safety contract"
    )]
    /// The public QuickLookUI protocol of a view-based preview controller.
    ///
    /// # Safety
    /// Quick Look calls the selector once, on the main thread, before it
    /// presents the controller; the handler must be called exactly once.
    unsafe trait QLPreviewingController: NSObjectProtocol + MainThreadOnly {
        #[optional]
        #[unsafe(method(preparePreviewOfFileAtURL:completionHandler:))]
        #[unsafe(method_family = none)]
        fn prepare_preview_of_file(&self, url: &NSURL, handler: &Block<dyn Fn(*mut NSError)>);
    }
);

/// Default keys in the extension's own (sandbox container) domain.
const COLUMNS_KEY: &str = "Columns";
const SHOW_HIDDEN_KEY: &str = "ShowHiddenItems";
const EXPAND_FOLDERS_KEY: &str = "ExpandFolders";
/// "Folders start expanded" opens every folder only for outlines up to
/// this many rows, so a large archive does not stall the first display.
const EXPAND_ALL_LIMIT: usize = 5_000;
const ICON_SIZE: f64 = 16.0;
const ROW_HEIGHT: f64 = 20.0;
const LOCK_TAG: isize = 0x0a5c;
const PREFERRED_SIZE: NSSize = NSSize::new(760.0, 480.0);

pub fn run() -> ! {
    // Classes defined in Rust are registered on first use. The host looks
    // the principal class up by name, so register both before handing the
    // process over.
    let _ = PreviewController::class();
    let _ = Node::class();
    let arguments: Vec<CString> = std::env::args_os()
        .map(|argument| CString::new(argument.as_bytes()).unwrap_or_default())
        .collect();
    let mut argv: Vec<*mut c_char> = arguments
        .iter()
        .map(|argument| argument.as_ptr().cast_mut())
        .chain(std::iter::once(ptr::null_mut()))
        .collect();
    let argc = c_int::try_from(arguments.len()).unwrap_or(0);
    // SAFETY: argv is a null-terminated array of `argc` NUL-terminated
    // strings, alive for the whole call because NSExtensionMain only
    // returns when the process ends.
    let status = unsafe { NSExtensionMain(argc, argv.as_mut_ptr()) };
    std::process::exit(status)
}

/// One outline item per model node. NSOutlineView retains the items it
/// shows (`stronglyReferencesItems` is YES since macOS 10.12), but it finds
/// an item again by identity: expansion, selection and `rowForItem` after a
/// reload need the same object, so the controller keeps one per node.
struct NodeIvars {
    index: usize,
}

define_class!(
    // SAFETY: NSObject has no subclass invariants; this class has no Drop.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "ArcForgeQuickLookNode"]
    #[ivars = NodeIvars]
    struct Node;

    unsafe impl NSObjectProtocol for Node {}
);

impl Node {
    fn new(index: usize, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(NodeIvars { index });
        // SAFETY: NSObject's init on an allocated instance with ivars set.
        unsafe { msg_send![super(this), init] }
    }
}

struct Views {
    outline: Retained<NSOutlineView>,
    scroll: Retained<NSScrollView>,
    message: Retained<NSStackView>,
    spinner: Retained<NSProgressIndicator>,
    title: Retained<NSTextField>,
    detail: Retained<NSTextField>,
    /// Open in ArcForge under a message the application can act on.
    action: Retained<NSButton>,
    summary: Retained<NSTextField>,
    hidden: Retained<NSButton>,
    open: Retained<NSButton>,
    columns: Vec<(Column, Retained<NSTableColumn>)>,
    header_menu: Retained<NSMenu>,
}

impl Drop for Views {
    /// AppKit may outlive the controller briefly while the host tears the
    /// view down; leave no data source, delegate or target pointing at it.
    fn drop(&mut self) {
        log("preview closed");
        // SAFETY: Clearing the outline's delegate slots is always allowed.
        unsafe {
            self.outline.setDataSource(None);
            self.outline.setDelegate(None);
            self.hidden.setTarget(None);
            self.open.setTarget(None);
            self.action.setTarget(None);
        }
        for item in self.header_menu.itemArray() {
            // SAFETY: Clearing a menu item's weak target.
            unsafe { item.setTarget(None) };
        }
    }
}

struct ControllerIvars {
    /// The only strong reference: tickets hold it weakly, so dropping the
    /// controller cancels its load and makes any late result stale.
    requests: Arc<PreviewRequests>,
    url: RefCell<Option<Retained<NSURL>>>,
    model: RefCell<Rc<ArchivePreviewModel>>,
    diagnostic: RefCell<Option<String>>,
    tree: RefCell<Rc<VisibleTree>>,
    show_hidden: Cell<bool>,
    expansion: RefCell<Expansion>,
    /// Set while the outline reloads, so its own expand and collapse
    /// notifications do not change the remembered expansion.
    reloading: Cell<bool>,
    items: RefCell<Vec<Option<Retained<Node>>>>,
    settings: RefCell<Settings>,
    views: OnceCell<Views>,
    formats: NativeFormats,
    /// The widest date of each style, measured once with the cell font.
    date_widths: OnceCell<[f64; 3]>,
    icons: RefCell<HashMap<String, Retained<NSImage>>>,
}

impl ControllerIvars {
    fn new() -> Self {
        let settings = read_settings();
        Self {
            requests: PreviewRequests::new(),
            url: RefCell::default(),
            model: RefCell::new(Rc::new(ArchivePreviewModel::loading())),
            diagnostic: RefCell::default(),
            tree: RefCell::default(),
            show_hidden: Cell::new(settings.show_hidden),
            expansion: RefCell::default(),
            reloading: Cell::new(false),
            items: RefCell::default(),
            settings: RefCell::new(settings),
            views: OnceCell::new(),
            formats: NativeFormats::new(),
            date_widths: OnceCell::new(),
            icons: RefCell::default(),
        }
    }
}

define_class!(
    // SAFETY: NSViewController may be subclassed. Both designated
    // initializers are overridden, so the Rust ivars are always set before
    // any other method runs. The class has no custom Drop; its ivars cancel
    // the background load and detach AppKit callbacks when dropped.
    #[unsafe(super(NSViewController, objc2_app_kit::NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ArcForgeQuickLookPreviewController"]
    #[ivars = ControllerIvars]
    struct PreviewController;

    impl PreviewController {
        #[unsafe(method_id(initWithNibName:bundle:))]
        fn init_with_nib(
            this: Allocated<Self>,
            nib: Option<&NSString>,
            bundle: Option<&NSBundle>,
        ) -> Option<Retained<Self>> {
            let this = this.set_ivars(ControllerIvars::new());
            // SAFETY: The designated initializer of the superclass, with
            // the arguments Quick Look passed.
            unsafe { msg_send![super(this), initWithNibName: nib, bundle: bundle] }
        }

        #[unsafe(method_id(initWithCoder:))]
        fn init_with_coder(this: Allocated<Self>, coder: &NSCoder) -> Option<Retained<Self>> {
            let this = this.set_ivars(ControllerIvars::new());
            // SAFETY: The other designated initializer of the superclass.
            unsafe { msg_send![super(this), initWithCoder: coder] }
        }

        /// The view is built in code; there is no nib to load.
        #[unsafe(method(loadView))]
        fn load_view(&self) {
            // The first step Quick Look asks of the extension's own code: a
            // preview that logs nothing at all never reached it.
            log("building the view");
            let root = self.build_view();
            self.setView(&root);
            self.setPreferredContentSize(PREFERRED_SIZE);
            self.show_model();
        }

        #[unsafe(method(viewDidAppear))]
        fn view_did_appear(&self) {
            // SAFETY: Forwarding the override to NSViewController.
            let _: () = unsafe { msg_send![super(self), viewDidAppear] };
            let _ = self.focus_outline();
        }

        // SAFETY: Target-action of the Show Hidden Items checkbox.
        #[unsafe(method(toggleHiddenItems:))]
        fn toggle_hidden_items(&self, sender: &NSButton) {
            self.ivars().show_hidden.set(sender.state() == NSControlStateValueOn);
            self.reload_outline();
        }

        // SAFETY: Target-action of the Open in ArcForge button.
        #[unsafe(method(openInArcForge:))]
        fn open_in_arcforge(&self, _sender: &NSButton) {
            self.open_in_app();
        }

        // SAFETY: Target-action of the column items in the header menu,
        // whose tags are indices into Column::ALL.
        #[unsafe(method(toggleColumn:))]
        fn toggle_column(&self, sender: &NSMenuItem) {
            let Some(column) = usize::try_from(sender.tag()).ok().and_then(|tag| Column::ALL.get(tag)) else {
                return;
            };
            self.ivars().settings.borrow_mut().toggle(*column);
            self.apply_columns();
            save_columns(&self.ivars().settings.borrow());
        }
    }

    unsafe impl NSObjectProtocol for PreviewController {}

    unsafe impl QLPreviewingController for PreviewController {
        #[unsafe(method(preparePreviewOfFileAtURL:completionHandler:))]
        fn prepare_preview_of_file(&self, url: &NSURL, handler: &Block<dyn Fn(*mut NSError)>) {
            self.prepare(url);
            // The view shows its own loading state, so the host can present
            // it at once, as Apple asks; see README.md.
            handler.call((ptr::null_mut(),));
        }
    }

    unsafe impl NSOutlineViewDataSource for PreviewController {
        #[unsafe(method(outlineView:numberOfChildrenOfItem:))]
        fn number_of_children(&self, _outline: &NSOutlineView, item: Option<&AnyObject>) -> isize {
            let tree = self.ivars().tree.borrow();
            isize::try_from(tree.children(node_index(item)).len()).unwrap_or(isize::MAX)
        }

        #[unsafe(method_id(outlineView:child:ofItem:))]
        fn child(&self, _outline: &NSOutlineView, index: isize, item: Option<&AnyObject>) -> Retained<AnyObject> {
            let child = usize::try_from(index).ok().and_then(|index| {
                self.ivars().tree.borrow().children(node_index(item)).get(index).copied()
            });
            // NSOutlineView only asks for indices below the child count; an
            // out-of-range request gets an inert item for node 0's slot.
            Retained::into_super(Retained::into_super(self.item(child.unwrap_or(0))))
        }

        #[unsafe(method(outlineView:isItemExpandable:))]
        fn is_expandable(&self, _outline: &NSOutlineView, item: &AnyObject) -> bool {
            node_index(Some(item)).is_some_and(|index| {
                self.ivars().model.borrow().nodes.get(index).is_some_and(is_folder)
            })
        }
    }

    // SAFETY: The outline is never edited; no text-editing callback is used.
    unsafe impl NSControlTextEditingDelegate for PreviewController {}

    unsafe impl NSTableViewDelegate for PreviewController {}

    unsafe impl NSOutlineViewDelegate for PreviewController {
        #[unsafe(method_id(outlineView:viewForTableColumn:item:))]
        fn view_for_item(
            &self,
            outline: &NSOutlineView,
            column: Option<&NSTableColumn>,
            item: &AnyObject,
        ) -> Option<Retained<NSView>> {
            self.view_for_column(outline, column, item)
        }

        #[unsafe(method_id(outlineView:typeSelectStringForTableColumn:item:))]
        fn type_select_string(
            &self,
            _outline: &NSOutlineView,
            column: Option<&NSTableColumn>,
            item: &AnyObject,
        ) -> Option<Retained<NSString>> {
            self.type_select(column, item)
        }

        #[unsafe(method(outlineViewItemDidExpand:))]
        fn item_did_expand(&self, notification: &NSNotification) {
            if let Some(index) = notified_index(notification) {
                self.expanded(index);
            }
        }

        /// Name takes up a panel resize and the user drags the others;
        /// either way the date style may have to change.
        #[unsafe(method(outlineViewColumnDidResize:))]
        fn column_did_resize(&self, _notification: &NSNotification) {
            self.update_date_style();
        }

        #[unsafe(method(outlineViewItemDidCollapse:))]
        fn item_did_collapse(&self, notification: &NSNotification) {
            if self.ivars().reloading.get() {
                return;
            }
            if let Some(index) = notified_index(notification)
                && let Some(node) = self.ivars().model.borrow().nodes.get(index)
            {
                self.ivars().expansion.borrow_mut().collapsed(&node.id);
            }
        }
    }

    unsafe impl NSTableViewDataSource for PreviewController {}
);

/// The node index of an outline item, or `None` for the root.
fn node_index(item: Option<&AnyObject>) -> Option<usize> {
    item.and_then(|item| item.downcast_ref::<Node>())
        .map(|node| node.ivars().index)
}

/// The item of an NSOutlineView expand or collapse notification.
fn notified_index(notification: &NSNotification) -> Option<usize> {
    let info = notification.userInfo()?;
    let key = NSString::from_str("NSObject");
    // The documented user-info key of the outline notifications; the value
    // is the item, checked by downcast in node_index.
    let item = info.objectForKey(&key)?;
    node_index(Some(&item))
}

impl PreviewController {
    fn prepare(&self, url: &NSURL) {
        // Building the view first lets a load that fails at once show its
        // state in the presented view.
        let _ = self.view();
        *self.ivars().url.borrow_mut() = Some(url.retain());
        // A new request cancels the previous one, if Quick Look ever asks
        // the same controller twice.
        let ticket = self.ivars().requests.begin();
        let Some(path) = url.to_file_path() else {
            self.ivars().requests.close();
            self.finish(
                ArchivePreviewModel::unavailable(PreviewFailure::Unreadable),
                Some("Quick Look did not supply a file URL.".into()),
            );
            return;
        };
        self.start(path, ticket);
    }

    fn start(&self, path: PathBuf, ticket: PreviewTicket) {
        log(&format!(
            "preparing request {}, version {}",
            ticket.generation(),
            bundle_version()
        ));
        let started = Instant::now();
        *self.ivars().model.borrow_mut() = Rc::new(ArchivePreviewModel::loading());
        *self.ivars().diagnostic.borrow_mut() = None;
        self.show_model();
        let controller = MainThreadBound::new(Weak::from_retained(&self.retain()), self.mtm());
        let spawned = std::thread::Builder::new()
            .name("arcforge-quicklook-load".into())
            .spawn(move || {
                let outcome = load(path, &ticket);
                DispatchQueue::main().exec_async(move || {
                    let Some(mtm) = MainThreadMarker::new() else {
                        return;
                    };
                    match controller.get(mtm).load() {
                        Some(controller) => controller.deliver(&ticket, outcome, started),
                        None => log(&format!(
                            "dropped request {}: the preview was closed",
                            ticket.generation()
                        )),
                    }
                });
            });
        if let Err(error) = spawned {
            self.ivars().requests.close();
            self.finish(
                ArchivePreviewModel::unavailable(PreviewFailure::Unreadable),
                Some(format!("The preview could not start loading: {error}")),
            );
        }
    }

    /// Apply a background result only while its request is still current,
    /// checked here on the main thread, right before applying it.
    fn deliver(&self, ticket: &PreviewTicket, outcome: PreviewOutcome, started: Instant) {
        let Some(outcome) = ticket.accept(outcome) else {
            log(&format!(
                "dropped request {}: no longer current",
                ticket.generation()
            ));
            return;
        };
        // One result per request: a second delivery would be stale.
        self.ivars().requests.close();
        let state = outcome.model.state;
        let rows = outcome.model.nodes.len();
        self.finish(outcome.model, outcome.diagnostic);
        log(&format!(
            "showing request {}: state {state:?}, {rows} rows, {} ms, focus {}",
            ticket.generation(),
            started.elapsed().as_millis(),
            self.focus_outline()
        ));
    }

    /// Give the outline the keyboard, as Finder's list does, when it is
    /// shown and the view is in a window; say where the focus went.
    fn focus_outline(&self) -> &'static str {
        let Some(views) = self.ivars().views.get() else {
            return "none (no view)";
        };
        if views.scroll.isHidden() {
            return "none (message shown)";
        }
        let Some(window) = self.view().window() else {
            return "none (no window yet)";
        };
        if !window.makeFirstResponder(Some(&views.outline)) {
            return "refused";
        }
        let first = window.firstResponder();
        let outline: &NSResponder = &views.outline;
        if first
            .as_deref()
            .is_some_and(|first| ptr::eq(first, outline))
        {
            "outline"
        } else {
            "elsewhere"
        }
    }

    fn finish(&self, model: ArchivePreviewModel, diagnostic: Option<String>) {
        let rows = model.nodes.len();
        *self.ivars().model.borrow_mut() = Rc::new(model);
        *self.ivars().diagnostic.borrow_mut() = diagnostic.as_deref().map(shown_diagnostic);
        *self.ivars().items.borrow_mut() = std::iter::repeat_with(|| None).take(rows).collect();
        *self.ivars().expansion.borrow_mut() = Expansion::default();
        self.show_model();
        let expand_all = self.ivars().settings.borrow().expand_folders && rows <= EXPAND_ALL_LIMIT;
        if expand_all && let Some(views) = self.ivars().views.get() {
            // SAFETY: A nil item with expandChildren expands every folder.
            unsafe { views.outline.expandItem_expandChildren(None, true) };
        }
    }

    /// Rebuild everything the current model and choices show.
    fn show_model(&self) {
        let Some(views) = self.ivars().views.get() else {
            return;
        };
        let model = self.ivars().model.borrow().clone();
        let show_hidden = self.ivars().show_hidden.get();
        let tree = Rc::new(VisibleTree::new(&model, show_hidden));
        *self.ivars().tree.borrow_mut() = tree.clone();
        self.reloading(|| views.outline.reloadData());
        self.show_state(views, &model, &tree);
    }

    /// Reload after the hidden-items choice changes: the same model, items,
    /// expansion and selection, by node ID.
    fn reload_outline(&self) {
        let Some(views) = self.ivars().views.get() else {
            return;
        };
        let model = self.ivars().model.borrow().clone();
        let selected = self.selected_nodes(views);
        let tree = Rc::new(VisibleTree::new(&model, self.ivars().show_hidden.get()));
        *self.ivars().tree.borrow_mut() = tree.clone();
        self.reloading(|| {
            views.outline.reloadData();
            self.reopen(views, None);
        });
        let rows = NSMutableIndexSet::new();
        for index in selected {
            let item = self.item(index);
            // SAFETY: The item is one of this controller's Node objects.
            let row = unsafe { views.outline.rowForItem(Some(&item)) };
            if let Ok(row) = usize::try_from(row) {
                rows.addIndex(row);
            }
        }
        views
            .outline
            .selectRowIndexes_byExtendingSelection(&rows, false);
        self.show_state(views, &model, &tree);
    }

    fn reloading(&self, work: impl FnOnce()) {
        let previous = self.ivars().reloading.replace(true);
        work();
        self.ivars().reloading.set(previous);
    }

    /// Expand the remembered folders among the visible children of `parent`.
    /// Each expansion reopens its own children through `expanded`.
    fn reopen(&self, views: &Views, parent: Option<usize>) {
        let reopen = {
            let model = self.ivars().model.borrow();
            let tree = self.ivars().tree.borrow();
            self.ivars()
                .expansion
                .borrow()
                .to_reopen(&model, &tree, parent)
        };
        for index in reopen {
            let item = self.item(index);
            // SAFETY: The item is one of this controller's Node objects.
            unsafe { views.outline.expandItem(Some(&item)) };
        }
    }

    fn expanded(&self, index: usize) {
        if !self.ivars().reloading.get()
            && let Some(node) = self.ivars().model.borrow().nodes.get(index)
        {
            self.ivars().expansion.borrow_mut().expanded(&node.id);
        }
        if let Some(views) = self.ivars().views.get() {
            self.reopen(views, Some(index));
        }
    }

    fn selected_nodes(&self, views: &Views) -> Vec<usize> {
        let rows = views.outline.selectedRowIndexes();
        let mut selected = Vec::new();
        let mut row = rows.firstIndex();
        while row != objc2_foundation::NSNotFound as usize {
            if let Some(index) = views
                .outline
                .itemAtRow(row as isize)
                .and_then(|item| node_index(Some(&item)))
            {
                selected.push(index);
            }
            row = rows.indexGreaterThanIndex(row);
        }
        selected
    }

    fn item(&self, index: usize) -> Retained<Node> {
        let mut items = self.ivars().items.borrow_mut();
        if items.len() <= index {
            items.resize_with(index + 1, || None);
        }
        items[index]
            .get_or_insert_with(|| Node::new(index, self.mtm()))
            .clone()
    }

    fn show_state(&self, views: &Views, model: &ArchivePreviewModel, tree: &VisibleTree) {
        let show_hidden = self.ivars().show_hidden.get();
        let message = text::state_message(model.state)
            .or_else(|| tree.all_hidden().then_some(text::ALL_HIDDEN));
        let outline_shown = matches!(
            model.state,
            PreviewState::Complete | PreviewState::Partial(_)
        ) && !tree.all_hidden();
        views.scroll.setHidden(!outline_shown);
        match message {
            Some(StateMessage {
                title,
                detail,
                busy,
                open,
            }) => {
                views.message.setHidden(false);
                // One Open in ArcForge at a time: under the message, or in
                // the bar.
                views.action.setHidden(!open);
                views.open.setHidden(open);
                views.title.setStringValue(&NSString::from_str(title));
                let diagnostic = self.ivars().diagnostic.borrow();
                let detail = text::state_detail(model.state, detail, diagnostic.as_deref());
                views.detail.setStringValue(&NSString::from_str(&detail));
                views.detail.setHidden(detail.is_empty());
                views.spinner.setHidden(!busy);
                if busy {
                    // SAFETY: Starting the indeterminate indicator; a nil sender.
                    unsafe { views.spinner.startAnimation(None) };
                } else {
                    // SAFETY: Stopping the indeterminate indicator; a nil sender.
                    unsafe { views.spinner.stopAnimation(None) };
                }
            }
            None => {
                views.message.setHidden(true);
                views.action.setHidden(true);
                views.open.setHidden(false);
                // SAFETY: Stopping the indeterminate indicator; a nil sender.
                unsafe { views.spinner.stopAnimation(None) };
            }
        }
        let summary = text::summary(model, tree, show_hidden, &self.ivars().formats);
        views.summary.setStringValue(&NSString::from_str(&summary));
        views.hidden.setEnabled(matches!(
            model.state,
            PreviewState::Complete | PreviewState::Partial(_)
        ));
        views.hidden.setState(if show_hidden {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
    }

    fn view_for_column(
        &self,
        outline: &NSOutlineView,
        column: Option<&NSTableColumn>,
        item: &AnyObject,
    ) -> Option<Retained<NSView>> {
        let column = Column::from_key(&column?.identifier().to_string())?;
        let index = node_index(Some(item))?;
        Some(self.cell(outline, column, index))
    }

    /// Type-to-select matches row names, as in Finder.
    fn type_select(
        &self,
        column: Option<&NSTableColumn>,
        item: &AnyObject,
    ) -> Option<Retained<NSString>> {
        let column = Column::from_key(&column?.identifier().to_string())?;
        if column != Column::Name {
            return None;
        }
        let index = node_index(Some(item))?;
        let model = self.ivars().model.borrow();
        Some(NSString::from_str(&model.nodes.get(index)?.label))
    }

    fn cell(&self, outline: &NSOutlineView, column: Column, index: usize) -> Retained<NSView> {
        let mtm = self.mtm();
        let identifier = NSString::from_str(column.key());
        // SAFETY: Reusable cells are plain NSTableCellViews created below
        // with this identifier; the owner is this controller.
        let reused = unsafe { outline.makeViewWithIdentifier_owner(&identifier, Some(self)) }
            .and_then(|view| view.downcast::<NSTableCellView>().ok());
        let cell = reused.unwrap_or_else(|| new_cell(column, &identifier, mtm));
        let model = self.ivars().model.borrow();
        let Some(node) = model.nodes.get(index) else {
            return Retained::into_super(cell);
        };
        let text = column.text(node, &self.ivars().formats);
        // SAFETY: The cell's text field and image view are its own subviews,
        // created in new_cell, so the unretained outlets point to live views.
        if let Some(field) = unsafe { cell.textField() } {
            let value = NSString::from_str(&text);
            field.setStringValue(&value);
        }
        if column == Column::Name {
            // SAFETY: As above.
            if let Some(image) = unsafe { cell.imageView() } {
                image.setImage(Some(&self.icon(item_kind(node))));
            }
            let encrypted = node.record.as_ref().is_some_and(|record| record.encrypted);
            // SAFETY: The lock's superview is its box, made in new_cell and
            // owned by the cell's stack.
            let lock_box = cell
                .viewWithTag(LOCK_TAG)
                .and_then(|lock| unsafe { lock.superview() });
            if let Some(lock_box) = lock_box {
                lock_box.setHidden(!encrypted);
            }
        }
        Retained::into_super(cell)
    }

    fn icon(&self, kind: ItemKind<'_>) -> Retained<NSImage> {
        let key = match kind {
            ItemKind::Folder => "folder".to_owned(),
            ItemKind::File(Some(extension)) => format!("file.{}", extension.to_lowercase()),
            ItemKind::File(None) => "file".to_owned(),
            ItemKind::Symlink => "symlink".to_owned(),
            ItemKind::Special => "item".to_owned(),
        };
        self.ivars()
            .icons
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| {
                let content_type = content_type(kind);
                NSWorkspace::sharedWorkspace().iconForContentType(&content_type)
            })
            .clone()
    }

    fn apply_columns(&self) {
        let Some(views) = self.ivars().views.get() else {
            return;
        };
        let settings = self.ivars().settings.borrow();
        for (column, table_column) in &views.columns {
            table_column.setHidden(!settings.columns.contains(column));
        }
        // Fit the shown columns to the width by resizing Name alone. With
        // every column autoresizable, sizeToFit would spread the width over
        // all of them, so measure where the columns end instead.
        if let Some((_, name)) = views
            .columns
            .iter()
            .find(|(column, _)| *column == Column::Name)
        {
            let outline = &views.outline;
            let columns_end = (0..outline.numberOfColumns())
                .map(|index| outline.rectOfColumn(index))
                .filter(|rect| rect.size.width > 0.0)
                .map(|rect| rect.origin.x + rect.size.width)
                .fold(0.0, f64::max);
            let visible = views.scroll.contentSize().width;
            name.setWidth(name_width_to_fill(
                name.width(),
                name.minWidth(),
                visible,
                columns_end,
            ));
        }
        self.update_date_style();
        for item in views.header_menu.itemArray() {
            let shown = usize::try_from(item.tag())
                .ok()
                .and_then(|tag| Column::ALL.get(tag))
                .is_some_and(|column| settings.columns.contains(column));
            item.setState(if shown {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
        }
    }

    /// Use the longest date style that fits the Date Modified column, as
    /// Finder's list view does, and redraw the column when it changes.
    fn update_date_style(&self) {
        let Some(views) = self.ivars().views.get() else {
            return;
        };
        let Some(column) = views
            .columns
            .iter()
            .find(|(column, _)| *column == Column::Modified)
            .map(|(_, column)| column)
        else {
            return;
        };
        if column.isHidden() {
            return;
        }
        let formats = &self.ivars().formats;
        let widest = *self.ivars().date_widths.get_or_init(|| {
            let field = NSTextField::labelWithString(&NSString::new(), self.mtm());
            field.setFont(Some(&NSFont::systemFontOfSize(NSFont::systemFontSize())));
            formats.widest_dates(&field)
        });
        // The cell view is as wide as the column (the outline's cell spacing
        // lies outside it), and the field sits 2 points inside the cell on
        // each side (see new_cell).
        let available = column.width() - 4.0;
        let style = text::date_style_for_width(available, widest);
        if formats.date_style.replace(style) == style {
            return;
        }
        let identifier = NSString::from_str(Column::Modified.key());
        let Ok(index) = usize::try_from(views.outline.columnWithIdentifier(&identifier)) else {
            return;
        };
        let rows = NSMutableIndexSet::new();
        for row in 0..usize::try_from(views.outline.numberOfRows()).unwrap_or(0) {
            rows.addIndex(row);
        }
        let columns = NSMutableIndexSet::new();
        columns.addIndex(index);
        views
            .outline
            .reloadDataForRowIndexes_columnIndexes(&rows, &columns);
    }

    fn open_in_app(&self) {
        let Some(url) = self.ivars().url.borrow().clone() else {
            return;
        };
        let Some(file) = url.to_file_path() else {
            log("Open in ArcForge failed: the preview has no file path");
            self.report_open_failure("The preview has no file path.");
            return;
        };
        let controller = MainThreadBound::new(Weak::from_retained(&self.retain()), self.mtm());
        // Writing the request touches the disk and the open goes to Launch
        // Services: neither runs on the main thread, so the panel never
        // waits for them.
        DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(
            DispatchQoS::UserInitiated,
        ))
        .exec_async(move || hand_over(&file, controller));
    }

    fn report_open_failure(&self, reason: &str) {
        if let Some(views) = self.ivars().views.get() {
            views.summary.setStringValue(&NSString::from_str(&format!(
                "ArcForge couldn’t open the archive. {}",
                text::sentence(reason)
            )));
        }
    }

    fn build_view(&self) -> Retained<NSView> {
        let mtm = self.mtm();
        let root = NSView::new(mtm);

        let outline = NSOutlineView::new(mtm);
        outline.setStyle(NSTableViewStyle::FullWidth);
        outline.setUsesAlternatingRowBackgroundColors(true);
        outline.setRowHeight(ROW_HEIGHT);
        outline.setAllowsMultipleSelection(true);
        outline.setColumnAutoresizingStyle(
            NSTableViewColumnAutoresizingStyle::FirstColumnOnlyAutoresizingStyle,
        );
        outline.setAccessibilityLabel(Some(&NSString::from_str("Archive contents")));
        let header_menu = NSMenu::new(mtm);
        let settings = self.ivars().settings.borrow().clone();
        let mut columns = Vec::new();
        for (tag, column) in Column::ALL.into_iter().enumerate() {
            let identifier = NSString::from_str(column.key());
            let table_column =
                NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &identifier);
            table_column.setTitle(&NSString::from_str(column.title()));
            let (width, minimum) = column.widths();
            table_column.setWidth(width);
            table_column.setMinWidth(minimum);
            // Every column resizes with the table, as in the list view the
            // open and save panels share with Finder. The first-column-only
            // style still gives a panel resize to Name alone, and a drag on
            // a divider takes its difference from the last column, so the
            // columns end at the panel's edge: no gap after narrowing one,
            // and a column can be widened without scrolling sideways.
            table_column.setResizingMask(
                NSTableColumnResizingOptions::AutoresizingMask
                    | NSTableColumnResizingOptions::UserResizingMask,
            );
            if column.right_aligned() {
                table_column
                    .headerCell()
                    .setAlignment(NSTextAlignment::Right);
            }
            table_column.setHidden(!settings.columns.contains(&column));
            outline.addTableColumn(&table_column);
            if column == Column::Name {
                // SAFETY: The outline column is unretained; the outline
                // itself holds the column after addTableColumn.
                unsafe { outline.setOutlineTableColumn(Some(&table_column)) };
            } else {
                // SAFETY: toggleColumn: is defined on this class and takes
                // the menu item as sender.
                let item = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(mtm),
                        &NSString::from_str(column.title()),
                        Some(sel!(toggleColumn:)),
                        &NSString::new(),
                    )
                };
                // SAFETY: The controller outlives the menu's use; Views clears
                // this weak target when the controller goes away.
                unsafe { item.setTarget(Some(self)) };
                item.setTag(tag as isize);
                header_menu.addItem(&item);
            }
            columns.push((column, table_column));
        }
        if let Some(header) = outline.headerView() {
            // SAFETY: The header retains its menu; Views keeps it too.
            unsafe { header.setMenu(Some(&header_menu)) };
        }
        // SAFETY: The controller implements both protocols; Views clears
        // these weak slots before the controller's state is dropped.
        unsafe {
            outline.setDataSource(Some(objc2::runtime::ProtocolObject::from_ref(self)));
            outline.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(self)));
        }

        let scroll = NSScrollView::new(mtm);
        scroll.setDocumentView(Some(&outline));
        scroll.setHasVerticalScroller(true);
        scroll.setHasHorizontalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setBorderType(objc2_app_kit::NSBorderType::NoBorder);

        let spinner = NSProgressIndicator::new(mtm);
        spinner.setStyle(NSProgressIndicatorStyle::Spinning);
        spinner.setIndeterminate(true);
        spinner.setControlSize(NSControlSize::Small);
        let title = NSTextField::wrappingLabelWithString(&NSString::new(), mtm);
        title.setFont(Some(&NSFont::systemFontOfSize_weight(
            NSFont::systemFontSize(),
            // SAFETY: Reading an AppKit font-weight constant.
            unsafe { NSFontWeightSemibold },
        )));
        title.setAlignment(NSTextAlignment::Center);
        let detail = NSTextField::wrappingLabelWithString(&NSString::new(), mtm);
        detail.setFont(Some(&NSFont::systemFontOfSize(
            NSFont::smallSystemFontSize(),
        )));
        detail.setTextColor(Some(&NSColor::secondaryLabelColor()));
        detail.setAlignment(NSTextAlignment::Center);
        let message = NSStackView::new(mtm);
        message.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        message.setAlignment(NSLayoutAttribute::CenterX);
        message.setSpacing(6.0);
        // SAFETY: openInArcForge: is defined on this class and takes the
        // button as sender; Views clears the target.
        let action = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str("Open in ArcForge"),
                Some(self),
                Some(sel!(openInArcForge:)),
                mtm,
            )
        };
        action.setEnabled(containing_app().is_some());
        action.setHidden(true);
        message.addArrangedSubview(&spinner);
        message.addArrangedSubview(&title);
        message.addArrangedSubview(&detail);
        message.addArrangedSubview(&action);
        message.setCustomSpacing_afterView(14.0, &detail);

        let separator = NSBox::new(mtm);
        separator.setBoxType(NSBoxType::Separator);

        let summary = NSTextField::labelWithString(&NSString::new(), mtm);
        summary.setFont(Some(&NSFont::systemFontOfSize(
            NSFont::smallSystemFontSize(),
        )));
        summary.setTextColor(Some(&NSColor::secondaryLabelColor()));
        summary.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        // A summary cut off at the controls shows in full on hover.
        summary.setAllowsExpansionToolTips(true);
        summary.setContentCompressionResistancePriority_forOrientation(
            1.0,
            objc2_app_kit::NSLayoutConstraintOrientation::Horizontal,
        );
        // SAFETY: toggleHiddenItems: and openInArcForge: are defined on this
        // class and take the button as sender; Views clears the targets.
        let (hidden, open) = unsafe {
            (
                NSButton::checkboxWithTitle_target_action(
                    &NSString::from_str("Show Hidden Items"),
                    Some(self),
                    Some(sel!(toggleHiddenItems:)),
                    mtm,
                ),
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str("Open in ArcForge"),
                    Some(self),
                    Some(sel!(openInArcForge:)),
                    mtm,
                ),
            )
        };
        for button in [&hidden, &open] {
            button.setControlSize(NSControlSize::Small);
            button.setFont(Some(&NSFont::systemFontOfSize(
                NSFont::smallSystemFontSize(),
            )));
        }
        open.setEnabled(containing_app().is_some());
        let bar = NSStackView::new(mtm);
        bar.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
        bar.setSpacing(12.0);
        bar.setEdgeInsets(NSEdgeInsets {
            top: 5.0,
            left: 12.0,
            bottom: 5.0,
            right: 12.0,
        });
        bar.addView_inGravity(&summary, NSStackViewGravity::Leading);
        bar.addView_inGravity(&hidden, NSStackViewGravity::Trailing);
        bar.addView_inGravity(&open, NSStackViewGravity::Trailing);

        let parts: [&NSView; 4] = [&scroll, &message, &separator, &bar];
        for view in parts {
            view.setTranslatesAutoresizingMaskIntoConstraints(false);
            root.addSubview(view);
        }
        let constraints = [
            scroll
                .topAnchor()
                .constraintEqualToAnchor(&root.topAnchor()),
            scroll
                .leadingAnchor()
                .constraintEqualToAnchor(&root.leadingAnchor()),
            scroll
                .trailingAnchor()
                .constraintEqualToAnchor(&root.trailingAnchor()),
            separator
                .topAnchor()
                .constraintEqualToAnchor(&scroll.bottomAnchor()),
            separator
                .leadingAnchor()
                .constraintEqualToAnchor(&root.leadingAnchor()),
            separator
                .trailingAnchor()
                .constraintEqualToAnchor(&root.trailingAnchor()),
            bar.topAnchor()
                .constraintEqualToAnchor(&separator.bottomAnchor()),
            bar.leadingAnchor()
                .constraintEqualToAnchor(&root.leadingAnchor()),
            bar.trailingAnchor()
                .constraintEqualToAnchor(&root.trailingAnchor()),
            bar.bottomAnchor()
                .constraintEqualToAnchor(&root.bottomAnchor()),
            message
                .centerXAnchor()
                .constraintEqualToAnchor(&scroll.centerXAnchor()),
            message
                .centerYAnchor()
                .constraintEqualToAnchor(&scroll.centerYAnchor()),
            message
                .widthAnchor()
                .constraintLessThanOrEqualToAnchor_constant(&root.widthAnchor(), -48.0),
            message
                .widthAnchor()
                .constraintLessThanOrEqualToConstant(420.0),
        ];
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&constraints));

        let _ = self.ivars().views.set(Views {
            outline,
            scroll,
            message,
            spinner,
            title,
            detail,
            action,
            summary,
            hidden,
            open,
            columns,
            header_menu,
        });
        self.apply_columns();
        root
    }
}

fn new_cell(
    column: Column,
    identifier: &NSString,
    mtm: MainThreadMarker,
) -> Retained<NSTableCellView> {
    let cell = NSTableCellView::new(mtm);
    cell.setIdentifier(Some(identifier));
    let field = NSTextField::labelWithString(&NSString::new(), mtm);
    field.setFont(Some(&NSFont::systemFontOfSize(NSFont::systemFontSize())));
    field.setContentCompressionResistancePriority_forOrientation(
        1.0,
        objc2_app_kit::NSLayoutConstraintOrientation::Horizontal,
    );
    // A truncated name, date or kind shows in full on hover, as in Finder.
    field.setAllowsExpansionToolTips(true);
    // SAFETY: The outlet is unretained; the field is added to the cell's
    // view tree below and lives as long as the cell.
    unsafe { cell.setTextField(Some(&field)) };
    let stack = NSStackView::new(mtm);
    stack.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
    stack.setSpacing(4.0);
    stack.setTranslatesAutoresizingMaskIntoConstraints(false);
    if column == Column::Name {
        field.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        let image = NSImageView::new(mtm);
        image.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        image.setTranslatesAutoresizingMaskIntoConstraints(false);
        image
            .widthAnchor()
            .constraintEqualToConstant(ICON_SIZE)
            .setActive(true);
        image
            .heightAnchor()
            .constraintEqualToConstant(ICON_SIZE)
            .setActive(true);
        // SAFETY: As for the text field: the image view joins the cell's tree.
        unsafe { cell.setImageView(Some(&image)) };
        stack.addArrangedSubview(&image);
        stack.addArrangedSubview(&field);
        let lock = NSImageView::new(mtm);
        if let Some(symbol) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str("lock.fill"),
            Some(&NSString::from_str("Encrypted")),
        ) {
            lock.setImage(Some(&symbol));
        }
        lock.setSymbolConfiguration(Some(
            &NSImageSymbolConfiguration::configurationWithPointSize_weight_scale(
                NSFont::systemFontSize(),
                // SAFETY: Reading an AppKit font-weight constant.
                unsafe { NSFontWeightRegular },
                NSImageSymbolScale::Small,
            ),
        ));
        lock.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        lock.setTag(LOCK_TAG);
        lock.setToolTip(Some(&NSString::from_str("Encrypted")));
        // The stack centers its views; the symbol sits on the name's
        // baseline instead, as an inline glyph does. Its box takes the
        // stack's place and is what gets hidden.
        let lock_box = NSView::new(mtm);
        lock_box.setHidden(true);
        lock.setTranslatesAutoresizingMaskIntoConstraints(false);
        lock_box.addSubview(&lock);
        stack.addArrangedSubview(&lock_box);
        let constraints = [
            lock.leadingAnchor()
                .constraintEqualToAnchor(&lock_box.leadingAnchor()),
            lock.trailingAnchor()
                .constraintEqualToAnchor(&lock_box.trailingAnchor()),
            lock_box.heightAnchor().constraintEqualToConstant(ICON_SIZE),
            lock.firstBaselineAnchor()
                .constraintEqualToAnchor(&field.firstBaselineAnchor()),
        ];
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&constraints));
    } else {
        field.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        field.setTextColor(Some(&NSColor::secondaryLabelColor()));
        if column.right_aligned() {
            field.setAlignment(NSTextAlignment::Right);
        }
        // The field fills the cell, so right-aligned numbers line up at
        // the column's trailing edge.
        field.setContentHuggingPriority_forOrientation(
            1.0,
            objc2_app_kit::NSLayoutConstraintOrientation::Horizontal,
        );
        stack.setDistribution(NSStackViewDistribution::Fill);
        stack.addArrangedSubview(&field);
    }
    cell.addSubview(&stack);
    let constraints = [
        stack
            .leadingAnchor()
            .constraintEqualToAnchor_constant(&cell.leadingAnchor(), 2.0),
        stack
            .trailingAnchor()
            .constraintEqualToAnchor_constant(&cell.trailingAnchor(), -2.0),
        stack
            .centerYAnchor()
            .constraintEqualToAnchor(&cell.centerYAnchor()),
    ];
    NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&constraints));
    cell
}

/// The Kind Finder shows: LaunchServices' kind string, then the content
/// type's description with a capital first letter, then "Document".
fn finder_kind(kind: ItemKind<'_>) -> String {
    let (file_type, extension) = match kind {
        ItemKind::Folder => (FOLDER_FILE_TYPE, None),
        ItemKind::Symlink => (ALIAS_FILE_TYPE, None),
        ItemKind::File(Some(extension)) => (UNKNOWN, Some(extension)),
        ItemKind::File(None) | ItemKind::Special => return "Document".to_owned(),
    };
    let from_launch_services = launch_services_kind(file_type, extension);
    static SOURCE_LOGGED: std::sync::Once = std::sync::Once::new();
    SOURCE_LOGGED.call_once(|| {
        log(if from_launch_services.is_some() {
            "Kind strings come from LaunchServices"
        } else {
            "LaunchServices gave no Kind string; using content type descriptions"
        });
    });
    from_launch_services
        .or_else(|| {
            content_type(kind)
                .localizedDescription()
                .map(|text| capitalize_first(&text.to_string()))
        })
        .unwrap_or_else(|| "Document".to_owned())
}

fn launch_services_kind(file_type: u32, extension: Option<&str>) -> Option<String> {
    let extension = extension.map(NSString::from_str);
    let extension = extension.as_deref().map_or(ptr::null(), ptr::from_ref);
    let mut kind: *mut NSString = ptr::null_mut();
    // SAFETY: The extension is a live NSString or null, as the function
    // allows when a file type is given; the out pointer is a valid slot.
    let status = unsafe { LSCopyKindStringForTypeInfo(file_type, UNKNOWN, extension, &mut kind) };
    if status != 0 {
        return None;
    }
    // SAFETY: On success the caller owns the returned string (Create rule).
    let kind = unsafe { Retained::from_raw(kind) }?;
    let kind = kind.to_string();
    (!kind.is_empty()).then_some(kind)
}

fn capitalize_first(text: &str) -> String {
    let mut characters = text.chars();
    characters
        .next()
        .map(|first| first.to_uppercase().chain(characters).collect())
        .unwrap_or_default()
}

/// The system content type for an item's icon and Kind.
fn content_type(kind: ItemKind<'_>) -> Retained<UTType> {
    let identifier = |identifier: &str| UTType::typeWithIdentifier(&NSString::from_str(identifier));
    let found = match kind {
        ItemKind::Folder => identifier("public.folder"),
        ItemKind::File(Some(extension)) => {
            UTType::typeWithFilenameExtension(&NSString::from_str(extension))
                .filter(|content_type| !content_type.isDynamic())
        }
        ItemKind::File(None) => None,
        ItemKind::Symlink => identifier("public.symlink"),
        ItemKind::Special => identifier("public.item"),
    };
    found
        .or_else(|| identifier("public.data"))
        .expect("public.data is a system content type")
}

/// The extension's version and build, for the log.
fn bundle_version() -> String {
    let bundle = NSBundle::mainBundle();
    let value = |key: &str| {
        bundle
            .objectForInfoDictionaryKey(&NSString::from_str(key))
            .and_then(|value| value.downcast::<NSString>().ok())
            .map_or_else(|| "?".to_owned(), |value| value.to_string())
    };
    format!(
        "{} ({})",
        value("CFBundleShortVersionString"),
        value("CFBundleVersion")
    )
}

/// The domains and codes of `error` and the errors under it
/// (`NSUnderlyingErrorKey`), outermost first, as
/// "NSCocoaErrorDomain 256 < NSOSStatusErrorDomain -54". Never a
/// description or another user-info value, which may name the file.
fn error_chain(error: &NSError) -> String {
    let mut chain = vec![format!("{} {}", error.domain(), error.code())];
    // SAFETY: Foundation's constant user-info key.
    let key = unsafe { NSUnderlyingErrorKey };
    let mut next = error.userInfo().objectForKey(key);
    // A cycle would be a Foundation bug; eight levels are plenty.
    while let Some(underlying) = next
        .take()
        .and_then(|object| object.downcast::<NSError>().ok())
        && chain.len() < 8
    {
        chain.push(format!("{} {}", underlying.domain(), underlying.code()));
        next = underlying.userInfo().objectForKey(key);
    }
    chain.join(" < ")
}

/// Show `message` under the outline of the preview `controller` names, if
/// it is still open. Callable from any thread.
fn report_open_failure_later(
    controller: MainThreadBound<Weak<PreviewController>>,
    message: String,
) {
    DispatchQueue::main().exec_async(move || {
        if let Some(mtm) = MainThreadMarker::new()
            && let Some(controller) = controller.get(mtm).load()
        {
            controller.report_open_failure(&message);
        }
    });
}

/// Open in ArcForge, off the main thread: write the request for `file`
/// and ask Launch Services to open its URL with the ArcForge.app around
/// this extension. The request file is removed again on every failure.
fn hand_over(file: &std::path::Path, controller: MainThreadBound<Weak<PreviewController>>) {
    let fail = |line: String, message: &str, controller| {
        log(&line);
        report_open_failure_later(controller, message.to_owned());
    };
    let Some(app) = containing_app() else {
        return fail(
            "Open in ArcForge failed: the extension is not inside ArcForge.app".into(),
            "The preview is not inside ArcForge.",
            controller,
        );
    };
    let request = match Request::write(file) {
        Ok(request) => request,
        Err(error) => {
            return fail(
                format!(
                    "Open in ArcForge failed: request not written: {}",
                    error.kind()
                ),
                "The preview could not write its request.",
                controller,
            );
        }
    };
    let Some(link) = NSURL::URLWithString(&NSString::from_str(&request.url())) else {
        drop(request);
        return fail(
            "Open in ArcForge failed: the request URL was not formed".into(),
            "The preview could not form its request.",
            controller,
        );
    };
    let pending = std::sync::Mutex::new(Some((request, controller)));
    let completion = RcBlock::new(
        move |_app: *mut NSRunningApplication, error: *mut NSError| {
            let Some((request, controller)) = pending.lock().ok().and_then(|mut slot| slot.take())
            else {
                return;
            };
            // SAFETY: NSWorkspace passes a valid NSError or null.
            let Some(error) = (unsafe { error.as_ref() }) else {
                // ArcForge reads and deletes the request from here on.
                request.hand_over();
                log("handed the archive to ArcForge");
                return;
            };
            drop(request);
            // The description may name the file; the log gets the
            // domains and codes only, the label the description.
            log(&format!("Open in ArcForge failed: {}", error_chain(error)));
            report_open_failure_later(controller, error.localizedDescription().to_string());
        },
    );
    // Launch Services starts the ArcForge.app around this extension, or
    // brings it forward, with the request URL, which names the request and
    // not the file. Naming the application keeps the URL from another
    // copy of ArcForge, or any other application that registers the
    // scheme. ArcForge checks that this extension sent it, then reads the
    // request; see crates/platform-macos/src/quick_look_handoff.rs.
    //
    // The Quick Look extension sandbox denies every Launch Services open
    // (the `lsopen` operation, NSCocoaErrorDomain 256 over
    // NSOSStatusErrorDomain -54), and the host's NSExtensionContext refuses
    // `openURL:`. The entitlements' one temporary exception allows `lsopen`
    // (docs/decisions/native-preview-hosts.md). Opening the file itself
    // with ArcForge would still fail: Launch Services lets a sandboxed
    // caller open a document only with an application that claims its type
    // (NSOSStatusErrorDomain -10820), and ArcForge claims none; it claims
    // the request URL's scheme. The extension shows a failure under the
    // outline, so Launch Services shows no alert of its own.
    let configuration = NSWorkspaceOpenConfiguration::configuration();
    configuration.setPromptsUserIfNeeded(false);
    NSWorkspace::sharedWorkspace().openURLs_withApplicationAtURL_configuration_completionHandler(
        &NSArray::from_retained_slice(&[link]),
        &app,
        &configuration,
        Some(&completion),
    );
}

/// The URL of an Open in ArcForge request, before its token. ArcForge
/// registers the scheme (xtask/src/package/quicklook.rs) and reads the
/// request (crates/platform-macos/src/quick_look_handoff.rs).
const HANDOFF_URL_PREFIX: &str = "com.stokaro.arcforge://quick-look-open/";
/// The extension's requests, in its container's home; ArcForge finds them
/// at `~/Library/Containers/com.stokaro.arcforge.quicklook/Data/` and this.
const HANDOFF_DIRECTORY: &str = "Library/Caches/Open in ArcForge";
/// Requests ArcForge never served, such as one written while it failed to
/// start, are removed at the next request after this long. ArcForge serves
/// a request only within two minutes.
const HANDOFF_KEEP: std::time::Duration = std::time::Duration::from_secs(600);

unsafe extern "C" {
    /// libSystem's getentropy(2): up to 256 random bytes from the kernel.
    fn getentropy(buffer: *mut std::ffi::c_void, size: usize) -> c_int;
}

/// An Open in ArcForge request file: the path of the previewed file, named
/// by a random token and readable by this user alone. It is removed when
/// dropped, unless it was handed over to ArcForge, which deletes it when
/// it reads it.
struct Request {
    file: PathBuf,
    token: String,
    handed_over: bool,
}

impl Request {
    /// Write the request for `file` in this container.
    fn write(file: &std::path::Path) -> std::io::Result<Self> {
        // In the sandbox the home folder is the extension's container.
        let home = PathBuf::from(NSHomeDirectory().to_string());
        Self::write_in(&home.join(HANDOFF_DIRECTORY), file)
    }

    fn write_in(directory: &std::path::Path, file: &std::path::Path) -> std::io::Result<Self> {
        use std::io::Write;
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)?;
        remove_old_requests(directory);
        let mut bytes = [0u8; 16];
        // SAFETY: The buffer is valid for writes of its whole length, which
        // is within getentropy's limit of 256 bytes.
        if unsafe { getentropy(bytes.as_mut_ptr().cast(), bytes.len()) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let token: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let path = directory.join(&token);
        let mut opened = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        // From here on a failure drops the request, which removes the file.
        let request = Self {
            file: path,
            token,
            handed_over: false,
        };
        opened.write_all(file.as_os_str().as_bytes())?;
        opened.sync_all()?;
        Ok(request)
    }

    fn url(&self) -> String {
        format!("{HANDOFF_URL_PREFIX}{}", self.token)
    }

    /// Leave the file for ArcForge.
    fn hand_over(mut self) {
        self.handed_over = true;
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        if !self.handed_over {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

fn remove_old_requests(directory: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age > HANDOFF_KEEP);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The ArcForge.app around this extension: the button opens only the
/// application it ships in.
fn containing_app() -> Option<Retained<NSURL>> {
    let path = NSBundle::mainBundle().bundleURL().to_file_path()?;
    let app = path.parent()?.parent()?.parent()?;
    (app.extension().is_some_and(|extension| extension == "app") && app.is_dir())
        .then(|| NSURL::from_file_path(app))
        .flatten()
}

fn read_settings() -> Settings {
    let defaults = NSUserDefaults::standardUserDefaults();
    let key = |key: &str| NSString::from_str(key);
    let present = |name: &str| defaults.objectForKey(&key(name)).is_some();
    let columns = defaults
        .stringArrayForKey(&key(COLUMNS_KEY))
        .map(|keys| keys.iter().map(|key| key.to_string()).collect::<Vec<_>>());
    Settings::from_values(
        columns,
        present(SHOW_HIDDEN_KEY).then(|| defaults.boolForKey(&key(SHOW_HIDDEN_KEY))),
        present(EXPAND_FOLDERS_KEY).then(|| defaults.boolForKey(&key(EXPAND_FOLDERS_KEY))),
    )
}

fn save_columns(settings: &Settings) {
    let keys: Vec<Retained<NSString>> = settings
        .column_keys()
        .into_iter()
        .map(NSString::from_str)
        .collect();
    let value = NSArray::from_retained_slice(&keys);
    // SAFETY: An NSArray of NSString is a property-list value.
    unsafe {
        NSUserDefaults::standardUserDefaults()
            .setObject_forKey(Some(&value), &NSString::from_str(COLUMNS_KEY));
    }
}

/// Foundation's locale-aware formatters for counts, sizes, times and kinds.
struct NativeFormats {
    numbers: Retained<NSNumberFormatter>,
    /// The File style with numbers only: an empty size reads "0 bytes",
    /// as a size inside a sentence must.
    bytes: Retained<NSByteCountFormatter>,
    /// "Zero bytes", as Finder's list view writes an empty file's size,
    /// where the File style alone writes "Zero KB".
    zero_bytes: String,
    /// One formatter per [`DateStyle`], in [`DateStyle::ALL`] order.
    dates: [Retained<NSDateFormatter>; 3],
    date_style: Cell<DateStyle>,
    kinds: RefCell<HashMap<String, String>>,
}

impl NativeFormats {
    fn new() -> Self {
        let numbers = NSNumberFormatter::new();
        numbers.setNumberStyle(NSNumberFormatterStyle::DecimalStyle);
        let bytes = NSByteCountFormatter::new();
        bytes.setCountStyle(NSByteCountFormatterCountStyle::File);
        bytes.setAllowsNonnumericFormatting(false);
        let zero = NSByteCountFormatter::new();
        zero.setCountStyle(NSByteCountFormatterCountStyle::File);
        zero.setAllowedUnits(NSByteCountFormatterUnits::UseBytes);
        let zero_bytes = zero.stringFromByteCount(0).to_string();
        // The user's locale through the formatter styles, never a fixed
        // format. No relative "Today": the archive does not say in which
        // time zone a recorded time fell, so the day could be wrong.
        let dates = DateStyle::ALL.map(|style| {
            let dates = NSDateFormatter::new();
            dates.setDateStyle(match style {
                DateStyle::Long => NSDateFormatterStyle::LongStyle,
                DateStyle::Medium => NSDateFormatterStyle::MediumStyle,
                DateStyle::Short => NSDateFormatterStyle::ShortStyle,
            });
            dates.setTimeStyle(NSDateFormatterStyle::ShortStyle);
            // Recorded wall-clock times are shown unchanged; see CivilTime.
            dates.setTimeZone(Some(&NSTimeZone::timeZoneForSecondsFromGMT(0)));
            dates
        });
        Self {
            numbers,
            bytes,
            zero_bytes,
            dates,
            date_style: Cell::new(DateStyle::Medium),
            kinds: RefCell::default(),
        }
    }

    fn formatter(&self, style: DateStyle) -> &NSDateFormatter {
        let index = DateStyle::ALL
            .iter()
            .position(|&candidate| candidate == style)
            .unwrap_or(1);
        &self.dates[index]
    }

    /// The widest date of each style in points, as `field` draws it: the
    /// 28th of every month at 22:58, so long month names, two-digit days
    /// and hours count.
    fn widest_dates(&self, field: &NSTextField) -> [f64; 3] {
        DateStyle::ALL.map(|style| {
            (1..=12)
                .map(|month| {
                    let time = CivilTime {
                        year: 2026,
                        month,
                        day: 28,
                        hour: 22,
                        minute: 58,
                        second: 0,
                    };
                    field.setStringValue(&NSString::from_str(&self.format_date(style, &time)));
                    field.fittingSize().width
                })
                .fold(0.0, f64::max)
        })
    }

    fn format_date(&self, style: DateStyle, time: &CivilTime) -> String {
        let date = NSDate::dateWithTimeIntervalSince1970(time.seconds_as_utc() as f64);
        self.formatter(style).stringFromDate(&date).to_string()
    }
}

impl Formats for NativeFormats {
    fn count(&self, value: u64) -> String {
        self.numbers
            .stringFromNumber(&NSNumber::new_u64(value))
            .map_or_else(|| value.to_string(), |text| text.to_string())
    }

    fn bytes(&self, value: u64) -> String {
        if value == 0 {
            return self.zero_bytes.clone();
        }
        self.bytes_in_sentence(value)
    }

    fn bytes_in_sentence(&self, value: u64) -> String {
        self.bytes
            .stringFromByteCount(i64::try_from(value).unwrap_or(i64::MAX))
            .to_string()
    }

    fn date(&self, time: &CivilTime) -> String {
        self.format_date(self.date_style.get(), time)
    }

    fn kind(&self, kind: ItemKind<'_>) -> String {
        let key = format!("{kind:?}").to_lowercase();
        self.kinds
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| finder_kind(kind))
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_in_a_sentence_is_always_a_number() {
        // The words follow the user's language; check their shape. Only
        // an empty size differs between a column and a sentence.
        let formats = NativeFormats::new();
        let empty = formats.bytes_in_sentence(0);
        assert!(
            empty.chars().next().is_some_and(char::is_numeric),
            "{empty}"
        );
        for value in [1, 26, 6_000, 300_000, 5_000_000_000] {
            assert_eq!(formats.bytes(value), formats.bytes_in_sentence(value));
        }
    }

    #[test]
    fn kinds_come_from_launch_services_with_a_document_fallback() {
        // The strings follow the user's language; check their shape, and
        // that LaunchServices tells a folder and an alias from a document.
        let folder = finder_kind(ItemKind::Folder);
        let alias = finder_kind(ItemKind::Symlink);
        let text = finder_kind(ItemKind::File(Some("txt")));
        let zip = finder_kind(ItemKind::File(Some("zip")));
        for kind in [&folder, &alias, &text, &zip] {
            assert!(
                kind.chars().next().is_some_and(char::is_uppercase),
                "{kind}"
            );
        }
        assert_ne!(folder, text);
        assert_ne!(alias, folder);
        assert_ne!(text, zip);
        assert_eq!(finder_kind(ItemKind::File(None)), "Document");
        assert_eq!(finder_kind(ItemKind::Special), "Document");
        assert_eq!(capitalize_first("text"), "Text");
        assert_eq!(capitalize_first(""), "");
    }

    #[test]
    fn an_error_chain_is_domains_and_codes_without_values() {
        use objc2_foundation::{NSDictionary, NSLocalizedDescriptionKey};

        fn error(
            domain: &str,
            code: isize,
            info: Option<&NSDictionary<NSString, AnyObject>>,
        ) -> Retained<NSError> {
            // SAFETY: The dictionary's keys are user-info keys.
            unsafe {
                NSError::errorWithDomain_code_userInfo(&NSString::from_str(domain), code, info)
            }
        }
        let status = error("NSOSStatusErrorDomain", -54, None);
        let path = NSString::from_str("/Users/someone/secret.zip");
        // SAFETY: Foundation's constant user-info keys.
        let keys = unsafe { [NSUnderlyingErrorKey, NSLocalizedDescriptionKey] };
        let values: [&AnyObject; 2] = [&status, &path];
        let info = NSDictionary::from_slices(&keys, &values);
        let cocoa = error("NSCocoaErrorDomain", 256, Some(&info));
        assert_eq!(
            error_chain(&cocoa),
            "NSCocoaErrorDomain 256 < NSOSStatusErrorDomain -54"
        );
        assert_eq!(error_chain(&status), "NSOSStatusErrorDomain -54");
    }

    #[test]
    fn a_request_is_a_private_file_named_by_a_random_token() {
        use std::os::unix::fs::PermissionsExt;

        let home = tempfile::tempdir().expect("temporary directory");
        let directory = home.path().join(HANDOFF_DIRECTORY);
        let archive = std::path::Path::new("/Users/someone/Zwölf café/a b.zip");
        let request = Request::write_in(&directory, archive).expect("request");
        let token = request.token.clone();
        assert_eq!(token.len(), 32);
        assert!(
            token
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
            "{token}"
        );
        assert_eq!(request.file, directory.join(&token));
        assert_eq!(
            std::fs::read(&request.file).expect("request file"),
            archive.as_os_str().as_bytes()
        );
        let mode = |path: &std::path::Path| {
            std::fs::metadata(path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode(&request.file), 0o600);
        assert_eq!(mode(&directory), 0o700);
        let other = Request::write_in(&directory, archive).expect("second request");
        assert_ne!(other.token, token);
        assert_eq!(request.url(), format!("{HANDOFF_URL_PREFIX}{token}"));
        assert!(NSURL::URLWithString(&NSString::from_str(&request.url())).is_some());
        request.hand_over();
        other.hand_over();
    }

    #[test]
    fn a_request_not_handed_over_is_removed() {
        let home = tempfile::tempdir().expect("temporary directory");
        let directory = home.path().join(HANDOFF_DIRECTORY);
        let archive = std::path::Path::new("/tmp/a.zip");
        let dropped = Request::write_in(&directory, archive).expect("request");
        let file = dropped.file.clone();
        drop(dropped);
        assert!(
            !file.exists(),
            "a request that failed on the way is removed"
        );
        let handed = Request::write_in(&directory, archive).expect("request");
        let file = handed.file.clone();
        handed.hand_over();
        assert!(file.exists(), "a request handed over is left for ArcForge");
    }

    #[test]
    fn a_request_never_served_is_removed_at_a_later_one() {
        let home = tempfile::tempdir().expect("temporary directory");
        let directory = home.path().join(HANDOFF_DIRECTORY);
        let archive = std::path::Path::new("/tmp/a.zip");
        let handed = |request: Request| {
            let file = request.file.clone();
            request.hand_over();
            file
        };
        let old = handed(Request::write_in(&directory, archive).expect("old request"));
        let recent = handed(Request::write_in(&directory, archive).expect("recent request"));
        std::fs::File::options()
            .write(true)
            .open(&old)
            .expect("old request file")
            .set_modified(
                std::time::SystemTime::now() - HANDOFF_KEEP - std::time::Duration::from_secs(1),
            )
            .expect("backdate");
        let new = handed(Request::write_in(&directory, archive).expect("new request"));
        assert!(!old.exists());
        assert!(recent.exists());
        assert!(new.exists());
    }
}
