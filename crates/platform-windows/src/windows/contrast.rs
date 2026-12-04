use std::mem::size_of;

use windows_sys::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_CAPTIONTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT,
    COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_INACTIVECAPTIONTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT,
    GetSysColor, SYS_COLOR_INDEX,
};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW};

use crate::ContrastColors;

/// Read the current system colors when the user has enabled a contrast theme.
pub fn system_contrast_colors() -> Option<ContrastColors> {
    let size = size_of::<HIGHCONTRASTW>() as u32;
    let mut settings = HIGHCONTRASTW {
        cbSize: size,
        ..HIGHCONTRASTW::default()
    };
    // SAFETY: SPI_GETHIGHCONTRAST writes to the initialized, size-tagged
    // structure during this call. We read only its flags.
    let queried =
        unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, size, (&raw mut settings).cast(), 0) }
            != 0;
    if !queried || settings.dwFlags & HCF_HIGHCONTRASTON == 0 {
        return None;
    }
    Some(ContrastColors {
        window: color(COLOR_WINDOW),
        window_text: color(COLOR_WINDOWTEXT),
        control: color(COLOR_BTNFACE),
        control_text: color(COLOR_BTNTEXT),
        selection: color(COLOR_HIGHLIGHT),
        selected_text: color(COLOR_HIGHLIGHTTEXT),
        disabled_text: color(COLOR_GRAYTEXT),
        hyperlink: color(COLOR_HOTLIGHT),
        caption_text: color(COLOR_CAPTIONTEXT),
        inactive_caption_text: color(COLOR_INACTIVECAPTIONTEXT),
    })
}

fn color(index: SYS_COLOR_INDEX) -> [u8; 3] {
    // SAFETY: Each caller supplies a valid system color index.
    let [red, green, blue, _] = unsafe { GetSysColor(index) }.to_le_bytes();
    [red, green, blue]
}
