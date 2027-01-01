//! The object behind a form window: the delegate, data source and action
//! target of its views. It turns what AppKit reports into [`FormEvent`]s
//! and puts each new [`Form`] in the views.

use std::borrow::Cow;
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use arcforge_form::{Control, Form, FormEvent, Page};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSButton, NSControl, NSControlStateValueOn, NSControlTextEditingDelegate,
    NSPasteboardTypeFileURL, NSPopUpButton, NSSearchField, NSSearchFieldDelegate,
    NSSegmentedControl, NSSlider, NSSwitch, NSTableColumn, NSTableView, NSTableViewDataSource,
    NSTableViewDelegate, NSTextField, NSTextFieldDelegate, NSTextView, NSToolbar,
    NSToolbarDelegate, NSToolbarItemIdentifier, NSUserInterfaceItemIdentification, NSView,
    NSWindow, NSWindowCollectionBehavior, NSWindowDelegate, NSWindowStyleMask, NSWindowTabbingMode,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect,
    NSSortDescriptor, NSString,
};

use super::page::{self, Shown};
use super::password::PasswordPane;
use super::root::{self, Kind, Root, toolbar_items};
use super::table::{self, TablePane};
use super::{FormPanel, PAGES_TAG, row_key, tag_of, text, view};

pub(in crate::macos) struct HostState {
    notify: Box<dyn Fn(FormEvent)>,
    window: OnceCell<Retained<FormPanel>>,
    form: RefCell<Rc<Form>>,
    pub(super) root: RefCell<Option<Rc<Root>>>,
    shown: RefCell<Option<Rc<Shown>>>,
    /// What the search field says.
    query: RefCell<String>,
    /// Arrow keys preview a match without changing the last chosen page.
    search_hit: Cell<Option<u16>>,
    /// AppKit reports a change that the host makes itself.
    quiet: Cell<bool>,
    /// The window is open: a close that comes now is the user's.
    pub(super) open: Cell<bool>,
    /// The control that lost the keyboard because it was disabled.
    parked: RefCell<Option<String>>,
    /// Events found during an update, for after it.
    late: RefCell<Vec<FormEvent>>,
    /// The texts that this window has reported, and the workspace before it.
    sent_edits: Cell<u64>,
    /// New views wait until the user confirms or drops the text of an input
    /// method.
    held: Cell<bool>,
    /// Content views that a form of another kind replaced. A window handle
    /// may still name one.
    pub(super) retired: RefCell<Vec<Retained<NSView>>>,
    /// The window that this one is a sheet on.
    pub(super) parent: Option<Retained<NSWindow>>,
    /// The fields for a new password. They keep their text while another
    /// page is on screen.
    password: RefCell<Option<Rc<PasswordPane>>>,
}

define_class!(
    // SAFETY: NSObject has no subclass invariants; this class has no custom
    // Drop. MainThreadOnly keeps AppKit state and callbacks on the main
    // thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = HostState]
    pub(in crate::macos) struct FormHost;

    // SAFETY: NSObjectProtocol imposes no additional safety requirements.
    unsafe impl NSObjectProtocol for FormHost {}

    // SAFETY: The signature matches pinned NSWindowDelegate.
    unsafe impl NSWindowDelegate for FormHost {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            if !self.ivars().open.replace(false) {
                return;
            }
            self.commit_edits();
            self.clear_password();
            self.notify(FormEvent::Closed);
        }
    }

    // SAFETY: The signatures match pinned NSToolbarDelegate. The only item
    // is a standard one, which AppKit makes itself.
    unsafe impl NSToolbarDelegate for FormHost {
        #[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
        fn default_items(&self, _toolbar: &NSToolbar) -> Retained<NSArray<NSToolbarItemIdentifier>> {
            toolbar_items()
        }

        #[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
        fn allowed_items(&self, _toolbar: &NSToolbar) -> Retained<NSArray<NSToolbarItemIdentifier>> {
            toolbar_items()
        }
    }

    // SAFETY: The signatures match pinned NSControlTextEditingDelegate. The
    // host is the delegate of its own search and text fields and tables.
    unsafe impl NSControlTextEditingDelegate for FormHost {
        #[unsafe(method(controlTextDidChange:))]
        fn text_changed(&self, notification: &NSNotification) {
            if let Some(field) = searched(notification) {
                self.search_typed(&field);
            } else if !self.ivars().quiet.get() {
                self.text_typed(notification);
            }
        }

        #[unsafe(method(controlTextDidEndEditing:))]
        fn text_ended(&self, notification: &NSNotification) {
            if searched(notification).is_some() || self.ivars().quiet.get() {
                self.release_soon();
                return;
            }
            let field = notification
                .object()
                .and_then(|object| object.downcast::<NSTextField>().ok());
            if let Some(field) = field
                && let Some(shown) = self.shown()
                && let Some(event) = shown.end_edit(&field, &self.form(), self.is_answered())
            {
                self.notify(event);
            }
            self.release_soon();
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn text_command(&self, control: &NSControl, _editor: &NSTextView, command: Sel) -> bool {
            self.field_command(control, command)
        }
    }

    // SAFETY: The text field delegate inherits the control callbacks above.
    unsafe impl NSTextFieldDelegate for FormHost {}

    // SAFETY: The search field delegate adds only optional callbacks.
    unsafe impl NSSearchFieldDelegate for FormHost {}

    // SAFETY: The signatures match pinned NSTableViewDataSource.
    unsafe impl NSTableViewDataSource for FormHost {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn row_count(&self, table: &NSTableView) -> isize {
            let rows = if table.tag() == PAGES_TAG {
                self.form().pages.len()
            } else {
                self.with_pane(table.tag(), TablePane::row_count).unwrap_or(0)
            };
            rows as isize
        }

        /// The user clicked a column title, and AppKit marked the new order.
        #[unsafe(method(tableView:sortDescriptorsDidChange:))]
        fn order_changed(&self, table: &NSTableView, _old: &NSArray<NSSortDescriptor>) {
            if self.ivars().quiet.get() {
                return;
            }
            if let Some(event) = self.with_pane(table.tag(), TablePane::sorted).flatten() {
                self.notify(event);
            }
        }
    }

    // SAFETY: The signatures match pinned NSTableViewDelegate.
    unsafe impl NSTableViewDelegate for FormHost {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn cell(
            &self,
            table: &NSTableView,
            column: Option<&NSTableColumn>,
            row: isize,
        ) -> Option<Retained<NSView>> {
            self.table_cell(table, column, row)
        }

        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selection_changed(&self, notification: &NSNotification) {
            if self.ivars().quiet.get() {
                return;
            }
            let table = notification
                .object()
                .and_then(|object| object.downcast::<NSTableView>().ok());
            match table {
                Some(table) if table.tag() == PAGES_TAG => self.page_chosen(&table),
                Some(table) => {
                    if let Some(event) = self.with_pane(table.tag(), TablePane::selected).flatten() {
                        self.notify(event);
                    }
                }
                None => {}
            }
        }

        /// Typing a name in a table selects its row.
        #[unsafe(method_id(tableView:typeSelectStringForTableColumn:row:))]
        fn type_select(
            &self,
            table: &NSTableView,
            column: Option<&NSTableColumn>,
            row: isize,
        ) -> Option<Retained<NSString>> {
            self.row_name(table, column, row)
        }
    }

    // SAFETY: These selectors are installed only on this window's controls
    // of the given class, and on no other object.
    impl FormHost {
        #[unsafe(method(formToggle:))]
        fn toggle(&self, sender: &NSSwitch) {
            if let Some(row) = row_key(sender) {
                self.notify(FormEvent::Toggle {
                    row,
                    on: sender.state() == NSControlStateValueOn,
                });
            }
        }

        #[unsafe(method(formChoose:))]
        fn choose(&self, sender: &NSPopUpButton) {
            if let Some(row) = row_key(sender)
                && let Ok(option) = usize::try_from(sender.indexOfSelectedItem())
                && !self.form().row(row).is_some_and(|row| page::chosen(row) == Some(option))
            {
                self.notify(FormEvent::Choose { row, option });
            }
        }

        #[unsafe(method(formRadio:))]
        fn radio(&self, sender: &NSButton) {
            let option = self.shown().and_then(|shown| {
                shown.blocks().find_map(|block| Some((block.key, block.option(sender)?)))
            });
            if let Some((row, option)) = option {
                self.notify(FormEvent::Choose { row, option });
            }
        }

        #[unsafe(method(formScale:))]
        fn scale(&self, sender: &NSSlider) {
            if let Some(row) = row_key(sender) {
                let option = sender.doubleValue().round().max(0.0) as usize;
                let now = self.form().row(row).and_then(page::chosen);
                if now != Some(option) {
                    self.notify(FormEvent::Choose { row, option });
                }
            }
        }

        // SAFETY: Both buttons of a disclosure send this. The title does not
        // change its own state, so the form says what the new one is.
        #[unsafe(method(formDisclose:))]
        fn disclose(&self, sender: &NSButton) {
            if let Some(row) = row_key(sender) {
                let open = self.form().row(row).is_some_and(page::is_open);
                self.notify(FormEvent::Toggle { row, on: !open });
            }
        }

        #[unsafe(method(formReveal:))]
        fn reveal_password(&self, _sender: &NSButton) {
            if let Some(pane) = self.password() {
                self.quietly(|| pane.reveal());
            }
        }

        #[unsafe(method(formSuggest:))]
        fn suggest_password(&self, _sender: &NSButton) {
            let Some(pane) = self.password() else {
                return;
            };
            if self.quietly(|| pane.suggest()) {
                self.password_typed(&pane);
            } else {
                super::super::password::beep();
            }
        }

        // SAFETY: The buttons under an assistant send this.
        #[unsafe(method(formStep:))]
        fn step(&self, sender: &NSButton) {
            self.press_step(sender.tag());
        }

        #[unsafe(method(formPress:))]
        fn press(&self, sender: &NSButton) {
            if let Some(row) = row_key(sender) {
                self.commit_edits();
                self.notify(FormEvent::Press { row });
            }
        }

        // SAFETY: The sender is the pop-up or the segmented control of a
        // table's filters. Both are NSControl.
        #[unsafe(method(formFilter:))]
        fn filter(&self, sender: &NSControl) {
            let chosen = sender
                .downcast_ref::<NSSegmentedControl>()
                .map(NSSegmentedControl::selectedSegment)
                .or_else(|| {
                    sender
                        .downcast_ref::<NSPopUpButton>()
                        .map(NSPopUpButton::indexOfSelectedItem)
                });
            if let Some(row) = row_key(sender)
                && let Some(filter) = chosen.and_then(|chosen| usize::try_from(chosen).ok())
                && !self.form().row(row).is_some_and(|row| table::filter(row) == Some(filter))
            {
                self.notify(FormEvent::Filter { row, filter });
            }
        }

        #[unsafe(method(formCheck:))]
        fn check(&self, sender: &NSButton) {
            if let Some(event) = self.with_pane(sender.tag(), |pane| pane.checked(sender)).flatten() {
                self.notify(event);
            }
        }

        #[unsafe(method(formTableButton:))]
        fn table_button(&self, sender: &NSButton) {
            let (row, button) = table::button_keys(sender.tag());
            self.press_table_button(row, button);
        }

        // SAFETY: The default button sends this, and a table on a double
        // click. Its tag is the key of the table's row.
        #[unsafe(method(formAccept:))]
        fn accept(&self, sender: &NSControl) {
            let in_list = sender
                .downcast_ref::<NSTableView>()
                .is_none_or(|table| table.clickedRow() >= 0);
            if in_list {
                self.accept_row(sender.tag());
            }
        }

        // SAFETY: The search field sends this when its clear button empties
        // it, and while the user types.
        #[unsafe(method(formSearch:))]
        fn search(&self, sender: &NSSearchField) {
            self.search_typed(sender);
        }

        // SAFETY: Sent by performSelector:withObject:afterDelay: in `later`
        // with a nil object.
        #[unsafe(method(sendLateFormEvents:))]
        fn send_late(&self, _object: Option<&AnyObject>) {
            self.flush_late();
            if self.ivars().held.get() {
                self.refresh();
            }
        }
    }
);

impl FormHost {
    pub(super) fn new(
        mtm: MainThreadMarker,
        identifier: &str,
        form: Form,
        parent: Option<Retained<NSWindow>>,
        notify: Box<dyn Fn(FormEvent)>,
    ) -> Retained<Self> {
        let takes_files = form.assistant.is_some();
        let sent_edits = Cell::new(form.edits);
        let allocated = Self::alloc(mtm).set_ivars(HostState {
            notify,
            window: OnceCell::new(),
            form: RefCell::new(Rc::new(form)),
            root: RefCell::new(None),
            shown: RefCell::new(None),
            query: RefCell::new(String::new()),
            search_hit: Cell::new(None),
            quiet: Cell::new(false),
            open: Cell::new(true),
            parked: RefCell::new(None),
            late: RefCell::new(Vec::new()),
            sent_edits,
            held: Cell::new(false),
            retired: RefCell::new(Vec::new()),
            parent,
            password: RefCell::new(None),
        });
        // SAFETY: NSObject's initializer takes no arguments.
        let host: Retained<Self> = unsafe { msg_send![super(allocated), init] };
        let panel = FormPanel::new(
            mtm,
            Weak::from_retained(&host),
            NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Resizable,
        );
        // SAFETY: The host retains the window through every close and reopen.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setIdentifier(Some(&text(identifier)));
        panel.setAccessibilityIdentifier(Some(&text(identifier)));
        panel.setTabbingMode(NSWindowTabbingMode::Disallowed);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::FullScreenNone
                | NSWindowCollectionBehavior::MoveToActiveSpace,
        );
        panel.setAutorecalculatesKeyViewLoop(true);
        panel.setDelegate(Some(ProtocolObject::from_ref(&*host)));
        if takes_files {
            // SAFETY: AppKit exports this constant.
            let kind = unsafe { NSPasteboardTypeFileURL };
            panel.registerForDraggedTypes(&NSArray::from_slice(&[kind]));
        }
        let _ = host.ivars().window.set(panel);
        host
    }

    /// Fill the new window, and give it its saved frame or its first one.
    pub(super) fn build_window(&self, owner: Option<&NSWindow>, identifier: &str) {
        let window = self.window();
        if let Some(owner) = owner {
            // SAFETY: NSWindow implements NSAppearanceCustomization.
            unsafe { window.setAppearanceSource(Some(owner)) };
        }
        self.build_root();
        self.refresh();
        let frame = Kind::of(&self.form()).frame_name(identifier);
        if identifier.is_empty() || !window.setFrameUsingName(&frame) {
            window.center();
        }
        if !identifier.is_empty() {
            window.setFrameAutosaveName(&frame);
        }
        let root = self.root();
        let first: Option<Retained<NSView>> = root.as_ref().and_then(|root| {
            let list = root.sidebar.as_ref().map(|sidebar| view(&sidebar.table));
            let chooses = self.form().accept.is_some();
            let search = root
                .search
                .as_ref()
                .filter(|_| chooses)
                .map(|field| view(field));
            let table = self
                .shown()
                .filter(|_| matches!(root.kind, Kind::Table | Kind::Assistant))
                .and_then(|shown| shown.panes().next().map(|pane| view(&pane.table)));
            if root.kind == Kind::Assistant {
                return table.or(list);
            }
            list.or(search).or(table)
        });
        if let Some(brief) = self.form().brief() {
            self.announce(&brief.notice);
        }
        if self.focus_name(false) {
            return;
        }
        window.setInitialFirstResponder(first.as_deref());
        if let Some(first) = first {
            window.makeFirstResponder(Some(&first));
        }
    }

    pub(super) fn window(&self) -> &FormPanel {
        self.ivars()
            .window
            .get()
            .expect("the window is made with the host")
    }

    pub(super) fn form(&self) -> Rc<Form> {
        self.ivars().form.borrow().clone()
    }

    pub(super) fn root(&self) -> Option<Rc<Root>> {
        self.ivars().root.borrow().clone()
    }

    pub(super) fn shown(&self) -> Option<Rc<Shown>> {
        self.ivars().shown.borrow().clone()
    }

    pub(super) fn query(&self) -> String {
        self.ivars().query.borrow().clone()
    }

    /// Call `with` on the table of the row with the key `tag`.
    pub(super) fn with_pane<T>(&self, tag: isize, with: impl FnOnce(&TablePane) -> T) -> Option<T> {
        let shown = self.shown()?;
        let pane = shown.panes().find(|pane| tag_of(pane.key) == tag)?;
        Some(with(pane))
    }

    fn table_cell(
        &self,
        table: &NSTableView,
        column: Option<&NSTableColumn>,
        row: isize,
    ) -> Option<Retained<NSView>> {
        let row = usize::try_from(row).ok()?;
        if table.tag() == PAGES_TAG {
            return self.page_cell(table, row);
        }
        let column = column?.identifier().to_string();
        self.with_pane(table.tag(), |pane| pane.cell(self, &column, row))?
    }

    fn row_name(
        &self,
        table: &NSTableView,
        column: Option<&NSTableColumn>,
        row: isize,
    ) -> Option<Retained<NSString>> {
        let row = usize::try_from(row).ok()?;
        if table.tag() == PAGES_TAG {
            return Some(text(&self.form().pages.get(row)?.title));
        }
        let column = column?.identifier().to_string();
        self.with_pane(table.tag(), |pane| pane.type_select(&column, row))?
    }

    /// Report `event`. No borrow of the state may be alive. The answer may
    /// drop the [`FormWindow`], so the host stays until AppKit is done with
    /// the current event.
    fn notify(&self, event: FormEvent) {
        let _ = Retained::autorelease_ptr(self.retain());
        if event.is_text() {
            let sent = &self.ivars().sent_edits;
            sent.set(sent.get() + 1);
        }
        (self.ivars().notify)(event);
    }

    /// Whether the form knows every text that the user typed.
    fn is_answered(&self) -> bool {
        self.form().edits >= self.ivars().sent_edits.get()
    }

    /// The user changed a text of the page.
    fn text_typed(&self, notification: &NSNotification) {
        let field = notification
            .object()
            .and_then(|object| object.downcast::<NSTextField>().ok());
        if let Some(field) = field {
            let pane = self.password().filter(|pane| pane.owns(&field));
            if let Some(pane) = pane {
                self.password_typed(&pane);
            } else if let Some(shown) = self.shown()
                && let Some(event) = shown.type_text(&field, &self.form())
            {
                self.notify(event);
            }
        }
        self.release_soon();
    }

    /// Take the text of `field` from its delegate callbacks.
    pub(super) fn follow_text(&self, field: &NSTextField) {
        // SAFETY: The host outlives the window's use of the field, which
        // holds its delegate weakly.
        unsafe { field.setDelegate(Some(ProtocolObject::from_ref(self))) };
    }

    /// The fields for a new password, made once for the window.
    pub(super) fn password_pane(
        &self,
        key: u16,
        fields: &arcforge_form::NewPassword,
    ) -> Rc<PasswordPane> {
        let kept = self.password().filter(|pane| pane.key == key);
        kept.unwrap_or_else(|| {
            let pane = Rc::new(PasswordPane::new(self, key, fields));
            self.ivars().password.replace(Some(pane.clone()));
            pane
        })
    }

    fn password(&self) -> Option<Rc<PasswordPane>> {
        self.ivars().password.borrow().clone()
    }

    fn password_typed(&self, pane: &PasswordPane) {
        let entry = pane.entry();
        self.notify(FormEvent::Password {
            row: pane.key,
            entry,
        });
    }

    /// Take the typed password out of the controls.
    pub(super) fn clear_password(&self) {
        if let Some(pane) = self.password() {
            self.quietly(|| pane.clear());
        }
    }

    pub(super) fn takes_files(&self) -> bool {
        self.form().accepts_files() && self.window().attachedSheet().is_none()
    }

    pub(super) fn files_dropped(&self, files: Vec<std::path::PathBuf>) {
        self.commit_edits();
        self.notify(FormEvent::Files(files));
    }

    /// Commit the field first so validation sees the final keystroke.
    pub(super) fn finish(&self) -> bool {
        let form = self.form();
        if let Some(editor) = &form.editor {
            self.commit_edits();
            if editor.can_save {
                self.notify(FormEvent::Finish);
            }
            return true;
        }
        let Some(assistant) = &form.assistant else {
            return false;
        };
        if assistant.can_finish {
            self.commit_edits();
            self.notify(match assistant.question {
                Some((row, _)) => FormEvent::Press { row },
                None => FormEvent::Finish,
            });
        }
        true
    }

    /// One of the buttons under an assistant was pressed.
    fn press_step(&self, button: isize) {
        let form = self.form();
        match button {
            root::CANCEL => self.dismiss_step(),
            root::BACK => {
                if let Some((_, steps)) = form.detail_button() {
                    self.commit_edits();
                    self.notify(FormEvent::Detail(steps));
                } else if let Some(page) = form.page.checked_sub(1) {
                    self.go_to(page);
                }
            }
            root::FORWARD => {
                if let Some(page) = form.next_page() {
                    self.go_to(page);
                }
            }
            _ => {
                self.finish();
            }
        }
    }

    /// Open `page` and put the keyboard in its first field.
    fn go_to(&self, page: usize) {
        self.show_page(page);
        let field = self.shown().and_then(|shown| shown.first_text());
        if let Some(field) = field {
            self.window().makeFirstResponder(Some(&field));
        }
        self.notify(FormEvent::Page(page));
    }

    /// Show `page` at once; the workspace's answer confirms it.
    fn show_page(&self, page: usize) {
        self.commit_edits();
        let mut form = (*self.form()).clone();
        form.page = page;
        *self.ivars().form.borrow_mut() = Rc::new(form);
        self.refresh();
    }

    /// Close the window as the user does.
    fn leave(&self) {
        if self.ivars().parent.is_none() {
            self.window().performClose(None);
            return;
        }
        if !self.ivars().open.replace(false) {
            return;
        }
        self.commit_edits();
        self.clear_password();
        self.leave_parent();
        self.window().orderOut(None);
        self.notify(FormEvent::Closed);
    }

    /// End the sheet that this window is.
    pub(super) fn leave_parent(&self) {
        if let Some(parent) = &self.ivars().parent
            && self.window().sheetParent().is_some()
        {
            parent.endSheet(self.window());
        }
    }

    /// Make the views that waited for an input method, when AppKit is done
    /// with the text.
    fn release_soon(&self) {
        if self.ivars().held.get() && self.shown().is_none_or(|shown| !shown.composes()) {
            self.call_soon();
        }
    }

    /// Report the text edits that have not ended after the current call.
    pub(super) fn keep_edits(&self) {
        let edits = self.shown().map(|shown| shown.unfinished_edits());
        for event in edits.into_iter().flatten() {
            self.later(event);
        }
    }

    /// Report `event` when the current call is over.
    fn later(&self, event: FormEvent) {
        self.ivars().late.borrow_mut().push(event);
        self.call_soon();
    }

    /// Call `sendLateFormEvents:` when the current call is over.
    fn call_soon(&self) {
        // SAFETY: The run loop retains the host and sends its one-argument
        // method once, on this thread.
        let _: () = unsafe {
            msg_send![
                self,
                performSelector: sel!(sendLateFormEvents:),
                withObject: std::ptr::null::<AnyObject>(),
                afterDelay: 0.0f64,
            ]
        };
    }

    fn flush_late(&self) {
        let late = self.ivars().late.take();
        for event in late {
            self.notify(event);
        }
    }

    /// Run `change`, whose effects AppKit reports, without an event.
    fn quietly<T>(&self, change: impl FnOnce() -> T) -> T {
        let before = self.ivars().quiet.replace(true);
        let result = change();
        self.ivars().quiet.set(before);
        result
    }

    fn announce(&self, message: &str) {
        use objc2_app_kit::{
            NSAccessibilityAnnouncementKey, NSAccessibilityAnnouncementRequestedNotification,
            NSAccessibilityPostNotificationWithUserInfo,
        };
        use objc2_foundation::NSDictionary;
        if message.is_empty() {
            return;
        }
        let notice = text(message);
        // SAFETY: The panel is an AppKit accessibility element on its main
        // thread. The required announcement value is an NSString.
        unsafe {
            let info = NSDictionary::from_slices(
                &[NSAccessibilityAnnouncementKey],
                &[&*notice as &AnyObject],
            );
            NSAccessibilityPostNotificationWithUserInfo(
                self.window(),
                NSAccessibilityAnnouncementRequestedNotification,
                Some(&info),
            );
        }
    }

    fn focus_name(&self, after_question: bool) -> bool {
        let form = self.form();
        let Some(brief) = form.assistant.as_ref().and_then(|a| a.brief.as_ref()) else {
            return false;
        };
        if !brief.shown && !after_question {
            return false;
        }
        let Some(view) = self
            .shown()
            .and_then(|shown| shown.enabled_stop(&format!("row.{}", brief.focus)))
        else {
            return false;
        };
        let Some(field) = view.downcast_ref::<NSTextField>() else {
            return false;
        };
        self.window().setInitialFirstResponder(Some(&view));
        if self.window().makeFirstResponder(Some(field)) {
            view.scrollRectToVisible(view.bounds());
            // SAFETY: NSTextField accepts nil as the sender of selectText:.
            unsafe { field.selectText(None) };
        }
        true
    }

    pub(super) fn update(&self, form: Form) {
        let kind = Kind::of(&form);
        let previous = self.form();
        let entering = previous.brief().is_none() && form.brief().is_some();
        // The name question owns a locked assistant with no progress
        // message. Escape returns to its name row in either form. An
        // ordinary update must leave the field editor's selection alone.
        let after_question = previous
            .assistant
            .as_ref()
            .is_some_and(|a| a.locked && a.status.is_empty() && a.brief.is_some())
            && form.assistant.as_ref().is_some_and(|a| !a.locked);
        let announce = previous.brief().map(|it| &it.notice) != form.brief().map(|it| &it.notice);
        *self.ivars().form.borrow_mut() = Rc::new(form);
        if self.root().is_none_or(|root| root.kind != kind) {
            self.quietly(|| {
                self.ivars().query.borrow_mut().clear();
                self.ivars().search_hit.set(None);
                self.ivars().shown.replace(None);
                self.build_root();
            });
        }
        self.refresh();
        if entering || after_question {
            self.focus_name(after_question);
        }
        if announce && let Some(brief) = self.form().brief() {
            self.announce(&brief.notice);
        }
    }

    /// Make the window show the form and the search, changing only what is
    /// different.
    fn refresh(&self) {
        let Some(root) = self.root() else {
            return;
        };
        let form = self.form();
        let query = self.query();
        let searching = root.kind == Kind::Pages && !query.trim().is_empty();
        let preview = self
            .ivars()
            .search_hit
            .get()
            .and_then(|key| setting_hits(&form, &query).find(|&(_, found)| found == key));
        let (place, page) = if let Some((index, _)) = preview {
            (Some(index), Cow::Borrowed(&form.pages[index]))
        } else if searching {
            self.ivars().search_hit.set(None);
            (None, Cow::Owned(form.results(&query)))
        } else {
            let page = form.current().map(Cow::Borrowed);
            (
                Some(form.page),
                page.unwrap_or_else(|| Cow::Owned(Page::default())),
            )
        };
        self.quietly(|| {
            let subtitle =
                preview
                    .and_then(|(_, key)| form.row(key))
                    .map_or(form.subtitle.as_str(), |row| match &row.control {
                        Control::Button { title } if row.label.is_empty() => title,
                        _ => &row.label,
                    });
            self.refresh_frame(&root, &form, &page, place, subtitle);
            let table_query = if root.kind == Kind::Table {
                &*query
            } else {
                ""
            };
            self.ivars().held.set(false);
            match self.shown() {
                Some(shown) if shown.fits(place, &page, &form) => {
                    let focus = shown.focus(self.window());
                    if shown.apply(&page, &form, table_query, self.is_answered()) {
                        root.content.setNeedsLayout(true);
                    }
                    self.keep_focus(&shown, focus.map(|focus| focus.identifier));
                }
                // New views would end the unfinished text of an input method.
                Some(shown) if shown.place == place && shown.composes() => {
                    self.ivars().held.set(true);
                }
                _ => self.rebuild(&root, place, &page, &form, table_query),
            }
        });
    }

    /// AppKit takes the keyboard from a control that is disabled, such as a
    /// button whose action has not ended. Put it in the button's list, and
    /// give it back when the control is enabled again, unless the user
    /// pressed a key or clicked since.
    fn keep_focus(&self, shown: &Shown, before: Option<String>) {
        let window = self.window();
        if let Some(before) = before
            && shown
                .focus(window)
                .is_none_or(|now| now.identifier != before)
        {
            let list = before
                .split_once(".button.")
                .and_then(|(list, _)| shown.enabled_stop(list));
            if let Some(list) = list {
                window.makeFirstResponder(Some(&list));
            }
            self.ivars().parked.replace(Some(before));
        }
        let parked = self.ivars().parked.borrow().clone();
        if let Some(stop) = parked.and_then(|parked| shown.enabled_stop(&parked)) {
            window.makeFirstResponder(Some(&stop));
            self.ivars().parked.replace(None);
        }
    }

    /// The user pressed a key or clicked in the window.
    pub(super) fn user_acted(&self) {
        self.ivars().parked.replace(None);
    }

    /// Replace the views of the page.
    fn rebuild(&self, root: &Root, place: Option<usize>, page: &Page, form: &Form, query: &str) {
        let old = self.ivars().shown.replace(None);
        let same_place = old.as_ref().is_some_and(|old| old.place == place);
        let had_password = old.as_ref().is_some_and(|old| old.password().is_some());
        let focus = old.as_ref().and_then(|old| old.focus(self.window()));
        if !same_place {
            self.ivars().parked.replace(None);
        }
        if !same_place && let Some(old) = &old {
            // The edit of a page that goes away counts; it is not dropped.
            for event in old.unfinished_edits() {
                self.later(event);
            }
        }
        let scrolled = root.scroll.contentView().bounds().origin;
        if let Some(old) = old {
            old.remove();
            // The control whose action led here may still be at work.
            for view in old.views() {
                let _ = Retained::autorelease_ptr(view);
            }
        }
        let search = root.search.as_deref().filter(|_| root.kind == Kind::Table);
        let shown = Rc::new(Shown::new(self, place, page, form, search, &root.document));
        self.ivars().shown.replace(Some(shown.clone()));
        if same_place && had_password && shown.password().is_none() {
            // The user wants no password anymore.
            self.clear_password();
        }
        shown.apply(page, form, query, true);
        self.lay_out_content();
        let clip = root.scroll.contentView();
        let top = NSPoint::new(0.0, -root.scroll.contentInsets().top);
        clip.scrollToPoint(
            clip.constrainBoundsRect(NSRect::new(
                if same_place { scrolled } else { top },
                clip.bounds().size,
            ))
            .origin,
        );
        root.scroll.reflectScrolledClipView(&clip);
        if same_place && let Some(focus) = focus {
            // A file panel can insert the chosen files above the name.
            // Restoring the old scroll position alone can leave the entire
            // field editor below the fold. Keep its selection intact.
            let name = form
                .brief()
                .filter(|brief| focus.identifier == format!("row.{}", brief.focus))
                .and_then(|_| shown.enabled_stop(&focus.identifier));
            shown.restore_focus(self.window(), focus, self.is_answered());
            if let Some(name) = name {
                name.scrollRectToVisible(name.bounds());
            }
        }
    }

    /// The user changed the text of a search field: the window's, or the one
    /// of a table on the page.
    fn search_typed(&self, field: &NSSearchField) {
        let tag = field.tag();
        let own = self.with_pane(tag, |pane| {
            pane.own_field()
                .is_some_and(|own| std::ptr::eq::<NSSearchField>(own, field))
        });
        if own != Some(true) {
            self.search_changed();
            return;
        }
        if self.ivars().quiet.get() {
            return;
        }
        let form = self.form();
        let row = u16::try_from(tag).ok().and_then(|key| form.row(key));
        let event = row.and_then(|row| {
            self.quietly(|| self.with_pane(tag, |pane| pane.typed(row)))
                .flatten()
        });
        if let Some(event) = event {
            self.notify(event);
        }
        self.release_soon();
    }

    /// Empty the search field of a table on the page. False when none has a
    /// text.
    fn clear_table_search(&self) -> bool {
        let field = self.shown().and_then(|shown| {
            shown
                .panes()
                .filter(|pane| pane.own_query().is_some_and(|query| !query.is_empty()))
                .find_map(|pane| pane.own_field().map(Message::retain))
        });
        if let Some(field) = &field {
            field.setStringValue(&text(""));
            self.search_typed(field);
        }
        field.is_some()
    }

    /// The user changed the text of the window's search field.
    fn search_changed(&self) {
        let Some(root) = self.root() else {
            return;
        };
        let Some(field) = &root.search else {
            return;
        };
        let query = field.stringValue().to_string();
        if query == *self.ivars().query.borrow() {
            return;
        }
        self.ivars().query.replace(query.clone());
        self.ivars().search_hit.set(None);
        if root.kind != Kind::Table {
            self.refresh();
            return;
        }
        let form = self.form();
        let Some(shown) = self.shown() else {
            return;
        };
        let events: Vec<_> = self.quietly(|| {
            shown
                .panes()
                .filter_map(|pane| pane.search(form.row(pane.key)?, &query, form.accept.is_some()))
                .collect()
        });
        for event in events {
            self.notify(event);
        }
    }

    /// Empty the search field and show the page again.
    fn clear_search(&self) {
        if let Some(root) = self.root()
            && let Some(field) = &root.search
        {
            field.setStringValue(&text(""));
            self.search_changed();
        }
    }

    /// A secondary question must not close the underlying assistant.
    pub(super) fn dismiss_step(&self) {
        if let Some((_, row)) = self.form().assistant.as_ref().and_then(|it| it.question) {
            self.notify(FormEvent::Press { row });
        } else {
            self.leave();
        }
    }

    /// Escape clears the search or dismisses the current question.
    pub(super) fn cancel(&self) {
        if !self.query().is_empty() {
            self.clear_search();
        } else if !self.clear_table_search() {
            self.dismiss_step();
        }
    }

    /// The user selected a page in the list.
    fn page_chosen(&self, table: &NSTableView) {
        let Ok(page) = usize::try_from(table.selectedRow()) else {
            return;
        };
        self.choose_page(page);
    }

    fn choose_page(&self, page: usize) {
        if let Some(root) = self.root()
            && let Some(field) = &root.search
        {
            field.setStringValue(&text(""));
            self.ivars().query.borrow_mut().clear();
            self.ivars().search_hit.set(None);
        }
        if page != self.form().page {
            self.show_page(page);
            self.notify(FormEvent::Page(page));
        } else {
            self.refresh();
        }
    }

    /// Keep typing in the search field while browsing. Only Return commits
    /// the page and gives the control focus, without sending its action.
    fn reveal_setting(&self, command: Sel) {
        let form = self.form();
        let hits: Vec<_> = setting_hits(&form, &self.query()).collect();
        if hits.is_empty() {
            return;
        }
        let selected = self.ivars().search_hit.get();
        let current = hits.iter().position(|&(_, key)| Some(key) == selected);
        let commit = command == sel!(insertNewline:);
        let index = if commit {
            current.unwrap_or(0)
        } else if command == sel!(moveUp:) {
            current
                .and_then(|i| i.checked_sub(1))
                .unwrap_or(hits.len() - 1)
        } else {
            current.map_or(0, |i| (i + 1) % hits.len())
        };
        let (page, key) = hits[index];
        if commit {
            self.choose_page(page);
        } else {
            self.ivars().search_hit.set(Some(key));
            self.refresh();
            self.announce(&self.window().subtitle().to_string());
        }
        if let Some(view) = self
            .shown()
            .and_then(|shown| shown.enabled_stop(&format!("row.{key}")))
        {
            view.scrollRectToVisible(view.bounds());
            if commit {
                self.window().makeFirstResponder(Some(&view));
            }
        }
    }

    /// Report the text edits that have not ended, before an event that may
    /// depend on them.
    fn commit_edits(&self) {
        self.flush_late();
        let edits = self.shown().map(|shown| shown.unfinished_edits());
        for event in edits.into_iter().flatten() {
            self.notify(event);
        }
    }

    fn press_table_button(&self, row: u16, button: u16) {
        self.commit_edits();
        let item = self
            .with_pane(tag_of(row), TablePane::selected_item)
            .flatten();
        self.notify(FormEvent::TableButton { row, button, item });
    }

    /// The Delete key on a row: press the button of the table that takes it
    /// away.
    pub(super) fn delete_row(&self, tag: isize) -> bool {
        let form = self.form();
        let row = u16::try_from(tag).ok().and_then(|key| form.row(key));
        let button = row.and_then(|row| {
            let table = table::of(row)?;
            let delete = table.delete?;
            let button = table.buttons.iter().find(|button| button.key == delete)?;
            button.enabled.then_some((row.key, delete))
        });
        if let Some((row, button)) = button {
            self.press_table_button(row, button);
        }
        button.is_some()
    }

    /// Return or a double click on a row: press the button that the default
    /// button stands for.
    pub(super) fn accept_row(&self, tag: isize) -> bool {
        let form = self.form();
        let Some(accept) = &form.accept else {
            return false;
        };
        let Some(row) = u16::try_from(tag).ok().and_then(|key| form.row(key)) else {
            return false;
        };
        let enabled = table::of(row).is_some_and(|table| {
            row.enabled
                && table
                    .buttons
                    .iter()
                    .any(|button| button.key == accept.button && button.enabled)
        });
        let selected = self
            .with_pane(tag, TablePane::selected_item)
            .flatten()
            .is_some();
        if enabled && selected {
            self.press_table_button(row.key, accept.button);
        }
        enabled && selected
    }

    /// Keys that a field editor gives its control first.
    fn field_command(&self, control: &NSControl, command: Sel) -> bool {
        if control.downcast_ref::<NSSearchField>().is_none() {
            let form = self.form();
            let enter = form.assistant.as_ref().and_then(|it| it.enter);
            if command == sel!(cancelOperation:)
                && form
                    .assistant
                    .as_ref()
                    .is_some_and(|it| it.question.is_some())
            {
                self.dismiss_step();
                return true;
            }
            if command == sel!(insertNewline:)
                && let Some((field, button)) = enter
                && control.tag() == tag_of(field)
            {
                self.commit_edits();
                self.notify(FormEvent::Press { row: button });
                return true;
            }
            // Escape takes an unfinished edit back before it closes the
            // window.
            return command == sel!(cancelOperation:)
                && self
                    .shown()
                    .is_some_and(|shown| shown.take_edit_back(control));
        }
        if command == sel!(cancelOperation:) {
            self.cancel();
            return true;
        }
        // The arrow keys move through the rows the search leaves.
        let root = self.root();
        let kind = root.as_ref().map(|root| root.kind);
        if kind == Some(Kind::Pages)
            && root
                .as_ref()
                .and_then(|root| root.search.as_deref())
                .is_some_and(|field| std::ptr::eq::<NSControl>(&***field, control))
            && !self.ivars().query.borrow().trim().is_empty()
            && (command == sel!(moveDown:)
                || command == sel!(moveUp:)
                || command == sel!(insertNewline:))
        {
            self.reveal_setting(command);
            return true;
        }
        let shown = self.shown();
        let Some(pane) = shown.as_ref().and_then(|shown| {
            shown.panes().find(|pane| {
                kind == Some(Kind::Table)
                    || pane
                        .own_field()
                        .is_some_and(|own| std::ptr::eq::<NSControl>(&***own, control))
            })
        }) else {
            return false;
        };
        if command == sel!(moveDown:) {
            pane.step(1);
            true
        } else if command == sel!(moveUp:) {
            pane.step(-1);
            true
        } else {
            command == sel!(insertNewline:) && self.accept_row(tag_of(pane.key))
        }
    }
}

fn setting_hits<'a>(form: &'a Form, query: &str) -> impl Iterator<Item = (usize, u16)> + 'a {
    form.search(query).into_iter().filter_map(|hit| {
        let row = &form.pages[hit.page].rows[hit.row];
        (row.enabled && !matches!(row.control, Control::Note { button: None, .. }))
            .then_some((hit.page, row.key))
    })
}

/// The search field that `notification` is about.
fn searched(notification: &NSNotification) -> Option<Retained<NSSearchField>> {
    notification.object()?.downcast::<NSSearchField>().ok()
}
