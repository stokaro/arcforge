//! The native ArcForge window. WinUI owns the dispatcher and the control
//! tree. Events are queued during callbacks so changing a control, presenting
//! a panel or closing a window never reenters the document controller.

mod rows;

use std::cell::{Cell, RefCell};
use std::num::NonZeroIsize;
use std::ops::Range;
use std::rc::Rc;

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, Win32WindowHandle, WindowHandle,
};
use xaml_core::{EventRevoker, IInspectable, Interface, Result};

use super::bindings::*;
use super::{Local, application, menu, runtime, text};
use crate::MenuItem;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    New,
    Open,
    Extract,
    Add,
    Test,
    Save,
    Delete,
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
    Invoke(Command),
    Menu(usize),
    Search(String),
    Select(u64, Vec<Range<usize>>),
    Open(u64, usize),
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

pub struct Update {
    pub title: String,
    pub status: String,
    pub has_document: bool,
    pub enabled: Vec<Command>,
    pub listing: Option<Listing>,
    pub menu: Option<Vec<MenuItem>>,
    pub close: bool,
}

/// A parent for system file panels and secondary windows. It is borrowed
/// only during the call to the application, on the window thread.
pub struct Owner(NonZeroIsize);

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
    fn update(&mut self, owner: &Owner, actions: Vec<Action>) -> Update;
}

type ControllerBox = Box<dyn Controller>;

thread_local! {
    static PENDING: RefCell<Option<ControllerBox>> = const { RefCell::new(None) };
    static APPLICATION: RefCell<Option<Application>> = const { RefCell::new(None) };
    static LIVE: RefCell<Option<Session>> = const { RefCell::new(None) };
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
    runtime::beside_program()
        && !std::env::var_os("ARCFORGE_WINUI").is_some_and(|value| value == "0")
}

/// Run the application on the main thread. A runtime or XAML failure is
/// reported to the caller, which can still show a system error dialog.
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
        match Session::new(controller) {
            Ok(session) => LIVE.with(|slot| *slot.borrow_mut() = Some(session)),
            Err(error) => failed(error),
        }
    }
    Ok(())
}

fn part<T: Interface>(root: &IFrameworkElement, name: &str) -> Result<T> {
    root.FindName(name)?.cast()
}

#[derive(Default)]
struct Input {
    queue: RefCell<Vec<Action>>,
    listing: RefCell<Option<Listing>>,
    syncing: Cell<bool>,
    closing: Cell<bool>,
    home: Cell<bool>,
}

impl Input {
    fn send(&self, action: Action) {
        if !self.syncing.get() {
            self.queue.borrow_mut().push(action);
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

    fn fill(&self, args: &ContainerContentChangingEventArgs) -> Result<()> {
        if args.InRecycleQueue()? {
            return Ok(());
        }
        let Some(row) = self
            .listing
            .borrow()
            .as_ref()
            .and_then(|list| (list.read)(args.ItemIndex().ok()? as usize))
        else {
            return Ok(());
        };
        let container = args.ItemContainer()?;
        let root = container.cast::<IContentControl>()?.ContentTemplateRoot()?;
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

const BUTTONS: [(&str, Command); 13] = [
    ("Open", Command::Open),
    ("New", Command::New),
    ("HomeOpen", Command::Open),
    ("HomeNew", Command::New),
    ("Extract", Command::Extract),
    ("AddFiles", Command::Add),
    ("Test", Command::Test),
    ("Save", Command::Save),
    ("Delete", Command::Delete),
    ("ByName", Command::SortName),
    ("BySize", Command::SortSize),
    ("ByType", Command::SortKind),
    ("ByDate", Command::SortModified),
];

struct Session {
    events: Vec<EventRevoker>,
    menu_events: Vec<EventRevoker>,
    chosen: Rc<Cell<Option<usize>>>,
    timer: DispatcherQueueTimer,
    controller: ControllerBox,
    owner: Owner,
    window: Window,
    shell: IFrameworkElement,
    input: Rc<Input>,
    title: String,
    status: String,
    enabled: Vec<Command>,
    show_document: Option<bool>,
    revision: Option<u64>,
}

impl Session {
    fn new(controller: ControllerBox) -> Result<Self> {
        application::add_styles(&Application::Current()?)?;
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
            controller,
            timer,
            input: Rc::default(),
            events: Vec::new(),
            menu_events: Vec::new(),
            chosen: Rc::default(),
            title: String::new(),
            status: String::new(),
            enabled: Vec::new(),
            show_document: None,
            revision: None,
        };
        session.listen()?;
        session.window.Activate()?;
        session.timer.Start()?;
        Ok(session)
    }

    fn listen(&mut self) -> Result<()> {
        let events = &mut self.events;
        let shell = &self.shell;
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
        events.push(self.timer.Tick(|_, _| {
            LIVE.with(|slot| {
                if let Ok(mut live) = slot.try_borrow_mut()
                    && let Some(session) = live.as_mut()
                    && let Err(error) = session.refresh()
                {
                    failed(error);
                }
            });
        })?);
        for (name, action) in BUTTONS {
            let input = local();
            events.push(part::<IButtonBase>(shell, name)?.Click(move |_, _| {
                if let Some(input) = input.get() {
                    input.send(Action::Invoke(action));
                }
            })?);
        }
        let input = local();
        let search = part::<IAutoSuggestBox>(shell, "Search")?;
        events.push(search.TextChanged(move |sender, _| {
            if let Some(input) = input.get()
                && let Some(sender) = sender.as_ref()
                && let Ok(text) = sender.Text()
            {
                input.send(Action::Search(text));
            }
        })?);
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
                        "Activity" => input.send(Action::Invoke(Command::Activity)),
                        "Home" => input.home.set(true),
                        "Archive" => input.home.set(false),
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
                input.send(Action::Invoke(Command::Back));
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
        events.push(element.DoubleTapped(move |_, _| {
            if let (Some(input), Some(list)) = (input.get(), source.get()) {
                let _ = input.activate(list);
            }
        })?);
        let input = local();
        let source = Local::new(selector);
        events.push(element.KeyDown(move |_, args| {
            if let Some(args) = args.as_ref()
                && args.Key() == Ok(VirtualKey::Enter)
                && let (Some(input), Some(list)) = (input.get(), source.get())
            {
                let _ = args.SetHandled(true);
                let _ = input.activate(list);
            }
        })?);
        Ok(())
    }

    fn refresh(&mut self) -> Result<()> {
        let mut actions = self.input.queue.take();
        if let Some(index) = self.chosen.take() {
            actions.push(Action::Menu(index));
        }
        let state = self.controller.update(&self.owner, actions);
        if state.close {
            self.input.closing.set(true);
            self.timer.Stop()?;
            return self.window.Close();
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
        if self.enabled != state.enabled || self.show_document.is_none() {
            for (name, action) in BUTTONS {
                part::<IControl>(&self.shell, name)?
                    .SetIsEnabled(state.enabled.contains(&action))?;
            }
            part::<ITitleBar>(&self.shell, "WindowTitle")?
                .SetIsBackButtonEnabled(state.enabled.contains(&Command::Back))?;
            self.enabled = state.enabled;
        }
        if let Some(items) = state.menu {
            let flyout = MenuFlyout::new()?;
            let mut events = Vec::new();
            menu::add_items(&flyout.Items()?, &items, &mut 0, &self.chosen, &mut events)?;
            part::<IButton>(&self.shell, "More")?.SetFlyout(&flyout.cast::<FlyoutBase>()?)?;
            self.menu_events = events;
        }
        if let Some(listing) = state.listing {
            let count = listing.count;
            let selected = listing.selected.clone();
            self.input.syncing.set(true);
            self.input.home.set(false);
            self.revision = Some(listing.revision);
            self.input.listing.replace(Some(listing));
            let list: IListViewBase = part(&self.shell, "Entries")?;
            list.cast::<IItemsControl>()?
                .SetItemsSource(&rows::indices(count)?)?;
            for index in selected {
                list.SelectRange(&ItemIndexRange::CreateInstance(index as i32, 1)?)?;
            }
            self.input.syncing.set(false);
        }
        let show = state.has_document && !self.input.home.get();
        if self.show_document != Some(show) {
            for (name, visible) in [("Headings", show), ("Entries", show), ("Start", !show)] {
                part::<IUIElement>(&self.shell, name)?.SetVisibility(if visible {
                    Visibility::Visible
                } else {
                    Visibility::Collapsed
                })?;
            }
            let item: IInspectable = part(&self.shell, if show { "Archive" } else { "Home" })?;
            part::<INavigationView>(&self.shell, "Places")?.SetSelectedItem(&item)?;
            self.show_document = Some(show);
        }
        Ok(())
    }
}
