//! An OLE copy with deferred file paths. OLE owns the held gesture on the
//! window thread. Only a released offer can start the worker.
//! Explorer gets a private staging folder that goes after the drop, or
//! recovery-folder copies that stay unless Explorer reports that it copied
//! them; another app that takes the files gets recovery-folder copies that
//! stay.

use std::cell::{Cell, OnceCell, RefCell};
use std::mem::{ManuallyDrop, size_of};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Component, PathBuf, Prefix};
use std::ptr::{copy_nonoverlapping, null_mut};
use std::rc::Rc;
use std::sync::Arc;

use windows_api::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC, DV_E_LINDEX,
    E_ABORT, E_FAIL, E_NOTIMPL, E_POINTER, GlobalFree, OLE_E_ADVISENOTSUPPORTED, S_OK,
};
use windows_api::Win32::System::Com::{
    DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IBindCtx, IDataObject, IDataObject_Impl,
    IEnumFORMATETC, IEnumSTATDATA, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL, TYMED_ISTREAM,
};
use windows_api::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows_api::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_api::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, DoDragDrop, IDropSource,
    IDropSource_Impl, OleInitialize, OleUninitialize, ReleaseStgMedium,
};
use windows_api::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows_api::Win32::UI::Shell::{
    CFSTR_FILECONTENTS, CFSTR_FILEDESCRIPTORW, CFSTR_INDRAGLOOP, CFSTR_LOGICALPERFORMEDDROPEFFECT,
    CFSTR_PASTESUCCEEDED, CFSTR_PERFORMEDDROPEFFECT, DROPFILES, IDataObjectAsyncCapability,
    IDataObjectAsyncCapability_Impl, SHCreateStdEnumFmtEtc,
};
use windows_core::{BOOL, HRESULT, Interface, PCWSTR, Ref, implement};
use windows_sys::Win32::Foundation::{
    HWND, LPARAM, LRESULT, POINT, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{RDW_INTERNALPAINT, RDW_UPDATENOW, RedrawWindow};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GA_ROOT, GetAncestor, GetClassNameW, GetCursorPos, GetSystemMetrics, IDC_NO,
    IsWindow, LoadCursorW, MSG, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostMessageW,
    PostQuitMessage, QS_PAINT, QS_SENDMESSAGE, SM_SWAPBUTTON, SetCursor, WM_APP, WM_NCDESTROY,
    WM_PAINT, WM_QUIT, WindowFromPoint,
};

use crate::OwnerWindow;

mod virtual_files;
pub use virtual_files::{VirtualContent, VirtualFile};

const START_DRAG: u32 = WM_APP + 29;
const FINISH_DRAG: u32 = WM_APP + 30;
const CHECK_DRAG: u32 = WM_APP + 31;
const PENDING: HRESULT = HRESULT(0x8000000a_u32 as i32);

type Prepare = Box<dyn FnOnce() -> Result<PreparedDrop, String> + Send>;
type Describe = Box<dyn FnOnce() -> Result<Vec<VirtualFile>, String> + Send>;
type Keep = Box<dyn FnOnce() -> Result<(), String> + Send>;
type Cancel = Box<dyn Fn()>;
type WantsFrame = Box<dyn Fn() -> bool>;

/// The private staging lives at least until Explorer returns from Drop.
pub struct PreparedDrop {
    paths: Vec<PathBuf>,
    /// Retains a published staging tree if a stopped receiver may still use it.
    retain_stage: Option<Keep>,
    /// Records the files as given away when Explorer handed them to an app.
    keep: Option<Keep>,
}

impl PreparedDrop {
    pub fn staged(
        paths: Vec<PathBuf>,
        retain: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) -> Self {
        Self {
            paths,
            retain_stage: Some(Box::new(retain)),
            keep: None,
        }
    }

    /// Recovery-folder copies for Explorer, which can give the paths to an
    /// app instead of copying them: a drop on a shortcut or a program in
    /// its window starts the app with them. `keep` records the copies as
    /// given away. It runs only when Explorer took the drop without
    /// reporting a performed copy; otherwise the copies go with this value.
    pub fn unless_copied(
        paths: Vec<PathBuf>,
        keep: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) -> Self {
        Self {
            paths,
            retain_stage: None,
            keep: Some(Box::new(keep)),
        }
    }

    /// Files that stay after the drop, for an app that may keep using them.
    /// Their paths are converted here, so that a caller records the files
    /// as given away only once the paths can be given.
    pub fn kept(paths: Vec<PathBuf>) -> Result<Self, String> {
        Self {
            paths,
            retain_stage: None,
            keep: None,
        }
        .with_explorer_paths()
    }
    fn retain_after_drop(
        &mut self,
        outcome: HRESULT,
        negotiated: DROPEFFECT,
        copied: bool,
        published: bool,
        detached: bool,
    ) -> Option<Keep> {
        if detached && published {
            // Explorer may report a logical copy while it still needs the
            // paths. Retain them when the source stops before completion.
            self.keep.take().or_else(|| self.retain_stage.take())
        } else if copied {
            None
        } else if handed_to_app(outcome, negotiated, false) || (outcome.is_err() && published) {
            self.keep.take()
        } else {
            None
        }
    }

    fn with_explorer_paths(mut self) -> Result<Self, String> {
        self.paths = std::mem::take(&mut self.paths)
            .into_iter()
            .map(explorer_path)
            .collect::<Result<_, _>>()?;
        Ok(self)
    }
}

impl Drop for PreparedDrop {
    fn drop(&mut self) {
        let staging = self.retain_stage.take();
        let unkept = self.keep.take();
        if staging.is_some() || unkept.is_some() {
            // File handles can be released on the window thread. Remove the
            // private folder, or copies no app was given, on a worker even
            // when they contain many entries.
            let _ = std::thread::Builder::new()
                .name("archive-drop-cleanup".into())
                .spawn(move || drop((staging, unkept)));
        }
    }
}

pub enum DropCompletion {
    Copied,
    /// A receiver has the paths or stream, but no final copy receipt arrived.
    Published,
    Canceled,
    Failed(String),
}

struct Job {
    prepare: Prepare,
    describe: Describe,
    open: Prepare,
    cancel: Cancel,
    stopped: Box<dyn Fn() -> bool>,
    writing: Box<dyn Fn()>,
    wants_frame: WantsFrame,
    done: Box<dyn FnOnce(DropCompletion)>,
}

struct WindowState {
    live: Cell<bool>,
    active: Cell<bool>,
    took_release: Cell<bool>,
    release: Cell<Option<(usize, crate::DragRelease)>>,
    #[cfg(feature = "native-capture")]
    last_buttons: Cell<Option<(bool, bool, bool)>>,
    pending: RefCell<Option<Job>>,
    transfer: RefCell<Option<Transfer>>,
}

impl WindowState {
    fn abort(&self) {
        self.live.set(false);
        self.pending.take();
        if let Some(transfer) = self.transfer.take() {
            (transfer.cancel)();
            transfer.detach();
        }
    }

    fn transfer_finished(&self) -> bool {
        self.transfer.borrow().as_ref().is_some_and(|transfer| {
            transfer.operation.get().receipt().is_some() || (transfer.stopped)()
        })
    }

    fn finish_async(&self) {
        if self.transfer_finished()
            && let Some(transfer) = self.transfer.take()
        {
            if let Some((status, performed)) = transfer.operation.get().receipt() {
                transfer.finish(status, performed, false);
            } else {
                transfer.detach();
            }
            self.active.set(false);
        }
    }
}

/// Hands a row drag to OLE after the application has returned from its frame.
pub struct ArchiveDrag {
    window: HWND,
    state: Rc<WindowState>,
}

impl ArchiveDrag {
    pub fn attach(owner: OwnerWindow) -> Option<Self> {
        let window = owner as HWND;
        let state = Rc::new(WindowState {
            live: Cell::new(true),
            active: Cell::new(false),
            took_release: Cell::new(false),
            release: Cell::new(None),
            #[cfg(feature = "native-capture")]
            last_buttons: Cell::new(None),
            pending: RefCell::new(None),
            transfer: RefCell::new(None),
        });
        // SAFETY: Attachment and teardown run on the owning window thread.
        // The adapter retains the state until it removes this subclass.
        if unsafe {
            SetWindowSubclass(window, Some(window_message), 0, Rc::as_ptr(&state) as usize)
        } == 0
        {
            return None;
        }
        Some(Self { window, state })
    }

    /// The WinUI list has identified a row gesture. Stop watching it as
    /// soon as the user lets go or presses Escape, even inside the list.
    pub fn holding_gesture(&self) -> bool {
        self.state.live.get() && primary_down() && !key_down(VK_ESCAPE)
    }

    pub fn wants_outside_drag(&self) -> bool {
        self.state.live.get()
            && !self.state.active.get()
            && self.state.pending.borrow().is_none()
            && primary_down()
            && window_under_pointer().is_some_and(|window| window != self.window)
    }

    /// `prepare` writes what Explorer copies; `open` what another app gets.
    pub fn queue(
        &self,
        (prepare, describe): (
            impl FnOnce() -> Result<PreparedDrop, String> + Send + 'static,
            impl FnOnce() -> Result<Vec<VirtualFile>, String> + Send + 'static,
        ),
        open: impl FnOnce() -> Result<PreparedDrop, String> + Send + 'static,
        (cancel, stopped): (impl Fn() + 'static, impl Fn() -> bool + 'static),
        writing: impl Fn() + 'static,
        wants_frame: impl Fn() -> bool + 'static,
        done: impl FnOnce(DropCompletion) + 'static,
    ) -> bool {
        if !self.wants_outside_drag() {
            return false;
        }
        self.state.pending.replace(Some(Job {
            prepare: Box::new(prepare),
            describe: Box::new(describe),
            open: Box::new(open),
            cancel: Box::new(cancel),
            stopped: Box::new(stopped),
            writing: Box::new(writing),
            wants_frame: Box::new(wants_frame),
            done: Box::new(done),
        }));
        // SAFETY: The subclass is live and no pointer is passed in the message.
        if unsafe { PostMessageW(self.window, START_DRAG, 0, 0) } == 0 {
            self.state.pending.take();
            return false;
        }
        #[cfg(feature = "native-capture")]
        eprintln!("archive drop: queued an outside drag");
        true
    }

    /// Also observe cancellation during a frame. A target that never
    /// calls EndOperation must not hold an archive window open.
    pub fn poll_transfer(&self) {
        if self.state.transfer_finished() {
            // SAFETY: Post to the owning window so cleanup and its worker
            // cannot reenter an egui frame through a nested paint.
            unsafe { PostMessageW(self.window, FINISH_DRAG, 0, 0) };
        }
    }

    pub fn take_pointer_release(&self) -> bool {
        self.state.took_release.replace(false)
    }
}

impl Drop for ArchiveDrag {
    fn drop(&mut self) {
        if self.state.live.replace(false) {
            // SAFETY: This adapter installed the subclass on this window thread.
            unsafe { RemoveWindowSubclass(self.window, Some(window_message), 0) };
            self.state.abort();
        }
    }
}

unsafe extern "system" fn window_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    reference: usize,
) -> LRESULT {
    let pointer = reference as *const WindowState;
    // SAFETY: The adapter owns this Rc during registration. Keep it alive
    // throughout the nested OLE loop, including a reentrant window close.
    let state = unsafe {
        Rc::increment_strong_count(pointer);
        Rc::from_raw(pointer)
    };
    match message {
        WM_NCDESTROY => {
            state.abort();
            // SAFETY: This is the subclass registered for this live owner.
            unsafe { RemoveWindowSubclass(window, Some(window_message), 0) };
        }
        START_DRAG => {
            if let Some(job) = state.pending.take() {
                #[cfg(feature = "native-capture")]
                eprintln!(
                    "archive drop: dispatched with button down={}",
                    primary_down()
                );
                if primary_down() {
                    state.active.set(true);
                    state.took_release.set(true);
                    // SAFETY: Release the list's capture on the window thread
                    // before OLE captures the pointer for the native drag.
                    unsafe { ReleaseCapture() };
                    if let Some(transfer) = perform_drag(window, job, &state) {
                        if state.live.get() {
                            state.transfer.replace(Some(transfer));
                            state.finish_async();
                        } else {
                            (transfer.cancel)();
                            transfer.detach();
                        }
                    } else {
                        state.active.set(false);
                    }
                } else {
                    (job.done)(DropCompletion::Canceled);
                }
            }
            return 0;
        }
        CHECK_DRAG => {
            check_release(window, &state, wparam);
            return 0;
        }
        FINISH_DRAG => {
            state.finish_async();
            return 0;
        }
        _ => {}
    }
    // SAFETY: Original message and arguments for this window procedure.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

fn key_down(key: u16) -> bool {
    // SAFETY: The key is a Win32 virtual key and this reads keyboard state only.
    unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
}

pub(super) fn primary_down() -> bool {
    // SAFETY: SM_SWAPBUTTON reads the user's button mapping. GetAsyncKeyState
    // reports a physical button, even when Windows swaps the logical buttons.
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) != 0 };
    key_down(if swapped { VK_RBUTTON } else { VK_LBUTTON })
}

fn window_under_pointer() -> Option<HWND> {
    let mut point = POINT::default();
    // SAFETY: GetCursorPos writes a POINT, which is then passed by value.
    let window = unsafe {
        if GetCursorPos(&raw mut point) == 0 {
            return None;
        }
        GetAncestor(WindowFromPoint(point), GA_ROOT)
    };
    (!window.is_null()).then_some(window)
}

fn over_explorer() -> bool {
    let Some(window) = window_under_pointer() else {
        return false;
    };
    let mut class = [0; 32];
    // SAFETY: GetClassNameW writes at most the length of the local buffer.
    let count = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
    let name = &class[..count.max(0) as usize];
    ["CabinetWClass", "ExploreWClass"]
        .into_iter()
        .any(|expected| name.iter().copied().eq(expected.encode_utf16()))
}

/// Where the drop went, set when the button is released.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Receiver {
    Explorer,
    App,
}

// These callbacks use Rc and the window thread's message queue. Keep OLE's
// apartment proxy instead of advertising the free-threaded marshaler.
#[implement(IDropSource, Agile = false)]
struct Source {
    released: Rc<Cell<Option<Receiver>>>,
    /// The window under the pointer takes a copy, as its last feedback said.
    accepted: Cell<bool>,
    #[cfg(feature = "native-capture")]
    last_query: Cell<Option<(bool, bool)>>,
    #[cfg(feature = "native-capture")]
    last_feedback: Cell<Option<(bool, u32)>>,
    owner: HWND,
}

impl Source {
    fn new(released: Rc<Cell<Option<Receiver>>>, owner: HWND) -> Self {
        Self {
            released,
            accepted: Cell::new(false),
            #[cfg(feature = "native-capture")]
            last_query: Cell::new(None),
            #[cfg(feature = "native-capture")]
            last_feedback: Cell::new(None),
            owner,
        }
    }

    /// ArcForge's own window never takes the drop.
    fn over_owner(&self) -> bool {
        window_under_pointer() == Some(self.owner)
    }
}

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        use windows_api::Win32::System::SystemServices::MK_LBUTTON;

        #[cfg(feature = "native-capture")]
        {
            let keys = (escape.as_bool(), keys.contains(MK_LBUTTON));
            if self.last_query.replace(Some(keys)) != Some(keys) {
                eprintln!("archive drop: OLE escape={}, button={}", keys.0, keys.1);
            }
        }
        // Once OLE has captured the drag, use the logical button state
        // from the event it is processing. A second asynchronous read can
        // belong to a later gesture and miss the only release callback.
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.contains(MK_LBUTTON) {
            S_OK
        } else if over_explorer() {
            #[cfg(feature = "native-capture")]
            eprintln!("archive drop: released over Explorer");
            self.released.set(Some(Receiver::Explorer));
            DRAGDROP_S_DROP
        } else if self.accepted.get() && !self.over_owner() {
            self.released.set(Some(Receiver::App));
            DRAGDROP_S_DROP
        } else {
            DRAGDROP_S_CANCEL
        }
    }

    fn GiveFeedback(&self, effect: DROPEFFECT) -> HRESULT {
        let explorer = over_explorer();
        #[cfg(feature = "native-capture")]
        if self.last_feedback.replace(Some((explorer, effect.0))) != Some((explorer, effect.0)) {
            eprintln!(
                "archive drop: over Explorer={explorer}, effect={}",
                effect.0
            );
        }
        self.accepted
            .set(!explorer && effect.0 & DROPEFFECT_COPY.0 != 0 && !self.over_owner());
        if explorer || self.accepted.get() {
            DRAGDROP_S_USEDEFAULTCURSORS
        } else {
            // SAFETY: IDC_NO is the shared system cursor, which needs no release.
            unsafe { SetCursor(LoadCursorW(null_mut(), IDC_NO)) };
            S_OK
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum AsyncDrop {
    NotStarted,
    Running,
    Finished(HRESULT, DROPEFFECT),
    CopyReported,
    Closed,
}

impl AsyncDrop {
    fn receipt(self) -> Option<(HRESULT, DROPEFFECT)> {
        let (status, effect) = match self {
            Self::Finished(status, effect) => (status, effect),
            Self::CopyReported => (S_OK, DROPEFFECT_COPY),
            _ => return None,
        };
        // DoDragDrop has already accepted the transfer when EndOperation
        // reports success. Its effect still determines whether it copied.
        Some((
            if status.is_ok() {
                DRAGDROP_S_DROP
            } else {
                status
            },
            effect,
        ))
    }
}

#[implement(IDataObject, IDataObjectAsyncCapability, Agile = false)]
struct Offer {
    async_enabled: Cell<bool>,
    operation: Rc<Cell<AsyncDrop>>,
    writing: Box<dyn Fn()>,
    stopped: Rc<dyn Fn() -> bool>,
    released: Rc<Cell<Option<Receiver>>>,
    in_drag: u16,
    describe: RefCell<Option<Describe>>,
    virtual_formats: Option<VirtualFormats>,
    virtual_files: OnceCell<Option<VirtualOffer>>,
    feedback: [u16; 3],
    prepare: RefCell<Option<Prepare>>,
    open: RefCell<Option<Prepare>>,
    prepared: Rc<RefCell<Option<Result<PreparedDrop, String>>>>,
    /// Explorer reported a performed copy: it copied the files itself.
    copied: Rc<Cell<bool>>,
    published: Rc<Cell<bool>>,
    virtual_delivery: Rc<RefCell<Option<Result<(), String>>>>,
    cancel: Rc<dyn Fn()>,
    owner: HWND,
    wants_frame: Rc<dyn Fn() -> bool>,
}

#[derive(Clone, Copy)]
struct VirtualFormats {
    group: u16,
    contents: u16,
}

struct VirtualOffer {
    formats: VirtualFormats,
    descriptors: Vec<u8>,
    entries: Vec<VirtualFile>,
}

impl Offer {
    fn explorer_files(&self) -> Option<&VirtualOffer> {
        let explorer = match self.released.get() {
            Some(Receiver::Explorer) => true,
            Some(Receiver::App) => false,
            None => over_explorer(),
        };
        if !explorer || self.data_closed() {
            return None;
        }
        let formats = self.virtual_formats?;
        if let Some(cached) = self.virtual_files.get() {
            return cached.as_ref();
        }
        // Take the request before dispatching paints or other COM calls.
        // Only Explorer asks for this metadata; a drag to another app can
        // begin immediately and take the ordinary path offer.
        let describe = self.describe.take()?;
        let offer = run_worker(self.owner, describe, &*self.cancel, &*self.wants_frame)
            .ok()
            .and_then(|entries| {
                let descriptors = virtual_files::descriptors(&entries)?;
                Some(VirtualOffer {
                    formats,
                    descriptors,
                    entries,
                })
            });
        #[cfg(feature = "native-capture")]
        eprintln!("archive drop: supplied descriptors={}", offer.is_some());
        self.virtual_files.get_or_init(|| offer).as_ref()
    }

    fn data_closed(&self) -> bool {
        (self.stopped)()
            || matches!(
                self.operation.get(),
                AsyncDrop::Finished(..) | AsyncDrop::CopyReported | AsyncDrop::Closed
            )
    }

    fn post_completion(&self) {
        // SAFETY: No pointer is passed. The owner thread finishes only after
        // this COM call returns, or after DoDragDrop if it is still active.
        if !self.owner.is_null() {
            unsafe { PostMessageW(self.owner, FINISH_DRAG, 0, 0) };
        }
    }
}

impl Offer {
    fn prepare_paths(&self, receiver: Receiver) -> windows_core::Result<()> {
        if self.prepared.borrow().is_none() {
            let prepare = match receiver {
                Receiver::Explorer => self.prepare.take(),
                Receiver::App => self.open.take(),
            }
            .ok_or(PENDING)?;
            let result = run_worker(
                self.owner,
                move || prepare()?.with_explorer_paths(),
                &*self.cancel,
                &*self.wants_frame,
            );
            if self.data_closed() {
                return Err(E_ABORT.into());
            }
            self.prepared.replace(Some(result));
        }
        Ok(())
    }

    fn virtual_contents(&self, entry: &VirtualFile) -> windows_core::Result<STGMEDIUM> {
        let stream = if let Some(load) = &entry.contents {
            let load = Arc::clone(load);
            let prepare = move || {
                let content = load()?;
                virtual_files::background_stream(content).map_err(|error| error.to_string())
            };
            match run_worker(self.owner, prepare, &*self.cancel, &*self.wants_frame) {
                Ok(stream) => stream.resolve()?,
                Err(error) => {
                    self.virtual_delivery.replace(Some(Err(error)));
                    return Err(E_FAIL.into());
                }
            }
        } else {
            virtual_files::empty_stream()
        };
        if self.data_closed() {
            return Err(E_ABORT.into());
        }
        Ok(virtual_files::medium(stream))
    }
}

impl IDataObject_Impl for Offer_Impl {
    fn GetData(&self, format: *const FORMATETC) -> windows_core::Result<STGMEDIUM> {
        self.QueryGetData(format).ok()?;
        // SAFETY: QueryGetData checked this caller-owned input pointer.
        let format = unsafe { &*format };
        if format.cfFormat == self.in_drag {
            return medium(&u32::from(self.released.get().is_none()).to_le_bytes());
        }
        if self.data_closed() {
            return Err(E_ABORT.into());
        }
        let virtual_entry = if format.cfFormat != CF_HDROP.0
            && let Some(files) = self.explorer_files()
        {
            if format.cfFormat == files.formats.group {
                return medium(&files.descriptors);
            }
            if format.cfFormat == files.formats.contents {
                let index = usize::try_from(format.lindex).map_err(|_| DV_E_LINDEX)?;
                Some(files.entries.get(index).ok_or(DV_E_LINDEX)?)
            } else {
                None
            }
        } else {
            None
        };
        let Some(receiver) = self.released.get() else {
            return Err(PENDING.into());
        };
        let mut result = if let Some(entry) = virtual_entry {
            let result = self.virtual_contents(entry)?;
            #[cfg(feature = "native-capture")]
            eprintln!(
                "archive drop: streamed a virtual file at index {}",
                format.lindex
            );
            result
        } else {
            self.prepare_paths(receiver)?;
            let prepared = self.prepared.borrow();
            let Some(Ok(prepared)) = prepared.as_ref() else {
                return Err(E_FAIL.into());
            };
            medium(&file_list(&prepared.paths).ok_or(DV_E_FORMATETC)?)?
        };
        if self.data_closed() {
            // SAFETY: OLE has not received this owned medium.
            unsafe { ReleaseStgMedium(&raw mut result) };
            return Err(E_ABORT.into());
        }
        if virtual_entry.is_some() {
            if self.virtual_delivery.borrow().is_none() {
                self.virtual_delivery.replace(Some(Ok(())));
            }
        } else {
            self.published.set(true);
        }
        Ok(result)
    }

    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT {
        // SAFETY: COM supplies a live FORMATETC for this call, or null.
        let Some(format) = (unsafe { format.as_ref() }) else {
            return E_POINTER;
        };
        if format.dwAspect != DVASPECT_CONTENT.0 {
            return DV_E_FORMATETC;
        }
        let files = self
            .virtual_formats
            .filter(|formats| {
                format.cfFormat == formats.group || format.cfFormat == formats.contents
            })
            .and_then(|_| self.explorer_files());
        if let Some(files) = files
            && format.cfFormat == files.formats.contents
        {
            let present = format.lindex == -1
                || usize::try_from(format.lindex).is_ok_and(|index| index < files.entries.len());
            return if present && format.tymed & TYMED_ISTREAM.0 as u32 != 0 {
                S_OK
            } else {
                DV_E_FORMATETC
            };
        }
        if (format.cfFormat == CF_HDROP.0
            || format.cfFormat == self.in_drag
            || files.is_some_and(|files| format.cfFormat == files.formats.group))
            && format.lindex == -1
            && format.tymed & TYMED_HGLOBAL.0 as u32 != 0
        {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    fn EnumFormatEtc(&self, direction: u32) -> windows_core::Result<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        let format = |cf_format, tymed: i32| FORMATETC {
            cfFormat: cf_format,
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: tymed as u32,
            ..FORMATETC::default()
        };
        let mut formats = Vec::with_capacity(4);
        if let Some(files) = self.explorer_files() {
            formats.push(format(files.formats.group, TYMED_HGLOBAL.0));
            formats.push(format(files.formats.contents, TYMED_ISTREAM.0));
        }
        formats.push(format(CF_HDROP.0, TYMED_HGLOBAL.0));
        formats.push(format(self.in_drag, TYMED_HGLOBAL.0));
        // SAFETY: The shell copies these input records into its enumerator.
        unsafe { SHCreateStdEnumFmtEtc(&formats) }
    }

    fn SetData(
        &self,
        format: *const FORMATETC,
        data: *const STGMEDIUM,
        release: BOOL,
    ) -> windows_core::Result<()> {
        // SAFETY: A non-null format points to the caller's record for this call.
        let Some(format) = (unsafe { format.as_ref() }) else {
            return Err(E_POINTER.into());
        };
        if data.is_null() || !self.feedback.contains(&format.cfFormat) {
            return Err(DV_E_FORMATETC.into());
        }
        // Explorer sets the performed effect after it copied the files into
        // a folder, and never when it gave their paths to an app.
        // SAFETY: The caller's medium is live for this call.
        let effect = unsafe { medium_value(data) };
        if release.as_bool() {
            // SAFETY: With release set, the caller transfers the medium to us.
            unsafe { ReleaseStgMedium(data.cast_mut()) };
        }
        #[cfg(feature = "native-capture")]
        eprintln!(
            "archive drop: Shell feedback slot {:?}, effect {effect:?}",
            self.feedback.iter().position(|id| *id == format.cfFormat)
        );
        if reports_copy(format.cfFormat, &self.feedback, effect) {
            self.copied.set(true);
        }
        // Explorer reports the logical effect while its worker can still be
        // copying. The performed effect reports the finished folder copy,
        // even on Shell versions that omit EndOperation for this transfer.
        if format.cfFormat == self.feedback[0]
            && effect == Some(DROPEFFECT_COPY.0)
            && (self.published.get() || matches!(*self.virtual_delivery.borrow(), Some(Ok(()))))
            && self.released.get() == Some(Receiver::Explorer)
            && self.operation.get() == AsyncDrop::Running
        {
            self.operation.set(AsyncDrop::CopyReported);
            #[cfg(feature = "native-capture")]
            eprintln!("archive drop: Explorer reported the finished copy");
            self.post_completion();
        }
        Ok(())
    }

    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, output: *mut FORMATETC) -> HRESULT {
        // SAFETY: COM supplies one writable output record or null.
        if let Some(output) = unsafe { output.as_mut() } {
            output.ptd = null_mut();
        }
        E_NOTIMPL
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> windows_core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn DAdvise(
        &self,
        _: *const FORMATETC,
        _: u32,
        _: Ref<IAdviseSink>,
    ) -> windows_core::Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _: u32) -> windows_core::Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> windows_core::Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

impl IDataObjectAsyncCapability_Impl for Offer_Impl {
    fn SetAsyncMode(&self, enabled: BOOL) -> windows_core::Result<()> {
        self.async_enabled.set(enabled.as_bool());
        Ok(())
    }

    fn GetAsyncMode(&self) -> windows_core::Result<BOOL> {
        Ok(self.async_enabled.get().into())
    }

    fn StartOperation(&self, _: Ref<IBindCtx>) -> windows_core::Result<()> {
        if self.data_closed()
            || !self.async_enabled.get()
            || self.released.get().is_none()
            || self.operation.get() != AsyncDrop::NotStarted
        {
            return Err(E_FAIL.into());
        }
        self.operation.set(AsyncDrop::Running);
        #[cfg(feature = "native-capture")]
        eprintln!("archive drop: OLE started an asynchronous transfer");
        (self.writing)();
        Ok(())
    }

    fn InOperation(&self) -> windows_core::Result<BOOL> {
        Ok((self.operation.get() == AsyncDrop::Running).into())
    }

    fn EndOperation(
        &self,
        status: HRESULT,
        _: Ref<IBindCtx>,
        effects: u32,
    ) -> windows_core::Result<()> {
        match self.operation.get() {
            AsyncDrop::Running | AsyncDrop::CopyReported => {}
            // The window already processed the copy receipt or stopped.
            AsyncDrop::Closed => return Ok(()),
            _ => return Err(E_FAIL.into()),
        }
        self.operation
            .set(AsyncDrop::Finished(status, DROPEFFECT(effects)));
        #[cfg(feature = "native-capture")]
        eprintln!("archive drop: OLE ended an asynchronous transfer");
        self.post_completion();
        Ok(())
    }
}

struct OleApartment;

impl OleApartment {
    fn enter() -> windows_core::Result<Self> {
        // SAFETY: The guard is created on the window thread and stays there
        // until its related drag interfaces have been released.
        unsafe { OleInitialize(None) }?;
        Ok(Self)
    }
}

impl Drop for OleApartment {
    fn drop(&mut self) {
        // SAFETY: This pairs with the successful initialization above.
        unsafe { OleUninitialize() };
    }
}

struct Transfer {
    operation: Rc<Cell<AsyncDrop>>,
    prepared: Rc<RefCell<Option<Result<PreparedDrop, String>>>>,
    copied: Rc<Cell<bool>>,
    published: Rc<Cell<bool>>,
    virtual_delivery: Rc<RefCell<Option<Result<(), String>>>>,
    cancel: Rc<dyn Fn()>,
    wants_frame: Rc<dyn Fn() -> bool>,
    stopped: Rc<dyn Fn() -> bool>,
    owner: HWND,
    negotiated: DROPEFFECT,
    done: Box<dyn FnOnce(DropCompletion)>,
    // Keep an OLE reference after DoDragDrop returns. The field order
    // releases the interface before balancing OleInitialize.
    _data: IDataObject,
    _apartment: OleApartment,
}

impl Transfer {
    fn detach(self) {
        self.finish(DRAGDROP_S_CANCEL, DROPEFFECT_NONE, true);
    }

    fn finish(self, outcome: HRESULT, performed: DROPEFFECT, detached: bool) {
        self.operation.set(AsyncDrop::Closed);
        let mut prepared = self.prepared.take();
        let copied = self.copied.get() || performed.0 & DROPEFFECT_COPY.0 != 0;
        let keep = prepared
            .as_mut()
            .and_then(|prepared| prepared.as_mut().ok())
            .and_then(|prepared| {
                prepared.retain_after_drop(
                    outcome,
                    self.negotiated,
                    copied,
                    self.published.get(),
                    detached,
                )
            });
        let result = if let Some(keep) = keep
            && let Err(error) = run_worker(self.owner, keep, &*self.cancel, &*self.wants_frame)
        {
            DropCompletion::Failed(error)
        } else {
            let virtual_delivery = self.virtual_delivery.take();
            let published = self.published.get() || matches!(virtual_delivery, Some(Ok(())));
            match (prepared, virtual_delivery) {
                (Some(Ok(_)), _) | (_, Some(Ok(())))
                    if !detached
                        && outcome == DRAGDROP_S_DROP
                        && self.negotiated == DROPEFFECT_COPY =>
                {
                    DropCompletion::Copied
                }
                _ if detached || (self.stopped)() => {
                    if published {
                        DropCompletion::Published
                    } else {
                        DropCompletion::Canceled
                    }
                }
                (Some(Err(error)), _) | (_, Some(Err(error))) => DropCompletion::Failed(error),
                _ if outcome.is_err() => DropCompletion::Failed(outcome.message()),
                _ => DropCompletion::Canceled,
            }
        };
        (self.done)(result);
    }
}

/// A low-priority WM_TIMER on the WinUI window can go undelivered
/// throughout DoDragDrop. Send a bounded request to sample the button on
/// the UI thread instead. The worker has no access to the data object or
/// the window state. Dropping the sender stops it, including on unwind.
fn watch_release(owner: HWND, state: &WindowState) -> Option<std::sync::mpsc::Sender<()>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{RecvTimeoutError, channel};
    use std::time::Duration;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::Pointer::IsMouseInPointerEnabled;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowThreadProcessId, SMTO_ABORTIFHUNG, SMTO_BLOCK, SMTO_ERRORONEXIT,
        SendMessageTimeoutW,
    };

    // SAFETY: Read the input mode and the ID of this window thread.
    if unsafe { IsMouseInPointerEnabled() } == 0 {
        return None;
    }
    let thread = unsafe { GetCurrentThreadId() };
    let handle = owner as isize;
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (stop, ended) = channel();
    std::thread::Builder::new()
        .name("drag-release".into())
        .spawn(move || {
            let owner = handle as HWND;
            while ended.recv_timeout(Duration::from_millis(50)) == Err(RecvTimeoutError::Timeout) {
                // SAFETY: A private notification with a sequence number,
                // no pointers. Reject a destroyed or reused window. The
                // subclass ignores late calls from a previous gesture.
                unsafe {
                    if GetWindowThreadProcessId(owner, null_mut()) != thread {
                        break;
                    }
                    SendMessageTimeoutW(
                        owner,
                        CHECK_DRAG,
                        id,
                        0,
                        SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                        150,
                        null_mut(),
                    );
                }
            }
        })
        .ok()?;
    state.release.set(Some((id, crate::DragRelease::default())));
    #[cfg(feature = "native-capture")]
    state.last_buttons.set(None);
    Some(stop)
}

/// WinUI can consume the whole pointer stream. OLE needs movement to
/// track the current destination as well as button-up to finish. Only
/// relay observed changes to OLE's hidden capture on this UI thread.
fn check_release(owner: HWND, state: &WindowState, gesture: usize) {
    use windows_api::Win32::System::SystemServices::{MK_CONTROL, MK_LBUTTON, MK_SHIFT};
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetCapture, GetKeyState, VK_CONTROL, VK_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowThreadProcessId, IsWindowVisible, WM_LBUTTONUP, WM_MOUSEMOVE,
    };

    let Some((id, mut release)) = state.release.get() else {
        return;
    };
    if gesture != id || !state.live.get() {
        return;
    }
    // SAFETY: GetCapture returns a handle for this thread's input queue.
    // Reject visible windows and any other thread sharing the queue.
    let window = unsafe { GetCapture() };
    let mut class = [0; 32];
    let local = !window.is_null()
        && window != owner
        && unsafe {
            GetWindowThreadProcessId(window, null_mut()) == GetCurrentThreadId()
                && IsWindowVisible(window) == 0
                && {
                    let len = GetClassNameW(window, class.as_mut_ptr(), class.len() as i32);
                    class[..len.max(0) as usize]
                        .iter()
                        .copied()
                        .eq("CLIPBRDWNDCLASS".encode_utf16())
                }
        };
    // SAFETY: Read the logical button in the current thread's input queue.
    let logical = unsafe { GetKeyState(i32::from(VK_LBUTTON)) < 0 };
    let physical = primary_down();
    let relay = release.sample(
        local.then_some(window as isize),
        logical || physical,
        key_down(VK_ESCAPE),
    );
    #[cfg(feature = "native-capture")]
    if state.last_buttons.replace(Some((local, logical, physical)))
        != Some((local, logical, physical))
    {
        eprintln!(
            "archive drop: local capture={local}, logical button={logical}, physical button={physical}, no capture={}",
            window.is_null()
        );
    }
    let mut point = POINT::default();
    // SAFETY: Local storage for both coordinates. Check capture and the
    // real button a second time before posting. No messages go to Explorer.
    let located = local
        && unsafe {
            GetCursorPos(&raw mut point) != 0
                && ScreenToClient(window, &raw mut point) != 0
                && GetCapture() == window
        };
    let moved =
        located && physical && logical && release.moved(window as isize, [point.x, point.y]);
    state.release.set(Some((id, release)));
    if !located || !(relay || moved) || key_down(VK_ESCAPE) || primary_down() != moved {
        return;
    }
    let mut keys = 0;
    for (key, mask) in [(VK_CONTROL, MK_CONTROL), (VK_SHIFT, MK_SHIFT)] {
        // SAFETY: Read the modifiers of this UI thread, just like the button.
        if unsafe { GetKeyState(i32::from(key)) < 0 } {
            keys |= mask.0;
        }
    }
    let message = if moved {
        keys |= MK_LBUTTON.0;
        WM_MOUSEMOVE
    } else {
        WM_LBUTTONUP
    };
    let position = (point.x as u16 as isize) | ((point.y as u16 as isize) << 16);
    // SAFETY: The validated capture belongs to this loop. No pointers.
    let _posted = unsafe { PostMessageW(window, message, keys as usize, position) };
    #[cfg(feature = "native-capture")]
    eprintln!("archive drop: forwarded mouse event {message}={_posted}");
}

fn perform_drag(owner: HWND, job: Job, state: &WindowState) -> Option<Transfer> {
    let Job {
        prepare,
        describe,
        open,
        cancel,
        stopped,
        writing,
        wants_frame,
        done,
    } = job;
    let apartment = match OleApartment::enter() {
        Ok(apartment) => apartment,
        Err(error) => {
            done(DropCompletion::Failed(error.to_string()));
            return None;
        }
    };
    let register = |name: PCWSTR| {
        // SAFETY: The registered names are static null-terminated literals.
        unsafe { RegisterClipboardFormatW(name) as u16 }
    };
    let in_drag = register(CFSTR_INDRAGLOOP);
    let feedback = [
        CFSTR_PERFORMEDDROPEFFECT,
        CFSTR_LOGICALPERFORMEDDROPEFFECT,
        CFSTR_PASTESUCCEEDED,
    ]
    .map(register);
    if in_drag == 0 || feedback.contains(&0) {
        done(DropCompletion::Failed(
            "Windows could not register the file drop formats".into(),
        ));
        return None;
    }
    let group = register(CFSTR_FILEDESCRIPTORW);
    let contents = register(CFSTR_FILECONTENTS);
    let virtual_formats =
        (group != 0 && contents != 0).then_some(VirtualFormats { group, contents });
    let released = Rc::new(Cell::new(None));
    let prepared = Rc::new(RefCell::new(None));
    let copied = Rc::new(Cell::new(false));
    let published = Rc::new(Cell::new(false));
    let virtual_delivery = Rc::new(RefCell::new(None));
    let operation = Rc::new(Cell::new(AsyncDrop::NotStarted));
    let cancel: Rc<dyn Fn()> = Rc::from(cancel);
    let wants_frame: Rc<dyn Fn() -> bool> = Rc::from(wants_frame);
    let stopped: Rc<dyn Fn() -> bool> = Rc::from(stopped);
    let data: IDataObject = Offer {
        async_enabled: Cell::new(false),
        operation: operation.clone(),
        writing,
        stopped: stopped.clone(),
        released: released.clone(),
        in_drag,
        describe: RefCell::new(Some(describe)),
        virtual_formats,
        virtual_files: OnceCell::new(),
        feedback,
        prepare: RefCell::new(Some(prepare)),
        open: RefCell::new(Some(open)),
        prepared: prepared.clone(),
        copied: copied.clone(),
        published: published.clone(),
        virtual_delivery: virtual_delivery.clone(),
        cancel: cancel.clone(),
        owner,
        wants_frame: wants_frame.clone(),
    }
    .into();
    let mode = data
        .cast::<IDataObjectAsyncCapability>()
        .and_then(|capability| {
            // SAFETY: This is our data object on its creating apartment.
            unsafe { capability.SetAsyncMode(true) }
        });
    if let Err(error) = mode {
        done(DropCompletion::Failed(error.to_string()));
        return None;
    }
    let source: IDropSource = Source::new(released, owner).into();
    let mut effect = DROPEFFECT_NONE;
    let watcher = watch_release(owner, state);
    #[cfg(feature = "native-capture")]
    eprintln!("archive drop: watching release={}", watcher.is_some());
    // SAFETY: The interfaces live through the modal loop, and effect is writable.
    let outcome = unsafe { DoDragDrop(&data, &source, DROPEFFECT_COPY, &raw mut effect) };
    state.release.set(None);
    drop(watcher);
    #[cfg(feature = "native-capture")]
    eprintln!(
        "archive drop: OLE drag returned {outcome:?}, effect {}",
        effect.0
    );
    drop(source);
    let transfer = Transfer {
        operation,
        prepared,
        copied,
        published,
        virtual_delivery,
        cancel,
        wants_frame,
        stopped,
        owner,
        negotiated: effect,
        done,
        _data: data,
        _apartment: apartment,
    };
    if outcome == DRAGDROP_S_DROP {
        if transfer.operation.get() == AsyncDrop::Running {
            #[cfg(feature = "native-capture")]
            eprintln!("archive drop: returned to the window during the OLE transfer");
            return Some(transfer);
        }
        if let Some((result, effect)) = transfer.operation.get().receipt() {
            transfer.finish(result, effect, false);
            return None;
        }
    }
    transfer.finish(outcome, DROPEFFECT_NONE, false);
    None
}

/// Run `work` on a worker while the window thread paints, as OLE's modal
/// loop leaves it no other chance.
fn run_worker<T: Send + 'static>(
    owner: HWND,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
    cancel: &dyn Fn(),
    wants_frame: &dyn Fn() -> bool,
) -> Result<T, String> {
    // SAFETY: Default security and an unnamed auto-reset event. Transfer its
    // ownership exactly once to OwnedHandle when creation succeeds.
    let event = unsafe { CreateEventW(null_mut(), 0, 0, null_mut()) };
    if event.is_null() {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: event is valid and uniquely owned here.
    let event = Arc::new(unsafe { OwnedHandle::from_raw_handle(event) });
    let completed = event.clone();
    let worker = std::thread::Builder::new()
        .name("archive-drop".into())
        .spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            // SAFETY: The owned handle remains live through this worker callback.
            unsafe { SetEvent(completed.as_raw_handle()) };
            result
        })
        .map_err(|error| error.to_string())?;
    let handle = event.as_raw_handle();
    let mut quit = None;
    loop {
        // SAFETY: The one wait handle stays open. Process window paints and
        // synchronous messages, leaving gesture input to the OLE loop.
        let state = unsafe {
            MsgWaitForMultipleObjectsEx(1, &raw const handle, 35, QS_PAINT | QS_SENDMESSAGE, 0)
        };
        if state == WAIT_OBJECT_0 {
            break;
        }
        if state == WAIT_OBJECT_0 + 1 {
            let mut message = MSG::default();
            // SAFETY: The queue owns the messages; DispatchMessageW consumes
            // only the paint just removed into our initialized MSG storage.
            unsafe {
                if PeekMessageW(&raw mut message, null_mut(), WM_PAINT, WM_PAINT, PM_REMOVE) != 0 {
                    if message.message == WM_QUIT {
                        quit = Some(message.wParam as i32);
                        cancel();
                    } else {
                        DispatchMessageW(&raw const message);
                    }
                }
            }
        } else if state != WAIT_TIMEOUT {
            cancel();
            break;
        }
        if key_down(VK_ESCAPE) {
            cancel();
        }
        if quit.is_none() && wants_frame() {
            // SAFETY: As with native menu tracking, send a paint on the owner
            // thread. Winit's posted user event remains queued until OLE ends.
            unsafe {
                if IsWindow(owner) != 0 {
                    RedrawWindow(
                        owner,
                        std::ptr::null(),
                        null_mut(),
                        RDW_INTERNALPAINT | RDW_UPDATENOW,
                    );
                }
            }
        }
    }
    let result = worker
        .join()
        .ok()
        .and_then(Result::ok)
        .ok_or_else(|| "The archive drop worker stopped unexpectedly".to_owned());
    if let Some(code) = quit {
        // SAFETY: PeekMessage can remove WM_QUIT even with a paint filter.
        // Give the original exit code back to the owning thread's event loop.
        unsafe { PostQuitMessage(code) };
    }
    result?
}

fn explorer_path(path: PathBuf) -> Result<PathBuf, String> {
    // The private staging root is canonicalized for filesystem operations.
    // Send the Shell a drive or UNC path only when conversion keeps its target.
    let path = super::shell_parsing_path(path);
    if path.is_absolute()
        && matches!(
            path.components().next(),
            Some(Component::Prefix(prefix))
                if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::UNC(..))
        )
    {
        Ok(path)
    } else {
        Err("The temporary file path could not be opened by File Explorer".into())
    }
}

fn file_list(paths: &[PathBuf]) -> Option<Vec<u8>> {
    if paths.is_empty() {
        return None;
    }
    let header = size_of::<DROPFILES>() as u32;
    let mut bytes = header.to_le_bytes().to_vec();
    bytes.extend([0; 12]); // Point and fNC are zero.
    bytes.extend(1u32.to_le_bytes()); // fWide is true.
    for path in paths {
        if !path.is_absolute() {
            return None;
        }
        for unit in path.as_os_str().encode_wide() {
            if unit == 0 {
                return None;
            }
            bytes.extend(unit.to_le_bytes());
        }
        bytes.extend(0u16.to_le_bytes());
    }
    bytes.extend(0u16.to_le_bytes());
    Some(bytes)
}

/// Whether a feedback format Explorer sets says that it copied the files.
fn reports_copy(format: u16, feedback: &[u16; 3], value: Option<u32>) -> bool {
    let [performed, logical, _pasted] = *feedback;
    (format == performed || format == logical)
        && value.is_some_and(|effect| effect & DROPEFFECT_COPY.0 != 0)
}

/// The DWORD a feedback medium holds.
///
/// # Safety
///
/// `data` is null or points to a live medium for the duration of the call.
unsafe fn medium_value(data: *const STGMEDIUM) -> Option<u32> {
    // SAFETY: The caller guarantees the pointer.
    let medium = unsafe { data.as_ref() }?;
    if medium.tymed != TYMED_HGLOBAL.0 as u32 {
        return None;
    }
    // SAFETY: An HGLOBAL medium holds a live global handle.
    let memory = unsafe { medium.u.hGlobal };
    // SAFETY: GlobalSize and GlobalLock accept any global handle.
    if unsafe { GlobalSize(memory) } < size_of::<u32>() {
        return None;
    }
    // SAFETY: As above; the lock is paired with the unlock below.
    let bytes = unsafe { GlobalLock(memory) }.cast::<u8>();
    if bytes.is_null() {
        return None;
    }
    let mut value = [0; 4];
    // SAFETY: The locked block holds at least four bytes.
    unsafe {
        copy_nonoverlapping(bytes, value.as_mut_ptr(), value.len());
        let _ = GlobalUnlock(memory);
    }
    Some(u32::from_le_bytes(value))
}

/// Whether a drop released over Explorer gave the paths to an app: Explorer
/// took it with the copy effect but did not report copying the files.
fn handed_to_app(outcome: HRESULT, effect: DROPEFFECT, copied: bool) -> bool {
    outcome == DRAGDROP_S_DROP && effect == DROPEFFECT_COPY && !copied
}

fn medium(bytes: &[u8]) -> windows_core::Result<STGMEDIUM> {
    // SAFETY: Allocate exactly enough movable global storage for the medium.
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) }?;
    // SAFETY: The memory is live and uniquely owned until returned to OLE.
    let data = unsafe { GlobalLock(memory) }.cast::<u8>();
    if data.is_null() {
        // SAFETY: The failed lock left this allocation owned by us.
        let _ = unsafe { GlobalFree(Some(memory)) };
        return Err(E_FAIL.into());
    }
    // SAFETY: The new locked allocation fits bytes and cannot overlap it.
    unsafe {
        copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
        let _ = GlobalUnlock(memory);
    }
    Ok(STGMEDIUM {
        tymed: TYMED_HGLOBAL.0 as u32,
        u: STGMEDIUM_0 { hGlobal: memory },
        pUnkForRelease: ManuallyDrop::new(None),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_api::Win32::System::Com::{IAgileObject, Marshal::IMarshal};
    use windows_core::Interface;

    const FEEDBACK: [u16; 3] = [0xc101, 0xc102, 0xc103];

    fn held_offer() -> IDataObject {
        offer(Rc::new(Cell::new(false)))
    }

    fn offer(copied: Rc<Cell<bool>>) -> IDataObject {
        test_offer(
            copied,
            Rc::new(Cell::new(None)),
            Rc::new(Cell::new(AsyncDrop::NotStarted)),
            Box::new(|| {}),
            Rc::new(|| false),
            (false, None),
        )
    }

    fn test_offer(
        copied: Rc<Cell<bool>>,
        released: Rc<Cell<Option<Receiver>>>,
        operation: Rc<Cell<AsyncDrop>>,
        writing: Box<dyn Fn()>,
        stopped: Rc<dyn Fn() -> bool>,
        (published, virtual_delivery): (bool, Option<Result<(), String>>),
    ) -> IDataObject {
        Offer {
            async_enabled: Cell::new(false),
            operation,
            writing,
            stopped,
            released,
            in_drag: 0xc100,
            describe: RefCell::new(None),
            virtual_formats: None,
            virtual_files: OnceCell::new(),
            feedback: FEEDBACK,
            prepare: RefCell::new(Some(Box::new(|| {
                panic!("a held offer must not stage files")
            }))),
            open: RefCell::new(Some(Box::new(|| {
                panic!("a held offer must not write copies for an app")
            }))),
            prepared: Rc::new(RefCell::new(None)),
            copied,
            published: Rc::new(Cell::new(published)),
            virtual_delivery: Rc::new(RefCell::new(virtual_delivery)),
            cancel: Rc::new(|| {}),
            owner: null_mut(),
            wants_frame: Rc::new(|| false),
        }
        .into()
    }

    #[test]
    fn ole_button_state_keeps_the_offer_private_while_held_and_escape_cancels() {
        use windows_api::Win32::System::SystemServices::{MK_CONTROL, MK_LBUTTON};

        let released = Rc::new(Cell::new(None));
        let source: IDropSource = Source::new(released.clone(), null_mut()).into();
        // SAFETY: The source is local to this thread. Drive its callbacks
        // with recorded OLE flags, independently of the real desktop.
        unsafe {
            assert_eq!(
                source.QueryContinueDrag(false, MK_LBUTTON | MK_CONTROL),
                S_OK
            );
            assert_eq!(
                source.QueryContinueDrag(true, MK_CONTROL),
                DRAGDROP_S_CANCEL
            );
        }
        assert!(released.get().is_none());
    }

    #[test]
    fn drag_interfaces_keep_apartment_thread_affinity() {
        let offer = held_offer();
        let source: IDropSource = Source::new(Rc::new(Cell::new(None)), null_mut()).into();
        assert!(offer.cast::<IAgileObject>().is_err());
        assert!(offer.cast::<IMarshal>().is_err());
        assert!(source.cast::<IAgileObject>().is_err());
        assert!(source.cast::<IMarshal>().is_err());
    }

    #[test]
    fn asynchronous_receipts_start_only_after_release_and_finish_once() {
        let released = Rc::new(Cell::new(None));
        let operation = Rc::new(Cell::new(AsyncDrop::NotStarted));
        let started = Rc::new(Cell::new(0));
        let data = test_offer(
            Rc::new(Cell::new(false)),
            released.clone(),
            operation.clone(),
            Box::new({
                let started = started.clone();
                move || started.set(started.get() + 1)
            }),
            Rc::new(|| false),
            (false, None),
        );
        let capability = data.cast::<IDataObjectAsyncCapability>().unwrap();
        // SAFETY: This test invokes its own apartment-bound object on the
        // creating thread and passes null for the reserved bind context.
        unsafe {
            assert!(!capability.GetAsyncMode().unwrap().as_bool());
            capability.SetAsyncMode(true).unwrap();
            assert!(capability.GetAsyncMode().unwrap().as_bool());
            assert!(capability.StartOperation(None).is_err());
            assert_eq!(started.get(), 0);
            released.set(Some(Receiver::Explorer));
            capability.StartOperation(None).unwrap();
            assert!(capability.InOperation().unwrap().as_bool());
            assert_eq!(started.get(), 1);
            assert!(capability.StartOperation(None).is_err());

            capability
                .EndOperation(S_OK, None, DROPEFFECT_COPY.0)
                .unwrap();
            assert!(!capability.InOperation().unwrap().as_bool());
            assert_eq!(
                operation.get().receipt(),
                Some((DRAGDROP_S_DROP, DROPEFFECT_COPY))
            );
            assert!(capability.EndOperation(E_FAIL, None, 0).is_err());
            assert_eq!(
                operation.get().receipt(),
                Some((DRAGDROP_S_DROP, DROPEFFECT_COPY))
            );
        }
    }

    #[test]
    fn a_stopped_offer_returns_terminal_cancellation_without_preparing_paths() {
        let data = test_offer(
            Rc::new(Cell::new(false)),
            Rc::new(Cell::new(Some(Receiver::Explorer))),
            Rc::new(Cell::new(AsyncDrop::Running)),
            Box::new(|| {}),
            Rc::new(|| true),
            (false, None),
        );
        let format = FORMATETC {
            cfFormat: CF_HDROP.0,
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
            ..FORMATETC::default()
        };
        // SAFETY: The object and complete format live on this apartment.
        let result = unsafe { data.GetData(&raw const format) };
        let Err(error) = result else {
            panic!("a stopped transfer returned files")
        };
        assert_eq!(error.code(), E_ABORT);
    }

    #[test]
    fn a_failed_async_receipt_keeps_the_native_error() {
        let operation = AsyncDrop::Finished(E_FAIL, DROPEFFECT_NONE);
        assert_eq!(operation.receipt(), Some((E_FAIL, DROPEFFECT_NONE)));
    }

    #[test]
    fn held_offer_declares_paths_without_preparing_them() {
        let data = held_offer();
        let format = FORMATETC {
            cfFormat: CF_HDROP.0,
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
            ..FORMATETC::default()
        };
        // SAFETY: Both calls use this interface on its creating thread with
        // a fully populated format. A held path request returns no medium.
        unsafe {
            assert_eq!(data.QueryGetData(&raw const format), S_OK);
            let Err(error) = data.GetData(&raw const format) else {
                panic!("Explorer must only get the path list after release");
            };
            assert_eq!(error.code(), PENDING);
        }
    }

    // A drop on a shortcut or a program in an Explorer window starts the app
    // with the paths and reports no performed effect; a copy into a folder
    // reports Copy (traced on Windows Server 2025 and Windows 11 ARM64).
    #[test]
    fn explorer_reports_a_copy_only_through_its_copy_feedback() {
        let [performed, logical, pasted] = FEEDBACK;
        let copy = Some(DROPEFFECT_COPY.0);
        assert!(reports_copy(performed, &FEEDBACK, copy));
        assert!(reports_copy(logical, &FEEDBACK, copy));
        // Paste Succeeded acknowledges a clipboard cut, not a folder drop.
        assert!(!reports_copy(pasted, &FEEDBACK, copy));
        assert!(!reports_copy(performed, &FEEDBACK, Some(DROPEFFECT_NONE.0)));
        assert!(!reports_copy(pasted, &FEEDBACK, Some(0)));
        assert!(!reports_copy(performed, &FEEDBACK, None));
        assert!(!reports_copy(0xc104, &FEEDBACK, copy));
    }

    #[test]
    fn a_performed_copy_set_on_the_offer_is_recorded() {
        let copied = Rc::new(Cell::new(false));
        let data = offer(copied.clone());
        let format = FORMATETC {
            cfFormat: FEEDBACK[0],
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
            ..FORMATETC::default()
        };
        for (effect, expected) in [(DROPEFFECT_NONE.0, false), (DROPEFFECT_COPY.0, true)] {
            let value = medium(&effect.to_le_bytes()).unwrap();
            // SAFETY: The interface is used on its creating thread, and
            // release hands the new medium to the offer.
            unsafe { data.SetData(&raw const format, &raw const value, true) }.unwrap();
            assert_eq!(copied.get(), expected);
        }
    }

    #[test]
    fn only_a_performed_explorer_copy_can_finish_a_published_async_drop() {
        let [performed, logical, pasted] = FEEDBACK;
        let copy = DROPEFFECT_COPY.0;
        for (receiver, delivery, format, effect, expected) in [
            (Receiver::Explorer, (true, None), logical, copy, None),
            (Receiver::Explorer, (true, None), pasted, copy, None),
            (
                Receiver::Explorer,
                (true, None),
                performed,
                DROPEFFECT_NONE.0,
                None,
            ),
            (Receiver::App, (true, None), performed, copy, None),
            (Receiver::Explorer, (false, None), performed, copy, None),
            (
                Receiver::Explorer,
                (false, Some(Err("reading failed".into()))),
                performed,
                copy,
                None,
            ),
            (
                Receiver::Explorer,
                (true, None),
                performed,
                copy,
                Some((DRAGDROP_S_DROP, DROPEFFECT_COPY)),
            ),
            (
                Receiver::Explorer,
                (false, Some(Ok(()))),
                performed,
                copy,
                Some((DRAGDROP_S_DROP, DROPEFFECT_COPY)),
            ),
        ] {
            let operation = Rc::new(Cell::new(AsyncDrop::Running));
            let data = test_offer(
                Rc::new(Cell::new(false)),
                Rc::new(Cell::new(Some(receiver))),
                operation.clone(),
                Box::new(|| {}),
                Rc::new(|| false),
                delivery,
            );
            let format = FORMATETC {
                cfFormat: format,
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
                ..FORMATETC::default()
            };
            let value = medium(&effect.to_le_bytes()).unwrap();
            // SAFETY: Use the data object on its creating apartment and
            // transfer ownership of the fresh medium to SetData.
            unsafe { data.SetData(&raw const format, &raw const value, true) }.unwrap();
            assert_eq!(operation.get().receipt(), expected);
        }
    }

    #[test]
    fn only_an_explorer_drop_without_a_reported_copy_goes_to_an_app() {
        assert!(handed_to_app(DRAGDROP_S_DROP, DROPEFFECT_COPY, false));
        assert!(!handed_to_app(DRAGDROP_S_DROP, DROPEFFECT_COPY, true));
        assert!(!handed_to_app(DRAGDROP_S_DROP, DROPEFFECT_NONE, false));
        assert!(!handed_to_app(DRAGDROP_S_CANCEL, DROPEFFECT_COPY, false));
    }

    #[test]
    fn an_async_copy_receipt_and_a_shortcut_keep_different_paths() {
        let paths = || vec![PathBuf::from(r"C:\copy\Notes.txt")];
        let folder = AsyncDrop::Finished(S_OK, DROPEFFECT_COPY)
            .receipt()
            .unwrap();
        let shortcut = AsyncDrop::Finished(S_OK, DROPEFFECT_NONE)
            .receipt()
            .unwrap();
        let mut prepared = PreparedDrop::unless_copied(paths(), || Ok(()));
        assert!(
            prepared
                .retain_after_drop(
                    folder.0,
                    DROPEFFECT_COPY,
                    folder.1 == DROPEFFECT_COPY,
                    true,
                    false
                )
                .is_none()
        );
        assert!(
            prepared
                .retain_after_drop(
                    shortcut.0,
                    DROPEFFECT_COPY,
                    shortcut.1 == DROPEFFECT_COPY,
                    true,
                    false
                )
                .is_some()
        );
    }

    #[test]
    fn stopping_after_a_receiver_has_the_paths_or_contents_does_not_confirm_cancellation() {
        for (paths, stream) in [(true, false), (false, true), (false, false)] {
            let apartment = OleApartment::enter().unwrap();
            let received = Rc::new(RefCell::new(None));
            let finished = received.clone();
            let transfer = Transfer {
                operation: Rc::new(Cell::new(AsyncDrop::Running)),
                prepared: Rc::new(RefCell::new(None)),
                copied: Rc::new(Cell::new(false)),
                published: Rc::new(Cell::new(paths)),
                virtual_delivery: Rc::new(RefCell::new(stream.then_some(Ok(())))),
                cancel: Rc::new(|| {}),
                wants_frame: Rc::new(|| false),
                stopped: Rc::new(|| true),
                owner: null_mut(),
                negotiated: DROPEFFECT_COPY,
                done: Box::new(move |result| *finished.borrow_mut() = Some(result)),
                _data: held_offer(),
                _apartment: apartment,
            };
            transfer.detach();
            let result = received.take().unwrap();
            if paths || stream {
                assert!(matches!(result, DropCompletion::Published));
            } else {
                assert!(matches!(result, DropCompletion::Canceled));
            }
        }
    }

    #[test]
    fn stopping_keeps_published_files_even_after_tentative_copy_feedback() {
        for published in [false, true] {
            for copied in [false, true] {
                let mut stage =
                    PreparedDrop::staged(vec![PathBuf::from(r"C:\copy\Notes.txt")], || Ok(()));
                let keep = stage.retain_after_drop(
                    DRAGDROP_S_CANCEL,
                    DROPEFFECT_COPY,
                    copied,
                    published,
                    true,
                );
                assert_eq!(keep.is_some(), published);
            }
        }
    }

    #[test]
    fn copies_explorer_did_not_give_to_an_app_go_with_the_drop() {
        struct Removed(std::sync::mpsc::Sender<()>);
        impl Drop for Removed {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }
        let (removed, gone) = std::sync::mpsc::channel();
        let copies = Removed(removed);
        let prepared =
            PreparedDrop::unless_copied(vec![PathBuf::from(r"C:\copy\Notes.txt")], move || {
                drop(copies);
                panic!("Explorer copied the files, so nothing records them");
            });
        drop(prepared);
        gone.recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
    }

    #[test]
    fn explorer_paths_use_the_regular_spelling_for_canonical_staging() {
        let directory = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .canonicalize()
            .unwrap();
        assert!(matches!(
            directory.components().next(),
            Some(Component::Prefix(prefix))
                if matches!(prefix.kind(), Prefix::VerbatimDisk(_) | Prefix::VerbatimUNC(..))
        ));

        let offered = explorer_path(directory.clone()).unwrap();
        assert_eq!(offered.canonicalize().unwrap(), directory);
        assert!(matches!(
            offered.components().next(),
            Some(Component::Prefix(prefix))
                if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::UNC(..))
        ));
        assert!(explorer_path(PathBuf::from(r"\\?\C:\absent\trailing.")).is_err());
    }

    #[test]
    fn file_list_keeps_unicode_paths_and_terminates_the_native_list() {
        let paths = [
            PathBuf::from(r"C:\stage\Résumé 🗂.txt"),
            PathBuf::from(r"C:\stage\Nested folder"),
        ];
        let bytes = file_list(&paths).unwrap();
        assert_eq!(u32::from_le_bytes(bytes[..4].try_into().unwrap()), 20);
        assert_eq!(u32::from_le_bytes(bytes[16..20].try_into().unwrap()), 1);
        let (units, remainder) = bytes[20..].as_chunks::<2>();
        assert!(remainder.is_empty());
        let actual: Vec<u16> = units.iter().copied().map(u16::from_le_bytes).collect();
        let mut expected = Vec::new();
        for path in &paths {
            expected.extend(path.as_os_str().encode_wide());
            expected.push(0);
        }
        expected.push(0);
        assert_eq!(actual, expected);
        assert!(file_list(&[PathBuf::from("relative.txt")]).is_none());
    }
}
