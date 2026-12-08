//! The preview handler object and the host's calls, following Microsoft's
//! preview handler contract: `Initialize` only keeps the stream,
//! `DoPreview` creates the child window and starts the worker, `SetWindow`
//! and `SetRect` move it, focus and accelerators go back and forth with the
//! host's frame, and `Unload` cancels the request and releases the window
//! and the stream.
//! <https://learn.microsoft.com/en-us/windows/win32/shell/building-preview-handlers>

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::Arc;

use arcforge_core::archive::PreviewRequests;
use windows_api::Win32::Foundation::{
    COLORREF, E_FAIL, E_INVALIDARG, E_NOTIMPL, E_POINTER, E_UNEXPECTED, ERROR_ALREADY_INITIALIZED,
    HWND, RECT, S_FALSE, S_OK,
};
use windows_api::Win32::Graphics::Gdi::LOGFONTW;
use windows_api::Win32::System::Com::IStream;
use windows_api::Win32::System::Ole::{
    IObjectWithSite, IObjectWithSite_Impl, IOleWindow, IOleWindow_Impl,
};
use windows_api::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows_api::Win32::UI::Shell::PropertiesSystem::{
    IInitializeWithStream, IInitializeWithStream_Impl,
};
use windows_api::Win32::UI::Shell::{
    IPreviewHandler, IPreviewHandler_Impl, IPreviewHandlerFrame, IPreviewHandlerVisuals,
    IPreviewHandlerVisuals_Impl,
};
use windows_api::Win32::UI::WindowsAndMessaging::MSG;
use windows_api::core::{BOOL, GUID, HRESULT, IUnknown, Interface, Ref, implement};
use windows_core::AgileReference;

use super::server::Live;
use super::theme::Visuals;
use super::{guard, stream, view};

#[derive(Default)]
struct State {
    stream: Option<IStream>,
    site: Option<IUnknown>,
    parent: HWND,
    rect: RECT,
    view: Option<HWND>,
    visuals: Visuals,
}

/// The handler is bound to the apartment that created it: its state is in a
/// `RefCell`, and its window belongs to that thread, which runs the message
/// loop. `Agile = false` keeps windows-rs from adding `IAgileObject` and the
/// free-threaded marshaler. With them, the preview host's COM stub called
/// the handler directly on RPC worker threads, so the window was created on
/// a thread with no message loop and never received its timer or the
/// worker's posted result.
#[implement(
    IPreviewHandler,
    IInitializeWithStream,
    IObjectWithSite,
    IOleWindow,
    IPreviewHandlerVisuals,
    Agile = false
)]
pub(super) struct PreviewHandler {
    state: RefCell<State>,
    requests: Arc<PreviewRequests>,
    _live: Live,
}

impl PreviewHandler {
    pub(super) fn new() -> Self {
        Self {
            state: RefCell::default(),
            requests: PreviewRequests::new(),
            _live: Live::new(),
        }
    }

    /// The host's frame, which takes the keys the preview does not use.
    fn frame(&self) -> Option<IPreviewHandlerFrame> {
        let site = self.state.borrow().site.clone()?;
        site.cast().ok()
    }

    /// Cancel the request, destroy the window and release the stream.
    fn unload(&self) {
        self.requests.close();
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return;
        };
        let (window, stream) = (state.view.take(), state.stream.take());
        drop(state);
        if let Some(window) = window {
            view::destroy(window);
        }
        drop(stream);
    }
}

impl Drop for PreviewHandler {
    /// A host that releases the handler without `Unload` still gets its
    /// window removed and the request canceled.
    fn drop(&mut self) {
        self.unload();
    }
}

/// The rectangle at `rect`, which the host must supply.
fn read_rect(rect: *const RECT) -> windows_core::Result<RECT> {
    if rect.is_null() {
        return Err(E_INVALIDARG.into());
    }
    // SAFETY: The host passes a readable RECT, checked non-null above.
    Ok(unsafe { *rect })
}

impl IInitializeWithStream_Impl for PreviewHandler_Impl {
    /// Keep the stream; nothing is read until `DoPreview`.
    fn Initialize(&self, stream: Ref<IStream>, _mode: u32) -> windows_core::Result<()> {
        guard(|| {
            let stream = stream.ok()?.clone();
            let mut state = self.state.borrow_mut();
            if state.stream.is_some() {
                return Err(HRESULT::from_win32(ERROR_ALREADY_INITIALIZED.0).into());
            }
            state.stream = Some(stream);
            Ok(())
        })
    }
}

impl IPreviewHandler_Impl for PreviewHandler_Impl {
    fn SetWindow(&self, parent: HWND, rect: *const RECT) -> windows_core::Result<()> {
        guard(|| {
            let rect = read_rect(rect)?;
            let window = {
                let mut state = self.state.borrow_mut();
                state.parent = parent;
                state.rect = rect;
                state.view
            };
            if let Some(window) = window {
                view::reparent(window, parent, rect);
            }
            Ok(())
        })
    }

    fn SetRect(&self, rect: *const RECT) -> windows_core::Result<()> {
        guard(|| {
            let rect = read_rect(rect)?;
            let window = {
                let mut state = self.state.borrow_mut();
                state.rect = rect;
                state.view
            };
            if let Some(window) = window {
                view::move_to(window, rect);
            }
            Ok(())
        })
    }

    /// Create the child window in the host's rectangle and start reading
    /// the stream on a worker. The host's thread never decodes.
    fn DoPreview(&self) -> windows_core::Result<()> {
        guard(|| {
            let (stream, parent, rect, visuals, existing) = {
                let state = self.state.borrow();
                (
                    state.stream.clone(),
                    state.parent,
                    state.rect,
                    state.visuals,
                    state.view,
                )
            };
            if existing.is_some() {
                return Ok(());
            }
            let stream = stream.ok_or(windows_core::Error::from(E_UNEXPECTED))?;
            if parent.is_invalid() {
                return Err(E_UNEXPECTED.into());
            }
            // The worker reads through an agile reference: the stream the
            // host lends is bound to this apartment, and an agile
            // reference gives the worker's apartment its own proxy, so no
            // read waits on this thread.
            let agile = AgileReference::new(&stream)?;
            super::pin();
            let ticket = self.requests.begin();
            let created = match view::create(parent, rect, visuals, ticket.clone()) {
                Ok(created) => created,
                Err(error) => {
                    self.requests.close();
                    return Err(error);
                }
            };
            self.state.borrow_mut().view = Some(created.window);
            stream::start(agile, ticket, created.mailbox, created.window);
            Ok(())
        })
    }

    fn Unload(&self) -> windows_core::Result<()> {
        guard(|| {
            self.unload();
            Ok(())
        })
    }

    /// Focus the first control, or the last when Shift+Tab brought focus
    /// in from the host.
    fn SetFocus(&self) -> windows_core::Result<()> {
        guard(|| {
            let window = self.state.borrow().view;
            if let Some(window) = window {
                view::focus(window);
            }
            Ok(())
        })
    }

    fn QueryFocus(&self) -> windows_core::Result<HWND> {
        // SAFETY: GetFocus has no preconditions; it reports focus in this
        // thread's input queue.
        let focus = unsafe { GetFocus() };
        if focus.is_invalid() {
            Err(E_FAIL.into())
        } else {
            Ok(focus)
        }
    }

    /// Tab moves between the preview's controls; anything else, and Tab
    /// past the last control, goes to the host's frame, which returns
    /// S_FALSE for a key it does not use so the host dispatches it to the
    /// focused control.
    fn TranslateAccelerator(&self, message: *const MSG) -> windows_core::Result<()> {
        guard(|| {
            if message.is_null() {
                return Err(E_POINTER.into());
            }
            // SAFETY: The host passes a readable MSG, checked non-null.
            let msg = unsafe { *message };
            let window = self.state.borrow().view;
            if let Some(window) = window
                && view::tab(window, &msg)
            {
                return Ok(());
            }
            let Some(frame) = self.frame() else {
                return Err(S_FALSE.into());
            };
            // The generated wrapper folds S_FALSE into success; the host
            // needs it, so call the frame through its vtable.
            // SAFETY: `frame` is a live IPreviewHandlerFrame and `message`
            // the host's readable MSG.
            let result = unsafe {
                (Interface::vtable(&frame).TranslateAccelerator)(frame.as_raw(), message)
            };
            if result == S_OK {
                Ok(())
            } else {
                Err(result.into())
            }
        })
    }
}

impl IObjectWithSite_Impl for PreviewHandler_Impl {
    fn SetSite(&self, site: Ref<IUnknown>) -> windows_core::Result<()> {
        guard(|| {
            // Release the old site after the borrow ends: releasing a proxy
            // can let the apartment take another call.
            let old = std::mem::replace(&mut self.state.borrow_mut().site, site.cloned());
            drop(old);
            Ok(())
        })
    }

    fn GetSite(&self, interface: *const GUID, site: *mut *mut c_void) -> windows_core::Result<()> {
        guard(|| {
            if site.is_null() {
                return Err(E_POINTER.into());
            }
            // SAFETY: The caller's out pointer, checked non-null.
            unsafe { site.write(std::ptr::null_mut()) };
            let Some(current) = self.state.borrow().site.clone() else {
                return Err(E_FAIL.into());
            };
            // SAFETY: The caller's interface ID and out pointer.
            unsafe { current.query(interface, site) }.ok()
        })
    }
}

impl IOleWindow_Impl for PreviewHandler_Impl {
    fn GetWindow(&self) -> windows_core::Result<HWND> {
        guard(|| {
            let parent = self.state.borrow().parent;
            if parent.is_invalid() {
                Err(E_FAIL.into())
            } else {
                Ok(parent)
            }
        })
    }

    fn ContextSensitiveHelp(&self, _enter: BOOL) -> windows_core::Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IPreviewHandlerVisuals_Impl for PreviewHandler_Impl {
    fn SetBackgroundColor(&self, color: COLORREF) -> windows_core::Result<()> {
        guard(|| {
            self.update_visuals(|visuals| visuals.background = Some(color));
            Ok(())
        })
    }

    fn SetFont(&self, font: *const LOGFONTW) -> windows_core::Result<()> {
        guard(|| {
            if font.is_null() {
                return Err(E_INVALIDARG.into());
            }
            // SAFETY: The host passes a readable LOGFONTW, checked non-null.
            let font = unsafe { *font };
            self.update_visuals(|visuals| visuals.font = Some(font));
            Ok(())
        })
    }

    fn SetTextColor(&self, color: COLORREF) -> windows_core::Result<()> {
        guard(|| {
            self.update_visuals(|visuals| visuals.text = Some(color));
            Ok(())
        })
    }
}

impl PreviewHandler {
    fn update_visuals(&self, change: impl FnOnce(&mut Visuals)) {
        let (window, visuals) = {
            let mut state = self.state.borrow_mut();
            change(&mut state.visuals);
            (state.view, state.visuals)
        };
        if let Some(window) = window {
            view::set_visuals(window, visuals);
        }
    }
}
