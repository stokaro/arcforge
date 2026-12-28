//! A secondary window on the document dispatcher. Consume the shared
//! worker's bounded result without opening the archive again.

use super::{Action, Input, Local, part};
use crate::winui::bindings::*;
use std::rc::Rc;
use std::sync::Arc;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
use xaml_core::{EventRevoker, Interface, Result};

pub struct Bitmap {
    pub size: [usize; 2],
    /// Premultiplied BGRA, left to right and top to bottom.
    pub pixels: Vec<u8>,
}

pub struct Preview {
    pub title: String,
    pub status: String,
    pub text: Option<String>,
    pub bitmap: Option<Arc<Bitmap>>,
}

pub(super) fn no_modifiers() -> bool {
    [VK_CONTROL, VK_MENU, VK_SHIFT].into_iter().all(|key| {
        // SAFETY: GetKeyState reads the current thread's keyboard state
        // for a valid virtual key. It borrows no memory.
        unsafe { GetKeyState(i32::from(key)) >= 0 }
    })
}

pub(super) struct Viewer {
    window: Window,
    shell: IFrameworkElement,
    events: Vec<EventRevoker>,
    content: Option<Preview>,
}

impl Viewer {
    pub(super) fn new(input: &Rc<Input>) -> Result<Self> {
        let shell = XamlReader::Load(include_str!("preview.xaml"))?.cast::<IFrameworkElement>()?;
        let window = Window::new()?;
        window.SetContent(&shell.cast::<UIElement>()?)?;
        let dismiss = Local::new(Rc::clone(input));
        let close = part::<IButtonBase>(&shell, "Dismiss")?.Click(move |_, _| {
            if let Some(input) = dismiss.get() {
                input.send(Action::DismissPreview);
            }
        })?;
        let dismiss = Local::new(Rc::clone(input));
        let closed = window.Closed(move |_, args| {
            if let Some(input) = dismiss.get() {
                if let Some(args) = args.as_ref() {
                    let _ = args.SetHandled(true);
                }
                input.send(Action::DismissPreview);
            }
        })?;
        Ok(Self {
            window,
            shell,
            events: vec![close, closed],
            content: None,
        })
    }

    pub(super) fn update(&mut self, state: Preview, theme: ElementTheme) -> Result<()> {
        if self.shell.RequestedTheme()? != theme {
            self.shell.SetRequestedTheme(theme)?;
        }
        let old = self.content.as_ref();
        if old.is_none_or(|old| old.title != state.title) {
            self.window.SetTitle(&state.title)?;
        }
        if old.is_none_or(|old| old.status != state.status) {
            part::<ITextBlock>(&self.shell, "Summary")?.SetText(&state.status)?;
        }
        if old.is_none_or(|old| old.text != state.text) {
            part::<ITextBlock>(&self.shell, "Document")?
                .SetText(state.text.as_deref().unwrap_or_default())?;
        }
        let previous = old.and_then(|old| old.bitmap.as_ref());
        if let Some(bitmap) = &state.bitmap {
            if previous.is_none_or(|prev| !Arc::ptr_eq(prev, bitmap)) {
                let source = bitmap.source()?;
                part::<IImage>(&self.shell, "Picture")?.SetSource(&source)?;
                part::<IUIElement>(&self.shell, "Reader")?.SetVisibility(Visibility::Collapsed)?;
                part::<IUIElement>(&self.shell, "Picture")?.SetVisibility(Visibility::Visible)?;
            }
        } else if previous.is_some() {
            part::<IUIElement>(&self.shell, "Picture")?.SetVisibility(Visibility::Collapsed)?;
            part::<IUIElement>(&self.shell, "Reader")?.SetVisibility(Visibility::Visible)?;
        }
        if old.is_none() {
            self.window.Activate()?;
        }
        self.content = Some(state);
        Ok(())
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.events.clear();
        let _ = self.window.Close();
    }
}

impl Bitmap {
    fn source(&self) -> Result<ImageSource> {
        let [width, height] = self.size;
        if width == 0
            || height == 0
            || width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(self.pixels.len())
            || self.pixels.len() > u32::MAX as usize
        {
            return Err(xaml_core::Error::from_thread());
        }
        let writer = DataWriter::new()?;
        writer.WriteBytes(&self.pixels)?;
        let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &writer.DetachBuffer()?,
            BitmapPixelFormat::Bgra8,
            width as i32,
            height as i32,
            BitmapAlphaMode::Premultiplied,
        )?;
        let source = SoftwareBitmapSource::new()?;
        // A fresh source per image prevents a late completion from
        // replacing an already visible successor.
        drop(source.SetBitmapAsync(&bitmap)?);
        source.cast()
    }
}
