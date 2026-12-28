//! The native ArcForge window. WinUI owns the dispatcher and the control
//! tree. Events are queued during callbacks so changing a control, presenting
//! a panel or closing a window never reenters the document controller.

mod assistant;
mod file_drop;
mod preview;
pub(super) mod questions;
pub use preview::{Bitmap, Preview};
pub use questions::{can_unlock, show_unlock};
mod row_menu;
mod rows;
mod settings;

use std::cell::{Cell, RefCell};
use std::num::NonZeroIsize;
use std::ops::Range;
use std::rc::Rc;

use arcforge_form::{Form, FormEvent};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, Win32WindowHandle, WindowHandle,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
use xaml_core::{EventRevoker, IInspectable, Interface, Result};

use super::bindings::*;
use super::{Local, application, menu, runtime, text};
use crate::{MenuAppearance, MenuItem};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    New,
    Open,
    Extract,
    Add,
    Test,
    Save,
    Delete,
    Rename,
    Preview,
    Inspector,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    NewFolder,
    FindCommand,
    SaveAs,
    Forward,
    Back,
    Settings,
    Activity,
    SortName,
    SortKind,
    SortSize,
    SortModified,
    Close,
}

pub enum Action {
    DropFiles(u64, Vec<std::path::PathBuf>),
    DropFailed,
    PressRow(RowPress),
    DismissPreview,
    HideInspector,
    Settings(FormEvent),
    Assistant(FormEvent),
    AssistantFailed(String),
    Invoke(Command),
    Menu(usize),
    Search(String),
    EndRename(u64, Option<String>),
    RowMenu(u64, usize),
    AnswerRowMenu(Option<usize>),
    Select(u64, Vec<Range<usize>>),
    Open(u64, usize),
}

/// The list owns the pointer through selection. Hand only this pointer
/// to OLE when a current selection actually leaves the document.
pub struct RowPress {
    pub revision: u64,
    pub index: usize,
    row: xaml_core::Weak<IUIElement>,
    pointer: Pointer,
}

impl RowPress {
    pub fn release(self) {
        if let Some(row) = self.row.upgrade()
            && let Err(error) = row.ReleasePointerCapture(&self.pointer)
        {
            eprintln!("arcforge: WinUI could not release the row pointer: {error}");
        }
    }
}

pub struct Row {
    pub name: String,
    pub kind: String,
    pub size: String,
    pub modified: String,
    pub folder: bool,
}

pub struct Listing {
    pub revision: u64,
    pub count: usize,
    pub selected: Vec<usize>,
    pub read: Box<dyn Fn(usize) -> Option<Row>>,
}

pub struct Rename {
    pub revision: u64,
    pub name: String,
    pub select: usize,
}

#[derive(PartialEq, Eq)]
pub struct Inspector {
    pub title: String,
    pub properties: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub fraction: Option<u16>,
    pub can_cancel: bool,
}

pub struct Update {
    pub inspector: Option<Inspector>,
    pub preview: Option<Preview>,
    pub rename: Option<Rename>,
    pub appearance: MenuAppearance,
    pub settings: Option<std::sync::Arc<Form>>,
    pub assistant: Option<std::sync::Arc<Form>>,
    pub activate_assistant: bool,
    pub accept_files: bool,
    pub progress: Option<Progress>,
    pub title: String,
    pub status: String,
    pub has_document: bool,
    pub enabled: Vec<Command>,
    pub listing: Option<Listing>,
    pub menu: Option<Vec<MenuItem>>,
    pub row_menu: Option<Vec<MenuItem>>,
    pub close: bool,
}

/// A parent for system file panels and secondary windows. It is borrowed
/// only during the call to the application, on the window thread.
pub struct Owner(NonZeroIsize);

impl Owner {
    pub fn foreground(&self) -> bool {
        // SAFETY: Query only. No handle returned by the OS is dereferenced.
        let active = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        active as isize == self.0.get()
    }
}

impl HasWindowHandle for Owner {
    fn window_handle(&self) -> std::result::Result<WindowHandle<'_>, HandleError> {
        // SAFETY: The owning WinUI window is retained by the session throughout
        // the callback. Its close event is deferred until the callback returns.
        Ok(unsafe { WindowHandle::borrow_raw(Win32WindowHandle::new(self.0).into()) })
    }
}

impl HasDisplayHandle for Owner {
    fn display_handle(&self) -> std::result::Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

pub trait Controller {
    fn update(&mut self, owner: &Owner, assistant: Option<&Owner>, actions: Vec<Action>) -> Update;
    fn closed(&mut self);
    fn take_windows(&mut self) -> Vec<Box<dyn Controller>>;
    fn report_error(&mut self, message: &str);
}

type ControllerBox = Box<dyn Controller>;

thread_local! {
    static PENDING: RefCell<Option<ControllerBox>> = const { RefCell::new(None) };
    static APPLICATION: RefCell<Option<Application>> = const { RefCell::new(None) };
    static LIVE: RefCell<Vec<Session>> = const { RefCell::new(Vec::new()) };
    static ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn failed(error: xaml_core::Error) {
    ERROR.with(|slot| *slot.borrow_mut() = Some(text(error)));
    if let Ok(app) = Application::Current() {
        let _ = app.Exit();
    }
}

/// A portable or installed package has the matching class manifest and
/// runtime. A development build can run from Cargo without downloading it.
pub fn available() -> bool {
    supports_runtime(super::super::windows_build())
        && !super::enabled() // ARCFORGE_WINUI=1 runs the separate islands experiment.
        && runtime::beside_program()
        && !std::env::var_os("ARCFORGE_WINUI").is_some_and(|value| value == "0")
}

/// Run the application on the main thread. A runtime or XAML failure is
/// reported to the caller. Only an unclaimed listener permits a fallback.
pub fn run(controller: ControllerBox) -> std::result::Result<(), String> {
    runtime::find()?;
    // SAFETY: OLE lives on this thread until after the dispatcher returns.
    unsafe { windows_api::Win32::System::Ole::OleInitialize(None) }
        .map_err(|error| error.to_string())?;
    PENDING.with(|slot| *slot.borrow_mut() = Some(controller));
    let started =
        Application::Start(&ApplicationInitializationCallback::new(
            |_| match application::create() {
                Ok(app) => APPLICATION.with(|slot| *slot.borrow_mut() = Some(app)),
                Err(error) => failed(error),
            },
        ));
    LIVE.with(|slot| slot.take());
    APPLICATION.with(|slot| slot.take());
    PENDING.with(|slot| slot.take());
    // SAFETY: Balances the successful OleInitialize on the same thread.
    unsafe { windows_api::Win32::System::Ole::OleUninitialize() };
    if let Some(reason) = ERROR.with(RefCell::take) {
        return Err(reason);
    }
    started.map_err(text)
}

pub(super) fn launch() -> Result<()> {
    // The fallback's XAML islands share the metadata provider, without
    // starting another top-level window.
    if let Some(controller) = PENDING.with(RefCell::take) {
        let start = || {
            application::add_styles(&Application::Current()?)?;
            Session::new(controller)
        };
        match start() {
            Ok(session) => LIVE.with_borrow_mut(|windows| windows.push(session)),
            Err(error) => failed(error),
        }
    }
    Ok(())
}

fn part<T: Interface>(root: &IFrameworkElement, name: &str) -> Result<T> {
    let control = root.FindName(name).inspect_err(|_| {
        eprintln!("arcforge: WinUI: could not find {name}");
    })?;
    control.cast()
}

#[derive(Default)]
struct Input {
    queue: RefCell<Vec<Action>>,
    pending_drop: RefCell<Option<file_drop::Pending>>,
    listing: RefCell<Option<Listing>>,
    row_presses: RefCell<std::collections::HashMap<usize, EventRevoker>>,
    syncing: Cell<bool>,
    closing: Cell<bool>,
    home: Cell<bool>,
    editing: Cell<Option<u64>>,
    menu_point: Cell<Option<Point>>,
    preferences: Cell<bool>,
    restore: Cell<Option<u16>>,
    assistant: RefCell<Option<std::sync::Arc<Form>>>,
    accept_files: Cell<bool>,
    active_text: RefCell<Option<(u16, ITextBox)>>,
    unconfirmed: RefCell<Option<[arcforge_form::Secret; 2]>>,
}

impl Input {
    fn send(&self, action: Action) {
        if !self.syncing.get() {
            self.queue.borrow_mut().push(action);
        }
    }

    fn form_event(&self, event: FormEvent) {
        self.send(if self.assistant.borrow().is_some() {
            Action::Assistant(event)
        } else {
            Action::Settings(event)
        });
    }

    fn drop_revision(&self) -> Option<u64> {
        if let Some(form) = self.assistant.try_borrow().ok()?.as_ref() {
            return form
                .assistant
                .as_ref()
                .filter(|a| self.accept_files.get() && !a.locked)
                .map(|_| 0);
        }
        self.listing
            .try_borrow()
            .ok()?
            .as_ref()
            .map(|list| list.revision)
    }

    fn end_rename(&self, field: &ITextBox, commit: bool) {
        if self.syncing.get() || self.editing.get().is_none() {
            return;
        }
        let name = if commit {
            let Ok(text) = field.Text() else { return };
            Some(text)
        } else {
            None
        };
        // Enter or Escape can trigger LostFocus in the same dispatcher turn.
        if let Some(revision) = self.editing.take() {
            self.send(Action::EndRename(revision, name));
        }
    }

    fn leave_settings(&self) {
        if self.preferences.get() {
            self.send(Action::Settings(FormEvent::Closed));
        }
    }

    fn selection(&self, list: &IListViewBase) -> Result<()> {
        if self.syncing.get() {
            return Ok(());
        }
        if let Some(rows) = &*self.listing.borrow() {
            let selected = list.SelectedRanges()?;
            let mut ranges = Vec::new();
            for index in 0..selected.Size()? {
                let range = selected.GetAt(index)?;
                let start = range.FirstIndex()?.max(0) as usize;
                ranges.push(start..start.saturating_add(range.Length()? as usize));
            }
            ranges.sort_by_key(|range| range.start);
            self.send(Action::Select(rows.revision, ranges));
        }
        Ok(())
    }

    fn activate(&self, list: &ISelector) -> Result<()> {
        if let Some(rows) = &*self.listing.borrow()
            && let Ok(index) = usize::try_from(list.SelectedIndex()?)
        {
            self.send(Action::Open(rows.revision, index));
        }
        Ok(())
    }

    fn fill(self: &Rc<Self>, args: &ContainerContentChangingEventArgs) -> Result<()> {
        let container = args.ItemContainer()?;
        let id = container.as_raw() as usize;
        self.row_presses.borrow_mut().remove(&id);
        if args.InRecycleQueue()? {
            return Ok(());
        }
        let index = args.ItemIndex()? as usize;
        let listing = self.listing.borrow();
        let Some(listing) = listing.as_ref() else {
            return Ok(());
        };
        let Some(row) = (listing.read)(index) else {
            return Ok(());
        };
        let root = container.cast::<IContentControl>()?.ContentTemplateRoot()?;
        // Listen on the template before ListViewItem handles the press.
        // Leave selection and capture to the list. Only an outside drag
        // starts OLE, with no second WinUI data package competing for it.
        let source = Local::new((
            Rc::downgrade(self),
            container.cast::<IUIElement>()?.downgrade()?,
        ));
        let revision = listing.revision;
        let press = root.cast::<IUIElement>()?.PointerPressed(move |_, args| {
            if super::super::outbound_drag::primary_down()
                && let Some((weak, row)) = source.get()
                && let Some(input) = weak.upgrade()
                && let Some(args) = args.as_ref()
                && let Ok(pointer) = args
                    .cast::<IPointerRoutedEventArgs>()
                    .and_then(|a| a.Pointer())
            {
                input.send(Action::PressRow(RowPress {
                    revision,
                    index,
                    row: row.clone(),
                    pointer,
                }));
            }
        })?;
        self.row_presses.borrow_mut().insert(id, press);
        let cells = root.cast::<IPanel>()?.Children()?;
        let name = cells.GetAt(0)?.cast::<IPanel>()?.Children()?;
        name.GetAt(0)?
            .cast::<IFontIcon>()?
            .SetGlyph(if row.folder { "\u{E8B7}" } else { "\u{E8A5}" })?;
        name.GetAt(1)?.cast::<ITextBlock>()?.SetText(&row.name)?;
        for (index, value) in [(1, &row.kind), (2, &row.modified), (3, &row.size)] {
            cells.GetAt(index)?.cast::<ITextBlock>()?.SetText(value)?;
        }
        let description = format!("{}, {}, {}, {}", row.name, row.kind, row.size, row.modified);
        AutomationProperties::SetName(&container.cast::<DependencyObject>()?, &description)?;
        args.SetHandled(true)
    }
}

const BUTTONS: [(&str, Command); 17] = [
    ("Open", Command::Open),
    ("New", Command::New),
    ("HomeOpen", Command::Open),
    ("HomeNew", Command::New),
    ("Extract", Command::Extract),
    ("AddFiles", Command::Add),
    ("Test", Command::Test),
    ("Preview", Command::Preview),
    ("ItemPreview", Command::Preview),
    ("Inspector", Command::Inspector),
    ("CloseInspector", Command::Inspector),
    ("Save", Command::Save),
    ("Delete", Command::Delete),
    ("ByName", Command::SortName),
    ("BySize", Command::SortSize),
    ("ByType", Command::SortKind),
    ("ByDate", Command::SortModified),
];

// Keep a single More button. The same commands are always in its menus,
// even if there is only room for a few primary icons beside Extract.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Strip {
    labels: bool,
    icons: usize,
}

impl Strip {
    fn at(width: f64) -> Self {
        Self {
            labels: width >= 820.,
            icons: ((width - 32.).max(0.) / 52.) as usize,
        }
    }

    fn shows(self, action: Command) -> bool {
        let rank = match action {
            Command::Open => 1,
            Command::New => 2,
            Command::Add => 3,
            Command::Inspector => 4,
            Command::Preview => 5,
            Command::Test => 6,
            Command::Save => 7,
            Command::Delete => 8,
            _ => return true,
        };
        self.icons >= rank
    }
}

// Keep editing commands on the ListView. Search, rename and assistant
// fields own their clipboard keys. Ctrl+A and Ctrl+Space stay with WinUI's
// extended selection model, which sends the resulting ranges to ArcForge.
fn list_shortcut(key: VirtualKey, modifiers: (bool, bool, bool)) -> Option<Command> {
    match modifiers {
        (true, false, false) => match key {
            VirtualKey::X => Some(Command::Cut),
            VirtualKey::C => Some(Command::Copy),
            VirtualKey::V => Some(Command::Paste),
            VirtualKey::Z => Some(Command::Undo),
            VirtualKey::Y => Some(Command::Redo),
            VirtualKey::D => Some(Command::Add),
            VirtualKey::J => Some(Command::Activity),
            _ => None,
        },
        (true, false, true) => match key {
            VirtualKey::N => Some(Command::NewFolder),
            VirtualKey::P => Some(Command::FindCommand),
            _ => None,
        },
        (false, false, false) => match key {
            VirtualKey::Space => Some(Command::Preview),
            VirtualKey::F2 => Some(Command::Rename),
            VirtualKey::Delete => Some(Command::Delete),
            _ => None,
        },
        _ => None,
    }
}

fn modifiers() -> (bool, bool, bool) {
    // SAFETY: These virtual key codes are valid. GetKeyState reads the
    // current thread's keyboard state without borrowing any memory.
    let [ctrl, alt, shift] =
        [VK_CONTROL, VK_MENU, VK_SHIFT].map(|key| unsafe { GetKeyState(i32::from(key)) < 0 });
    (ctrl, alt, shift)
}

struct Session {
    buttons: Vec<(Command, IControl)>,
    strip: Option<Strip>,
    events: Vec<EventRevoker>,
    menu_events: Vec<EventRevoker>,
    chosen: Rc<Cell<Option<usize>>>,
    timer: DispatcherQueueTimer,
    controller: ControllerBox,
    owner: Owner,
    questions: Option<Rc<questions::Questions>>,
    settings: settings::Settings,
    row_menu: row_menu::RowMenu,
    preview: Option<preview::Viewer>,
    assistant: Option<assistant::Panel>,
    inspector: Option<Inspector>,
    wide: Option<bool>,
    appearance: Option<MenuAppearance>,
    window: Window,
    shell: IFrameworkElement,
    input: Rc<Input>,
    title: String,
    status: String,
    enabled: Vec<Command>,
    has_document: Option<bool>,
    show_document: Option<bool>,
    showing_editor: bool,
}

/// The native caption buttons have their own appearance. The XAML theme
/// alone can leave black glyphs over a dark title bar. Defer contrast colors
/// to the system and keep the window usable on older builds.
fn follow_caption(window: &Window, theme: MenuAppearance) {
    let desired = match theme {
        MenuAppearance::Dark => TitleBarTheme::Dark,
        MenuAppearance::Light => TitleBarTheme::Light,
        MenuAppearance::System => TitleBarTheme::Legacy,
    };
    let apply = || -> Result<()> {
        window
            .cast::<IWindow2>()?
            .AppWindow()?
            .TitleBar()?
            .cast::<IAppWindowTitleBar3>()?
            .SetPreferredTheme(desired)
    };
    if let Err(error) = apply() {
        eprintln!("arcforge: WinUI caption appearance: {error}");
    }
}

impl Session {
    fn new(controller: ControllerBox) -> Result<Self> {
        let window = Window::new()?;
        let frame = window.cast::<IWindow2>()?.AppWindow()?;
        let owner = Owner(
            NonZeroIsize::new(frame.Id()?.value as isize)
                .ok_or_else(xaml_core::Error::from_thread)?,
        );
        let shell =
            XamlReader::Load(include_str!("desktop/shell.xaml"))?.cast::<IFrameworkElement>()?;
        let title: ITitleBar = part(&shell, "WindowTitle")?;
        window.SetTitle("ArcForge")?;
        window.SetExtendsContentIntoTitleBar(true)?;
        window.SetContent(&shell.cast::<UIElement>()?)?;
        window.SetTitleBar(&title.cast::<UIElement>()?)?;
        if let Ok(mica) = MicaBackdrop::new() {
            let _ = window
                .cast::<IWindow2>()?
                .SetSystemBackdrop(&mica.cast::<SystemBackdrop>()?);
        }
        frame
            .TitleBar()?
            .cast::<IAppWindowTitleBar2>()?
            .SetPreferredHeightOption(TitleBarHeightOption::Tall)?;
        let timer = DispatcherQueue::GetForCurrentThread()?.CreateTimer()?;
        timer.SetInterval(TimeSpan { duration: 500_000 })?;
        timer.SetIsRepeating(true)?;
        let mut session = Self {
            window,
            shell,
            owner,
            questions: None,
            preview: None,
            assistant: None,
            inspector: None,
            wide: None,
            settings: settings::Settings::default(),
            row_menu: row_menu::RowMenu::default(),
            appearance: None,
            controller,
            buttons: Vec::new(),
            strip: None,
            timer,
            input: Rc::default(),
            events: Vec::new(),
            menu_events: Vec::new(),
            chosen: Rc::default(),
            title: String::new(),
            status: String::new(),
            enabled: Vec::new(),
            has_document: None,
            show_document: None,
            showing_editor: false,
        };
        session.listen()?;
        session.window.Activate()?;
        file_drop::accept_shell_files(&session.owner, &session.input);
        session.timer.Start()?;
        Ok(session)
    }

    fn listen(&mut self) -> Result<()> {
        let events = &mut self.events;
        let shell = &self.shell;
        file_drop::listen(&part(shell, "Workspace")?, &self.input, events)?;
        file_drop::listen(&part(shell, "Entries")?, &self.input, events)?;
        let local = || Local::new(Rc::clone(&self.input));
        let input = local();
        events.push(self.window.Closed(move |_, args| {
            if let Some(input) = input.get()
                && !input.closing.get()
            {
                if let Some(args) = args.as_ref() {
                    let _ = args.SetHandled(true);
                }
                input.send(Action::Invoke(Command::Close));
            }
        })?);
        let owner = self.owner.0;
        events.push(self.timer.Tick(move |_, _| {
            LIVE.with(|slot| {
                // A native picker may run a nested message loop. A second tick
                // waits until the document and its XamlRoot are available.
                let Ok(mut windows) = slot.try_borrow_mut() else {
                    return;
                };
                let Some(index) = windows.iter().position(|window| window.owner.0 == owner) else {
                    return;
                };
                let session = &mut windows[index];
                let result = session.refresh();
                if let Err(error) = result {
                    // A broken control must never discard other documents or
                    // bypass the unsaved-changes check on this one.
                    session.input.syncing.set(false);
                    session.controller.report_error(&text(error));
                }
                let closed = session.input.closing.get();
                for controller in session.controller.take_windows() {
                    match Session::new(controller) {
                        Ok(child) => windows.push(child),
                        Err(error) => windows[index].controller.report_error(&text(error)),
                    }
                }
                if closed {
                    windows.swap_remove(index);
                }
            });
        })?);
        for (name, action) in BUTTONS {
            let input = local();
            // FindName stops seeing controls after the bar moves them
            // outside the window's name scope during arrangement.
            let button: IButtonBase = part(shell, name)?;
            self.buttons.push((action, button.cast()?));
            events.push(button.Click(move |_, _| {
                if let Some(input) = input.get() {
                    input.send(Action::Invoke(action));
                }
            })?);
        }
        let input = local();
        let search = part::<IAutoSuggestBox>(shell, "Search")?;
        let keys = Local::new((Rc::clone(&self.input), search.cast::<IUIElement>()?));
        events.push(shell.cast::<IUIElement>()?.PreviewKeyDown(move |_, args| {
            if let Some(args) = args.as_ref()
                && let Some((input, field)) = keys.get()
                && !input.preferences.get()
                && input.editing.get().is_none()
            {
                match (args.Key(), modifiers()) {
                    (Ok(VirtualKey::F), (true, false, false)) => {
                        let _ = field.Focus(FocusState::Keyboard);
                    }
                    (Ok(VirtualKey::S), (true, false, true)) => {
                        input.send(Action::Invoke(Command::SaveAs))
                    }
                    (Ok(VirtualKey::Left), (false, true, false)) => {
                        input.send(Action::Invoke(Command::Back))
                    }
                    (Ok(VirtualKey::Right), (false, true, false)) => {
                        input.send(Action::Invoke(Command::Forward))
                    }
                    _ => return,
                }
                let _ = args.SetHandled(true);
            }
        })?);
        let reset = Local::new((search.clone(), part::<IUIElement>(shell, "Entries")?));
        events.push(
            search
                .cast::<IUIElement>()?
                .PreviewKeyDown(move |_, args| {
                    if let (Some(args), Some((field, list))) = (args.as_ref(), reset.get())
                        && args.Key() == Ok(VirtualKey::Escape)
                    {
                        let _ = field.SetText("");
                        let _ = list.Focus(FocusState::Keyboard);
                        let _ = args.SetHandled(true);
                    }
                })?,
        );
        events.push(search.TextChanged(move |sender, _| {
            if let Some(input) = input.get()
                && let Some(sender) = sender.as_ref()
                && let Ok(text) = sender.Text()
            {
                input.send(Action::Search(text));
            }
        })?);
        settings::Settings::listen(shell, &self.input, events)?;
        let nav: INavigationView = part(shell, "Places")?;
        let input = local();
        events.push(nav.ItemInvoked(move |_, args| {
            if let Some(input) = input.get()
                && let Some(args) = args.as_ref()
            {
                if args.IsSettingsInvoked().unwrap_or(false) {
                    input.send(Action::Invoke(Command::Settings));
                } else if let Ok(label) = args
                    .InvokedItem()
                    .and_then(|item| item.cast::<IPropertyValue>())
                    .and_then(|s| s.GetString())
                {
                    match label.as_str() {
                        // Activity is a separate window. Keep the current
                        // page and its selection when it opens and closes.
                        "Activity" => input.send(Action::Invoke(Command::Activity)),
                        "Home" | "Archive" => {
                            input.leave_settings();
                            input.home.set(label == "Home");
                        }
                        _ => {}
                    }
                }
            }
        })?);
        let title: ITitleBar = part(shell, "WindowTitle")?;
        let pane = Local::new(nav);
        events.push(title.PaneToggleRequested(move |_, _| {
            if let Some(nav) = pane.get()
                && let Ok(open) = nav.IsPaneOpen()
            {
                let _ = nav.SetIsPaneOpen(!open);
            }
        })?);
        let input = local();
        events.push(title.BackRequested(move |_, _| {
            if let Some(input) = input.get() {
                if input.preferences.get() {
                    input.leave_settings();
                } else {
                    input.send(Action::Invoke(Command::Back));
                }
            }
        })?);
        let list: IListViewBase = part(shell, "Entries")?;
        let input = local();
        events.push(list.ContainerContentChanging(move |_, args| {
            if let Some(input) = input.get()
                && let Some(args) = args.as_ref()
                && let Err(error) = input.fill(args)
            {
                eprintln!("arcforge: WinUI list row: {error}");
            }
        })?);
        let input = local();
        let source = Local::new(list.clone());
        let selector = list.cast::<ISelector>()?;
        events.push(selector.SelectionChanged(move |_, _| {
            if let (Some(input), Some(list)) = (input.get(), source.get()) {
                let _ = input.selection(list);
            }
        })?);
        let input = local();
        let source = Local::new(selector.clone());
        let element = list.cast::<IUIElement>()?;
        events.push(row_menu::RowMenu::listen(&self.input, &element)?);
        events.push(element.DoubleTapped(move |_, _| {
            if let (Some(input), Some(list)) = (input.get(), source.get()) {
                let _ = input.activate(list);
            }
        })?);
        let input = local();
        let source = Local::new(selector);
        events.push(element.PreviewKeyDown(move |_, args| {
            if let Some(args) = args.as_ref()
                && let (Some(input), Some(list)) = (input.get(), source.get())
            {
                let Ok(key) = args.Key() else { return };
                let keys = modifiers();
                if key == VirtualKey::Enter && keys == (false, false, false) {
                    let _ = input.activate(list);
                } else if let Some(command) = list_shortcut(key, keys) {
                    input.send(Action::Invoke(command));
                } else {
                    return;
                }
                let _ = args.SetHandled(true);
            }
        })?);
        let field: ITextBox = part(shell, "EditName")?;
        let editor = field.cast::<IUIElement>()?;
        let keys = Local::new((Rc::clone(&self.input), field.clone()));
        events.push(editor.KeyDown(move |_, args| {
            if let (Some(args), Some((input, field))) = (args.as_ref(), keys.get())
                && let Ok(key @ (VirtualKey::Enter | VirtualKey::Escape)) = args.Key()
            {
                let _ = args.SetHandled(true);
                input.end_rename(field, key == VirtualKey::Enter);
            }
        })?);
        let blur = Local::new((Rc::clone(&self.input), field));
        events.push(editor.LostFocus(move |_, _| {
            if let Some((input, field)) = blur.get() {
                input.end_rename(field, true);
            }
        })?);
        Ok(())
    }

    fn update_name(&self, rename: Option<Rename>) -> Result<()> {
        let field: ITextBox = part(&self.shell, "EditName")?;
        let editor = field.cast::<IUIElement>()?;
        if let Some(rename) = rename {
            if self.input.editing.get() == Some(rename.revision) {
                return Ok(());
            }
            // XAML indexes UTF-16 code units, the shared model counts characters.
            let count = rename
                .name
                .chars()
                .take(rename.select)
                .map(char::len_utf16)
                .sum::<usize>();
            field.SetText(&rename.name)?;
            editor.SetVisibility(Visibility::Visible)?;
            if editor.Focus(FocusState::Programmatic)? {
                field.Select(0, i32::try_from(count).unwrap_or(i32::MAX))?;
                self.input.editing.set(Some(rename.revision));
            }
        } else {
            self.input.editing.set(None);
            editor.SetVisibility(Visibility::Collapsed)?;
        }
        Ok(())
    }

    fn update_appearance(&mut self, preference: MenuAppearance) -> Result<()> {
        let theme = match preference {
            MenuAppearance::System => ElementTheme::Default,
            MenuAppearance::Dark => ElementTheme::Dark,
            MenuAppearance::Light => ElementTheme::Light,
        };
        if self.shell.RequestedTheme()? != theme {
            self.shell.SetRequestedTheme(theme)?;
        }
        let current = if super::super::system_contrast_colors().is_some() {
            MenuAppearance::System
        } else if self.shell.ActualTheme()? == ElementTheme::Dark {
            MenuAppearance::Dark
        } else {
            MenuAppearance::Light
        };
        if self.appearance.replace(current) != Some(current) {
            crate::set_menu_appearance(current);
            follow_caption(&self.window, current);
            if let Some(panel) = &self.assistant {
                follow_caption(&panel.window, current);
            }
            if let Some(preview) = &self.preview {
                follow_caption(&preview.window, current);
            }
        }
        Ok(())
    }

    fn set_more(&mut self, items: &[MenuItem]) -> Result<()> {
        let flyout = MenuFlyout::new()?;
        let lines = flyout.Items()?;
        let mut events = Vec::new();
        // Keep the command IDs of the application menu intact. Settings
        // is an additional shortcut just before Help, like the pane button.
        let mut index = 0;
        let split = items
            .iter()
            .position(|item| item.title() == Some("Help"))
            .unwrap_or(items.len());
        let (before, after) = items.split_at(split);
        menu::add_items(&lines, before, &mut index, &self.chosen, &mut events)?;
        lines.Append(&MenuFlyoutSeparator::new()?.cast::<MenuFlyoutItemBase>()?)?;
        let settings = MenuFlyoutItem::new()?;
        settings.SetText("Settings")?;
        settings.cast::<IUIElement>()?.SetAccessKey("S")?;
        settings
            .cast::<IControl>()?
            .SetIsEnabled(self.enabled.contains(&Command::Settings))?;
        let local = Local::new(Rc::clone(&self.input));
        events.push(settings.Click(move |_, _| {
            if let Some(input) = local.get() {
                input.send(Action::Invoke(Command::Settings));
            }
        })?);
        lines.Append(&settings.cast::<MenuFlyoutItemBase>()?)?;
        menu::add_items(&lines, after, &mut index, &self.chosen, &mut events)?;
        part::<IButton>(&self.shell, "More")?.SetFlyout(&flyout.cast::<FlyoutBase>()?)?;
        self.menu_events = events;
        Ok(())
    }

    fn update_strip(&mut self) -> Result<()> {
        let bar: IFrameworkElement = part(&self.shell, "Commands")?;
        let width = bar.ActualWidth()?;
        if width <= 0. {
            return Ok(());
        }
        let strip = Strip::at(width);
        if self.strip != Some(strip) {
            bar.cast::<ICommandBar>()?
                .SetDefaultLabelPosition(if strip.labels {
                    CommandBarDefaultLabelPosition::Right
                } else {
                    CommandBarDefaultLabelPosition::Collapsed
                })?;
            for (action, control) in &self.buttons {
                if control.cast::<IAppBarButton>().is_ok() {
                    control
                        .cast::<IUIElement>()?
                        .SetVisibility(if strip.shows(*action) {
                            Visibility::Visible
                        } else {
                            Visibility::Collapsed
                        })?;
                }
            }
            self.strip = Some(strip);
        }
        Ok(())
    }

    fn update_inspector(&mut self, model: Option<Inspector>) -> Result<()> {
        let grid: IFrameworkElement = part(&self.shell, "DetailsPane")?;
        let width = grid.ActualWidth()?;
        if width <= 0. {
            return Ok(());
        }
        let wide = width >= 850.;
        let pane = grid.cast::<ISplitView>()?;
        let resized = self.wide.replace(wide) != Some(wide);
        if resized {
            pane.SetDisplayMode(if wide {
                SplitViewDisplayMode::Inline
            } else {
                SplitViewDisplayMode::Overlay
            })?;
        }
        let open = pane.IsPaneOpen()?;
        // Never start with a light-dismiss overlay covering the list. When
        // the user closes it by clicking outside, update the menu check too.
        if model.is_some() && !wide && (resized || (self.inspector.is_some() && !open)) {
            self.input.send(Action::HideInspector);
            if open {
                pane.SetIsPaneOpen(false)?;
            }
            self.inspector = None;
            return Ok(());
        }
        if model != self.inspector {
            if let Some(item) = &model {
                part::<ITextBlock>(&self.shell, "ItemName")?.SetText(&item.title)?;
                part::<ITextBlock>(&self.shell, "ItemDetails")?.SetText(&item.properties)?;
            }
            self.inspector = model;
        }
        if open != self.inspector.is_some() {
            pane.SetIsPaneOpen(self.inspector.is_some())?;
        }
        Ok(())
    }

    fn refresh(&mut self) -> Result<()> {
        let mut actions = self.input.queue.take();
        if let Err(error) = file_drop::poll(&self.input, &mut actions) {
            eprintln!("arcforge: WinUI file paths: {error}");
            actions.push(Action::DropFailed);
        }
        self.row_menu.poll(&mut actions);
        if let Some(index) = self.chosen.take() {
            actions.push(Action::Menu(index));
        }
        let questions = match &self.questions {
            Some(prompts) => prompts,
            None => self.questions.insert(questions::Questions::new(
                self.owner.0.get(),
                self.shell.cast::<IUIElement>()?,
            )),
        };
        let state = if let Some(panel) = &self.assistant {
            panel.poll(&mut actions);
            panel.questions.during(|| {
                self.controller
                    .update(&self.owner, Some(&panel.owner), actions)
            })
        } else {
            questions.during(|| self.controller.update(&self.owner, None, actions))
        };
        if state.close {
            self.assistant.take();
            self.preview.take();
            self.input.closing.set(true);
            if let Err(error) = self.window.Close() {
                self.input.closing.set(false);
                return Err(error);
            }
            self.controller.closed();
            return self.timer.Stop();
        }
        self.update_appearance(state.appearance)?;
        let caption = self.appearance.unwrap_or(state.appearance);
        if let Some(form) = state.assistant {
            let update = || {
                let panel = match &mut self.assistant {
                    Some(panel) => panel,
                    None => self.assistant.insert(
                        assistant::Panel::open(&self.owner, caption).inspect_err(|error| {
                            eprintln!("arcforge: WinUI assistant setup: {error}")
                        })?,
                    ),
                };
                panel
                    .update(
                        form,
                        self.shell.RequestedTheme()?,
                        state.activate_assistant,
                        state.accept_files,
                        state.progress,
                    )
                    .inspect_err(|error| eprintln!("arcforge: WinUI assistant update: {error}"))
            };
            if let Err(error) = update() {
                self.assistant.take();
                self.input.send(Action::AssistantFailed(text(error)));
            }
        } else {
            self.assistant.take();
        }
        if let Some(preview) = state.preview {
            let viewer = match &mut self.preview {
                Some(viewer) => viewer,
                None => self
                    .preview
                    .insert(preview::Viewer::new(&self.input, caption)?),
            };
            viewer.update(preview, self.shell.RequestedTheme()?)?;
        } else {
            self.preview.take();
        }
        if state.title != self.title {
            self.window.SetTitle(&state.title)?;
            part::<ITitleBar>(&self.shell, "WindowTitle")?.SetTitle(&state.title)?;
            self.title = state.title;
        }
        if state.status != self.status {
            part::<ITextBlock>(&self.shell, "Status")?.SetText(&state.status)?;
            self.status = state.status;
        }
        let settings = state.settings.is_some();
        let switching = self.input.preferences.replace(settings) != settings;
        if self.enabled != state.enabled || self.show_document.is_none() || switching {
            for (action, control) in &self.buttons {
                control.SetIsEnabled(state.enabled.contains(action))?;
            }
            part::<ITitleBar>(&self.shell, "WindowTitle")?
                .SetIsBackButtonEnabled(settings || state.enabled.contains(&Command::Back))?;
            self.enabled = state.enabled;
        }
        if let Some(items) = state.menu {
            self.set_more(&items)?;
        }
        if let Some(items) = state.row_menu
            && let Err(error) = self.row_menu.show(
                &part(&self.shell, "Entries")?,
                self.input.menu_point.take(),
                &items,
            )
        {
            eprintln!("arcforge: WinUI menu: {error}");
            self.input.send(Action::AnswerRowMenu(None));
        }
        if let Some(listing) = state.listing {
            let count = listing.count;
            let selected = listing.selected.clone();
            self.input.syncing.set(true);
            self.input.home.set(false);
            self.input.row_presses.borrow_mut().clear();
            self.input.listing.replace(Some(listing));
            let list: IListViewBase = part(&self.shell, "Entries")?;
            list.cast::<IItemsControl>()?
                .SetItemsSource(&rows::indices(count)?)?;
            for index in selected {
                list.SelectRange(&ItemIndexRange::CreateInstance(index as i32, 1)?)?;
            }
            self.input.syncing.set(false);
        }
        if self.has_document != Some(state.has_document) {
            part::<IControl>(&self.shell, "Archive")?.SetIsEnabled(state.has_document)?;
            self.has_document = Some(state.has_document);
        }
        let show = state.has_document && !self.input.home.get();
        let editing = state.rename.is_some();
        if self.show_document != Some(show) || switching || editing != self.showing_editor {
            self.showing_editor = editing;
            for (name, visible) in [
                ("Preferences", settings),
                ("Workspace", !settings),
                ("Search", !settings),
            ] {
                part::<IUIElement>(&self.shell, name)?.SetVisibility(if visible {
                    Visibility::Visible
                } else {
                    Visibility::Collapsed
                })?;
            }
            for (name, visible) in [
                ("DetailsPane", show),
                ("Headings", show && !editing),
                ("Entries", show),
                ("Start", !show),
            ] {
                part::<IUIElement>(&self.shell, name)?.SetVisibility(if visible {
                    Visibility::Visible
                } else {
                    Visibility::Collapsed
                })?;
            }
            let nav: INavigationView = part(&self.shell, "Places")?;
            let item: IInspectable = if settings {
                nav.SettingsItem()?
            } else {
                part(&self.shell, if show { "Archive" } else { "Home" })?
            };
            nav.SetSelectedItem(&item)?;
            if switching && !settings {
                let target = if show { "Entries" } else { "HomeOpen" };
                part::<IUIElement>(&self.shell, target)?.Focus(FocusState::Programmatic)?;
            }
            self.show_document = Some(show);
        }
        if !settings {
            self.update_strip()?;
            if show {
                self.update_inspector(state.inspector)?;
            }
        }
        self.input.syncing.set(true);
        self.update_name(state.rename)?;
        let result = self
            .settings
            .update(&self.shell, &self.input, state.settings);
        self.input.syncing.set(false);
        result
    }
}

// The self-contained runtime uses registration-free WinRT activation,
// introduced in Windows 10 version 1903. Keep the 1809 shell usable.
fn supports_runtime(build: Option<u32>) -> bool {
    build.is_some_and(|number| number >= 18362)
}

#[cfg(test)]
mod tests {
    #[test]
    fn list_shortcuts_keep_clipboard_and_command_keys_separate() {
        use super::{Command, VirtualKey, list_shortcut};
        for (key, action) in [
            (VirtualKey::C, Command::Copy),
            (VirtualKey::X, Command::Cut),
            (VirtualKey::V, Command::Paste),
            (VirtualKey::Y, Command::Redo),
            (VirtualKey::Z, Command::Undo),
        ] {
            assert_eq!(list_shortcut(key, (true, false, false)), Some(action));
            assert_eq!(list_shortcut(key, (false, false, false)), None);
            assert_eq!(list_shortcut(key, (true, true, false)), None);
        }
        assert_eq!(list_shortcut(VirtualKey::Space, (true, false, false)), None);
        assert_eq!(list_shortcut(VirtualKey::F10, (false, false, true)), None);
        assert_eq!(
            list_shortcut(VirtualKey::Delete, (false, false, true)),
            None
        );
    }

    #[test]
    fn primary_commands_fit_the_space_left_of_the_single_more_button() {
        use super::{Command, Strip};
        let usual = Strip::at(520.);
        assert!(!usual.labels);
        assert!(usual.shows(Command::Delete));
        let short = Strip::at(190.);
        assert!(short.shows(Command::Add));
        assert!(!short.shows(Command::Preview));
        assert!(Strip::at(920.).labels);
        let shell = include_str!("desktop/shell.xaml");
        assert!(shell.contains(r#"OverflowButtonVisibility="Collapsed""#));
        assert!(shell.contains(r#"IsDynamicOverflowEnabled="False""#));
        assert_eq!(shell.matches(r#"x:Name="More""#).count(), 1);
    }

    #[test]
    fn only_known_builds_with_registration_free_activation_use_the_bundled_runtime() {
        for build in [None, Some(17763), Some(18361)] {
            assert!(!super::supports_runtime(build));
        }
        for build in [Some(18362), Some(22000), Some(26100)] {
            assert!(super::supports_runtime(build));
        }
    }
}
