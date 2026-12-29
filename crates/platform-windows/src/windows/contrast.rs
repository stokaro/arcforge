use std::mem::size_of;

use windows_sys::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_CAPTIONTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT,
    COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_INACTIVECAPTIONTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT,
    GetSysColor, SYS_COLOR_INDEX,
};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW};

use crate::ContrastColors;

/// Windows Accessibility → Text size, independent of the monitor DPI.
/// Sample before preparing fonts, outside the UI event loop. Missing or
/// inaccessible per-user preferences use the standard size.
pub fn system_text_size_percent() -> u32 {
    let path = super::wide(r"Software\Microsoft\Accessibility");
    let name = super::wide("TextScaleFactor");
    let mut percent = 100u32;
    let mut bytes = size_of::<u32>() as u32;
    // SAFETY: Both strings are NUL-terminated. Only a DWORD is requested and
    // the buffer and its byte count remain valid until RegGetValueW returns.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut percent).cast(),
            &mut bytes,
        )
    };
    if result == 0 && bytes == size_of::<u32>() as u32 {
        percent
    } else {
        100
    }
}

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
