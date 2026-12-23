//! WinUI controls in a window that ArcForge draws (#965).
//!
//! A prototype behind the `winui` feature. The controls come from the Windows
//! App SDK runtime, which is not a part of Windows. ArcForge finds it beside
//! the program or as an installed package. Without it, every function here
//! returns the reason, and the caller shows the Win32 dialog or menu instead.
//!
//! WinUI runs on the thread of the windows. winit keeps the message loop, and
//! [`message_hook`] shows it every message first. Each surface is a child
//! window ("island") of the ArcForge window.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::rc::Rc;
use std::sync::OnceLock;
use std::thread::ThreadId;

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, MSG};
use xaml_core::Interface;

#[rustfmt::skip]
#[allow(clippy::all, dead_code, non_camel_case_types, non_snake_case, non_upper_case_globals, unused_qualifications)]
mod bindings {
    // The generated code names the crates that this package has renamed.
    use xaml_collections as windows_collections;
    use xaml_core as windows_core;
    use xaml_future as windows_future;
    include!("winui/bindings.rs");
}
mod application;
mod dialog;
mod menu;
mod runtime;
mod strip;
mod trace;
mod watch;

use bindings::*;
pub use dialog::{can_ask, show_dialog};
pub use menu::open_menu;
pub use strip::{CommandStrip, StripItem};

type Result<T> = std::result::Result<T, String>;

/// WinUI on this thread.
struct Xaml {
    /// Holds the styles of the controls for as long as WinUI runs.
    _application: Application,
    manager: WindowsXamlManager,
    queue: DispatcherQueueController,
}

thread_local! {
    static XAML: RefCell<Option<Result<Rc<Xaml>>>> = const { RefCell::new(None) };
}

type PreTranslate = unsafe extern "system" fn(*const MSG) -> i32;
/// `ContentPreTranslateMessage`, once WinUI runs.
static PRE_TRANSLATE: OnceLock<PreTranslate> = OnceLock::new();

fn text(error: xaml_core::Error) -> String {
    format!("{:#010x} {}", error.code().0, error.message())
}

impl Xaml {
    /// WinUI on this thread, started by the first call. A failure is final:
    /// a dialog must not wait for the runtime again each time.
    fn of_thread() -> Result<Rc<Self>> {
        if let Some(started) = XAML.with(|slot| slot.borrow().clone()) {
            return started;
        }
        let begun = std::time::Instant::now();
        let started = Self::start().map(Rc::new);
        match &started {
            Ok(_) => eprintln!("arcforge: WinUI started in {:?}", begun.elapsed()),
            Err(reason) => eprintln!("arcforge: WinUI is not available: {reason}"),
        }
        XAML.with(|slot| *slot.borrow_mut() = Some(started.clone()));
        started
    }

    fn start() -> Result<Self> {
        runtime::find()?;
        let queue = DispatcherQueueController::CreateOnCurrentThread().map_err(text)?;
        let application = application::create().map_err(text)?;
        let manager = WindowsXamlManager::InitializeForCurrentThread().map_err(text)?;
        application::add_styles(&application).map_err(text)?;
        let pre_translate = pre_translate()
            .ok_or("Microsoft.UI.Windowing.Core.dll has no ContentPreTranslateMessage")?;
        let _ = PRE_TRANSLATE.set(pre_translate);
        Ok(Self {
            _application: application,
            manager,
            queue,
        })
    }

    /// Run `work` once the calls that WinUI is making now have returned.
    fn later(&self, work: impl FnOnce() + 'static) -> Result<()> {
        let work = Local::new(Cell::new(Some(work)));
        let handler = DispatcherQueueHandler::new(move || {
            if let Some(work) = work.get().and_then(Cell::take) {
                work();
            }
        });
        let queue = self.queue.DispatcherQueue().map_err(text)?;
        match queue.TryEnqueueWithPriority(DispatcherQueuePriority::Low, &handler) {
            Ok(true) => Ok(()),
            Ok(false) => Err("the dispatcher queue is closed".into()),
            Err(error) => Err(text(error)),
        }
    }
}

/// `ContentPreTranslateMessage` of the loaded runtime.
fn pre_translate() -> Option<PreTranslate> {
    let library = super::wide("Microsoft.UI.Windowing.Core.dll");
    // SAFETY: `library` is NUL-terminated. The runtime has loaded or can load
    // this library of its own; it stays loaded with the runtime.
    let library = unsafe { LoadLibraryW(library.as_ptr()) };
    if library.is_null() {
        return None;
    }
    // SAFETY: The library is loaded and the name is NUL-terminated.
    let function =
        unsafe { GetProcAddress(library, c"ContentPreTranslateMessage".as_ptr().cast()) }?;
    // SAFETY: microsoft.ui.content.contentpretranslatemessage.h declares
    // `BOOL ContentPreTranslateMessage(const MSG*)` for this export.
    Some(unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, PreTranslate>(function)
    })
}

/// What winit calls with each message before it dispatches it. The hook
/// returns true for a message that WinUI has handled, such as a key for a
/// focused control. Pass it to `with_msg_hook` only.
pub fn message_hook() -> impl FnMut(*const c_void) -> bool + 'static {
    |message| {
        let Some(pre_translate) = PRE_TRANSLATE.get() else {
            return false;
        };
        // SAFETY: winit passes the MSG that its loop has just received.
        unsafe { pre_translate(message.cast()) != 0 }
    }
}

/// Stop WinUI on this thread, after its last surface and before the program
/// ends.
pub fn shutdown() {
    let started = XAML.with(|slot| slot.borrow_mut().replace(Err("ArcForge is closing".into())));
    if let Some(Ok(xaml)) = started {
        if let Ok(manager) = xaml.manager.cast::<IClosable>() {
            let _ = manager.Close();
        }
        if let Ok(queue) = xaml.queue.cast::<IDispatcherQueueController2>() {
            let _ = queue.ShutdownQueue();
        }
    }
}

/// A value of the window thread inside a handler, which the bindings require
/// to be `Send` and `Sync`. Other threads see nothing.
struct Local<T> {
    thread: ThreadId,
    value: ManuallyDrop<T>,
}

// SAFETY: `get` and `drop` touch the value on the thread that made it only.
unsafe impl<T> Send for Local<T> {}
// SAFETY: As above.
unsafe impl<T> Sync for Local<T> {}

impl<T> Local<T> {
    fn new(value: T) -> Self {
        Self {
            thread: std::thread::current().id(),
            value: ManuallyDrop::new(value),
        }
    }

    fn get(&self) -> Option<&T> {
        (std::thread::current().id() == self.thread).then_some(&*self.value)
    }
}

impl<T> Drop for Local<T> {
    fn drop(&mut self) {
        // On another thread the value leaks: a handler that outlives its
        // surface holds a few pointers.
        if std::thread::current().id() == self.thread {
            // SAFETY: Dropped once, here, on its own thread.
            unsafe { ManuallyDrop::drop(&mut self.value) };
        }
    }
}

/// A child window of `owner` that shows WinUI content.
struct Island {
    source: DesktopWindowXamlSource,
    bridge: IDesktopSiteBridge,
    root: Grid,
    /// `root` with the members of its base class.
    element: IFrameworkElement,
    owner: HWND,
    window: HWND,
    /// Dropped after `source`, which is in it.
    holder: Option<Holder>,
}

/// A plain child window between the ArcForge window and an island.
struct Holder(HWND);

impl Holder {
    fn new(owner: HWND) -> Option<Self> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_CONTROLPARENT,
            WS_VISIBLE,
        };
        std::env::var_os("ARCFORGE_WINUI_HOLDER")?;
        let class = super::wide("STATIC");
        // SAFETY: A system class and a live parent on this thread.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_CONTROLPARENT,
                class.as_ptr(),
                std::ptr::null(),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                0,
                0,
                1,
                1,
                owner,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        (!window.is_null()).then_some(Self(window))
    }
}

impl Drop for Holder {
    fn drop(&mut self) {
        // SAFETY: The window belongs to this thread; a destroyed one fails.
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow(self.0) };
    }
}

impl Island {
    fn new(owner: HWND, place: RECT) -> xaml_core::Result<Self> {
        let source = DesktopWindowXamlSource::new()?;
        let holder = Holder::new(owner);
        source.Initialize(WindowId {
            value: holder.as_ref().map_or(owner, |holder| holder.0) as usize as u64,
        })?;
        let site = source.SiteBridge()?;
        let bridge: IDesktopSiteBridge = site.cast()?;
        let window = bridge.WindowId()?.value as usize as HWND;
        let root = Grid::new()?;
        let island = Self {
            source,
            bridge,
            element: root.cast()?,
            root,
            owner,
            window,
            holder,
        };
        island.place(place)?;
        site.SetResizePolicy(ContentSizePolicy::ResizeContentToParentWindow)?;
        // Menus can leave the ArcForge window, and stay on the screen.
        island
            .source
            .cast::<IDesktopWindowXamlSource2>()?
            .SetShouldConstrainPopupsToWorkArea(true)?;
        island.set_theme()?;
        island.source.SetContent(&island.root)?;
        island.bridge.MoveInZOrderAtTop()?;
        island.bridge.Show()?;
        Ok(island)
    }

    /// Put the island at `place`, in client pixels of the owner.
    fn place(&self, mut place: RECT) -> xaml_core::Result<()> {
        if let Some(holder) = &self.holder {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                HWND_TOP, SWP_NOACTIVATE, SetWindowPos,
            };
            // SAFETY: A window of this thread.
            unsafe {
                SetWindowPos(
                    holder.0,
                    HWND_TOP,
                    place.left,
                    place.top,
                    (place.right - place.left).max(1),
                    (place.bottom - place.top).max(1),
                    SWP_NOACTIVATE,
                )
            };
            place.right -= std::mem::take(&mut place.left);
            place.bottom -= std::mem::take(&mut place.top);
        }
        self.bridge.MoveAndResize(RectInt32 {
            x: place.left,
            y: place.top,
            width: (place.right - place.left).max(1),
            height: (place.bottom - place.top).max(1),
        })
    }

    fn set_theme(&self) -> xaml_core::Result<()> {
        self.element.SetRequestedTheme(theme())
    }

    /// Give the keyboard to the island's window.
    fn focus_window(&self) {
        // SAFETY: The window belongs to this thread and lives in `source`.
        unsafe { SetFocus(self.window) };
    }

    /// Give the keyboard back to the ArcForge window.
    fn return_focus(&self) {
        // SAFETY: The owner belongs to this thread; a closed window fails.
        let before = trace::focus_changes(|| unsafe { SetFocus(self.owner) });
        // SAFETY: Reads the state of this thread.
        let after = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus() };
        eprintln!(
            "arcforge: keyboard from {before:?} to {:?}, now {after:?}, island {:?}",
            self.owner, self.window
        );
    }
}

impl Drop for Island {
    fn drop(&mut self) {
        let _ = self.source.SetContent(None::<&UIElement>);
        if let Ok(source) = self.source.cast::<IClosable>() {
            let _ = source.Close();
        }
    }
}

/// ArcForge's own appearance, which can differ from the system's.
fn theme() -> ElementTheme {
    if super::form::dark::chosen() {
        ElementTheme::Dark
    } else {
        ElementTheme::Light
    }
}

/// The client area below the title row, which keeps the caption buttons.
fn below_title(owner: HWND) -> RECT {
    let mut area = RECT::default();
    // SAFETY: Writes the client size of a window on this thread.
    unsafe { GetClientRect(owner, &raw mut area) };
    area.top = super::title_bar::extended_height(owner).min(area.bottom);
    area
}

fn string(value: &str) -> xaml_core::Result<xaml_core::IInspectable> {
    PropertyValue::CreateString(value)
}
