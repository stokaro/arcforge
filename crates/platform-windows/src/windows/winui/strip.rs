//! A `CommandBar` in a part of the ArcForge window.

use std::rc::Rc;

use windows_sys::Win32::Foundation::{HWND, RECT};
use xaml_core::{EventRevoker, Interface};

use super::bindings::*;
use super::{Island, Local, Xaml, text};
use crate::OwnerWindow;

/// A button of a [`CommandStrip`].
pub struct StripItem {
    pub label: String,
    /// A character of Segoe Fluent Icons.
    pub glyph: char,
}

/// Buttons in a WinUI `CommandBar`. The caller places it and moves the
/// keyboard into it; Tab and Shift+Tab leave it.
pub struct CommandStrip {
    island: Island,
    buttons: Vec<AppBarButton>,
    _events: Vec<EventRevoker>,
}

impl CommandStrip {
    /// `pressed` gets the index of a button. `left` runs when Tab (true) or
    /// Shift+Tab (false) leaves the strip.
    pub fn new(
        owner: OwnerWindow,
        items: &[StripItem],
        pressed: impl Fn(usize) + 'static,
        left: impl Fn(bool) + 'static,
    ) -> Result<Self, String> {
        let _xaml = Xaml::of_thread()?;
        Self::build(owner as HWND, items, Rc::new(pressed), left).map_err(text)
    }

    fn build(
        owner: HWND,
        items: &[StripItem],
        pressed: Rc<dyn Fn(usize)>,
        left: impl Fn(bool) + 'static,
    ) -> xaml_core::Result<Self> {
        let island = Island::new(owner, RECT::default())?;
        let bar = CommandBar::new()?;
        bar.SetDefaultLabelPosition(CommandBarDefaultLabelPosition::Right)?;
        let list = bar.PrimaryCommands()?;
        let mut events = Vec::new();
        let mut buttons = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let button = AppBarButton::new()?;
            button.SetLabel(&item.label)?;
            let icon = FontIcon::new()?;
            icon.SetGlyph(&item.glyph.to_string())?;
            button.SetIcon(&icon.cast::<IconElement>()?)?;
            let action = Local::new(Rc::clone(&pressed));
            events.push(button.cast::<IButtonBase>()?.Click(move |_, _| {
                if let Some(action) = action.get() {
                    action(index);
                }
            })?);
            list.Append(&button.cast::<ICommandBarElement>()?)?;
            buttons.push(button);
        }
        island
            .root
            .cast::<IPanel>()?
            .Children()?
            .Append(&bar.cast::<UIElement>()?)?;
        let left = Local::new(left);
        events.push(island.source.TakeFocusRequested(move |_, arguments| {
            let reason = arguments
                .as_ref()
                .and_then(|taken| taken.Request().ok())
                .and_then(|request| request.Reason().ok());
            if let Some(left) = left.get() {
                left(reason != Some(XamlSourceFocusNavigationReason::Last));
            }
        })?);
        Ok(Self {
            island,
            buttons,
            _events: events,
        })
    }

    /// Put the strip into this part of the window, in client pixels.
    pub fn place(&self, left: i32, top: i32, right: i32, bottom: i32) {
        let _ = self.island.place(RECT {
            left,
            top,
            right,
            bottom,
        });
    }

    pub fn set_enabled(&self, index: usize, enabled: bool) {
        if let Some(button) = self.buttons.get(index)
            && let Ok(control) = button.cast::<IControl>()
        {
            let _ = control.SetIsEnabled(enabled);
        }
    }

    /// Follow a change of ArcForge's appearance. The strip gets this color as
    /// red, green and blue.
    pub fn refresh_theme(&self, [r, g, b]: [u8; 3]) {
        let _ = self.island.set_theme();
        let paint = || {
            let brush = SolidColorBrush::CreateInstanceWithColor(Color { a: 255, r, g, b })?;
            let root = self.island.root.cast::<IPanel>()?;
            root.SetBackground(&brush.cast::<Brush>()?)
        };
        if let Err(error) = paint() {
            eprintln!("arcforge: the strip has no color: {}", text(error));
        }
    }

    /// Move the keyboard to the first button, or to the last one.
    pub fn focus(&self, first: bool) -> bool {
        self.island.focus_window();
        let reason = if first {
            XamlSourceFocusNavigationReason::First
        } else {
            XamlSourceFocusNavigationReason::Last
        };
        focus_request(reason)
            .and_then(|request| self.island.source.NavigateFocus(&request))
            .is_ok()
    }

    /// Give the keyboard back to the ArcForge window.
    pub fn return_focus(&self) {
        self.island.return_focus();
    }
}

/// The generator writes no constructor for this class.
fn focus_request(
    reason: XamlSourceFocusNavigationReason,
) -> xaml_core::Result<XamlSourceFocusNavigationRequest> {
    let factory = xaml_core::factory::<
        XamlSourceFocusNavigationRequest,
        IXamlSourceFocusNavigationRequestFactory,
    >()?;
    let mut request = std::ptr::null_mut();
    // SAFETY: A method of the live factory, which writes one new reference.
    unsafe {
        (factory.vtable().CreateInstance)(factory.as_raw(), reason, &raw mut request).ok()?;
        Ok(XamlSourceFocusNavigationRequest::from_raw(request))
    }
}
