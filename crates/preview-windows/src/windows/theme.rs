//! Colors, fonts, the outline's images and the activation context that
//! gives the controls Common Controls 6 and the current visual style.

use std::collections::HashMap;
use std::sync::OnceLock;

use windows_api::Win32::Foundation::{COLORREF, HANDLE, HWND, RECT};
use windows_api::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, COLOR_GRAYTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT,
    CreateCompatibleDC, CreateDIBSection, CreateFontIndirectW, DIB_RGB_COLORS, DT_CENTER,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, FW_SEMIBOLD,
    GdiFlush, GetDIBits, GetObjectW, GetSysColor, HBITMAP, HFONT, HGDIOBJ, LOGFONTW, SelectObject,
    SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_api::Win32::System::ApplicationInstallationAndServicing::{
    ACTCTXW, ActivateActCtx, CreateActCtxW, DeactivateActCtx,
};
use windows_api::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows_api::Win32::System::WindowsProgramming::{
    ACTCTX_FLAG_HMODULE_VALID, ACTCTX_FLAG_RESOURCE_NAME_VALID,
};
use windows_api::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_api::Win32::UI::Controls::{
    CloseThemeData, DrawThemeBackground, GLPS_CLOSED, GLPS_OPENED, HIMAGELIST, ILC_COLOR32,
    ILD_NORMAL, ImageList_Add, ImageList_Create, ImageList_Destroy, ImageList_GetIcon,
    ImageList_GetIconSize, TVP_GLYPH,
};
use windows_api::Win32::UI::HiDpi::{
    GetSystemMetricsForDpi, OpenThemeDataForDpi, SystemParametersInfoForDpi,
};
use windows_api::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, ICONINFO, NONCLIENTMETRICSW, SM_CXSMICON, SPI_GETHIGHCONTRAST,
    SPI_GETNONCLIENTMETRICS, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows_api::core::PCWSTR;

use super::module;
use super::shell::wide;

/// What the host asked for through `IPreviewHandlerVisuals`.
#[derive(Clone, Copy, Default)]
pub(super) struct Visuals {
    pub background: Option<COLORREF>,
    pub text: Option<COLORREF>,
    pub font: Option<LOGFONTW>,
}

/// The colors the view paints with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Palette {
    pub background: COLORREF,
    pub text: COLORREF,
    /// Secondary text: the summary line.
    pub secondary: COLORREF,
    pub dark: bool,
    pub high_contrast: bool,
}

fn system_color(index: windows_api::Win32::Graphics::Gdi::SYS_COLOR_INDEX) -> COLORREF {
    // SAFETY: GetSysColor reads a system color by index.
    COLORREF(unsafe { GetSysColor(index) })
}

fn channels(color: COLORREF) -> [u32; 3] {
    [
        color.0 & 0xff,
        (color.0 >> 8) & 0xff,
        (color.0 >> 16) & 0xff,
    ]
}

/// The relative luminance of a color, from 0 to 1.
fn luminance(color: COLORREF) -> f64 {
    let [r, g, b] = channels(color).map(|channel| {
        let value = f64::from(channel) / 255.0;
        if value <= 0.039_28 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// `amount` of `top` over `bottom`.
fn blend(top: COLORREF, bottom: COLORREF, amount: u32) -> COLORREF {
    let (top, bottom) = (channels(top), channels(bottom));
    let mix = |index: usize| (top[index] * amount + bottom[index] * (100 - amount)) / 100;
    COLORREF(mix(0) | (mix(1) << 8) | (mix(2) << 16))
}

/// A DWORD registry value, if it exists.
fn dword(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let key = wide(key);
    let name = wide(name);
    let mut value = 0_u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: NUL-terminated names and a writable DWORD with its size.
    let status = unsafe {
        RegGetValueW(
            root,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(std::ptr::addr_of_mut!(value).cast()),
            Some(&mut size),
        )
    };
    status.is_ok().then_some(value)
}

/// Whether the user chose the dark mode for apps in Settings.
fn apps_use_dark() -> bool {
    dword(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    ) == Some(0)
}

/// The Windows build number, 0 when it cannot be read.
fn windows_build() -> u32 {
    let key = wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let name = wide("CurrentBuildNumber");
    let mut text = [0_u16; 16];
    let mut size = std::mem::size_of_val(&text) as u32;
    // SAFETY: NUL-terminated names and a writable buffer with its size in
    // bytes; RRF_RT_REG_SZ terminates what it writes.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status.is_err() {
        return 0;
    }
    let end = text
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end]).parse().unwrap_or(0)
}

/// File Explorer's details-view row pitch at 96 DPI with Windows 11's
/// default spacing, measured in the same window on Windows Server 2025
/// (build 26100) and Windows 11 (build 26200).
const EXPLORER_ROW: i32 = 28;

/// The space Explorer's details view adds to a row's text at 96 DPI, in
/// two parts that it rounds separately at other scales.
const EXPLORER_ROW_PADDING: [i32; 2] = [6, 7];

/// The row height of Explorer's details view at `dpi` where it is known:
/// Windows 11's layout (build 22000 and later) without "Compact view".
/// Explorer does not scale its row in proportion. Measured on Server 2025
/// and Windows 11, it is 28 px at 96 DPI and 37 px at 120 DPI, not 35: the
/// message font's height, 15 and 20 px, plus 6 and 7 px each scaled and
/// rounded. `text` is the message font's height at `dpi`. Elsewhere the
/// list keeps the height Common Controls gives it.
pub(super) fn explorer_row(dpi: u32, text: i32) -> Option<i32> {
    let compact = dword(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
        "UseCompactMode",
    ) == Some(1);
    let padding: i32 = EXPLORER_ROW_PADDING
        .iter()
        .map(|part| scale(*part, dpi))
        .sum();
    (windows_build() >= 22_000 && !compact).then(|| scale(EXPLORER_ROW, dpi).max(text + padding))
}

pub(super) fn high_contrast() -> bool {
    let mut contrast = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..HIGHCONTRASTW::default()
    };
    // SAFETY: The structure is writable and its size is set, as
    // SPI_GETHIGHCONTRAST requires.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            Some(std::ptr::addr_of_mut!(contrast).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && contrast.dwFlags.contains(HCF_HIGHCONTRASTON)
}

/// The colors for `visuals`. High contrast always takes the system's
/// colors; otherwise the host's colors win, and a dark background turns on
/// the dark control themes. In dark app mode, a host background equal to
/// the light system window color counts as no choice: File Explorer on
/// Windows 11 and Server 2025 passes that color while it draws itself dark.
pub(super) fn palette(visuals: &Visuals) -> Palette {
    if high_contrast() {
        let background = system_color(COLOR_WINDOW);
        return Palette {
            background,
            text: system_color(COLOR_WINDOWTEXT),
            secondary: system_color(COLOR_WINDOWTEXT),
            dark: luminance(background) < 0.5,
            high_contrast: true,
        };
    }
    // System colors do not follow the dark app mode. When the host names
    // no colors of its own and the user chose dark apps, use Explorer's
    // dark list colors.
    let window = system_color(COLOR_WINDOW);
    let host_chose = visuals.background.is_some_and(|color| color != window);
    let (background, text) = if !host_chose && apps_use_dark() {
        (COLORREF(0x0019_1919), COLORREF(0x00ff_ffff))
    } else {
        (
            visuals.background.unwrap_or(window),
            visuals
                .text
                .unwrap_or_else(|| system_color(COLOR_WINDOWTEXT)),
        )
    };
    let dark = luminance(background) < 0.5;
    let secondary = if dark {
        blend(text, background, 70)
    } else {
        let gray = system_color(COLOR_GRAYTEXT);
        if luminance(gray) < luminance(background) {
            blend(text, background, 62)
        } else {
            text
        }
    };
    Palette {
        background,
        text,
        secondary,
        dark,
        high_contrast: false,
    }
}

/// `value` device-independent pixels at `dpi`.
pub(super) fn scale(value: i32, dpi: u32) -> i32 {
    let dpi = i64::from(dpi.max(96));
    ((i64::from(value) * dpi + 48) / 96) as i32
}

/// A GDI font the view owns.
pub(super) struct Font(pub HFONT);

impl Drop for Font {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: The font was created by `font` and is no longer
            // selected: the controls get the replacement first.
            let _ = unsafe { DeleteObject(HGDIOBJ(self.0.0)) };
        }
    }
}

/// The system message font for `dpi`, which Explorer's lists use, in the
/// host's face when it named one. The size always comes from the system
/// for the window's DPI, so text keeps the platform size on every monitor.
pub(super) fn font(visuals: &Visuals, dpi: u32) -> Font {
    weighted_font(visuals, dpi, None)
}

/// The same font in its semibold weight, Segoe UI Semibold by default:
/// the title of a message, as Explorer's own empty states set theirs.
pub(super) fn title_font(visuals: &Visuals, dpi: u32) -> Font {
    weighted_font(visuals, dpi, Some(FW_SEMIBOLD.0 as i32))
}

fn weighted_font(visuals: &Visuals, dpi: u32, weight: Option<i32>) -> Font {
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32,
        ..NONCLIENTMETRICSW::default()
    };
    // SAFETY: The structure is writable and its size is set.
    let read = unsafe {
        SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS.0,
            metrics.cbSize,
            Some(std::ptr::addr_of_mut!(metrics).cast()),
            0,
            dpi,
        )
    };
    let mut logfont = metrics.lfMessageFont;
    if read.is_err() {
        logfont = LOGFONTW {
            lfHeight: -scale(12, dpi),
            ..LOGFONTW::default()
        };
        let face = wide("Segoe UI");
        logfont.lfFaceName[..face.len()].copy_from_slice(&face);
    }
    if let Some(host) = visuals.font
        && host.lfFaceName[0] != 0
    {
        logfont.lfFaceName = host.lfFaceName;
        logfont.lfCharSet = host.lfCharSet;
    }
    if let Some(weight) = weight {
        logfont.lfWeight = weight;
    }
    // SAFETY: `logfont` is a complete LOGFONTW.
    Font(unsafe { CreateFontIndirectW(&logfont) })
}

/// An image list the view owns.
pub(super) struct ImageList(pub HIMAGELIST);

impl ImageList {
    /// The height of its images.
    pub(super) fn height(&self) -> i32 {
        let (mut width, mut height) = (0, 0);
        // SAFETY: A valid list and two writable integers.
        let _ = unsafe { ImageList_GetIconSize(self.0, Some(&mut width), Some(&mut height)) };
        height
    }
}

impl Drop for ImageList {
    fn drop(&mut self) {
        // SAFETY: The list was created here and the list view does not own
        // it (LVS_SHAREIMAGELISTS); it is replaced first.
        let _ = unsafe { ImageList_Destroy(Some(self.0)) };
    }
}

/// A 32-bit top-down DIB to draw one glyph into.
struct Canvas {
    dc: windows_api::Win32::Graphics::Gdi::HDC,
    bitmap: windows_api::Win32::Graphics::Gdi::HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    width: i32,
    height: i32,
}

impl Canvas {
    fn new(width: i32, height: i32) -> Option<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..BITMAPINFOHEADER::default()
            },
            ..BITMAPINFO::default()
        };
        let mut bits = std::ptr::null_mut();
        // SAFETY: A memory DC compatible with the screen, released in Drop.
        let dc = unsafe { CreateCompatibleDC(None) };
        if dc.is_invalid() {
            return None;
        }
        // SAFETY: `info` describes a 32-bit DIB; `bits` receives its
        // zero-filled pixels, owned by the bitmap.
        let bitmap = match unsafe {
            CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
        } {
            Ok(bitmap) if !bits.is_null() => bitmap,
            _ => {
                // SAFETY: The DC created above.
                let _ = unsafe { DeleteDC(dc) };
                return None;
            }
        };
        // SAFETY: Selects the new bitmap into the new DC; Drop restores.
        let old = unsafe { SelectObject(dc, HGDIOBJ(bitmap.0)) };
        Some(Self {
            dc,
            bitmap,
            old,
            bits: bits.cast(),
            width,
            height,
        })
    }

    fn pixels(&mut self) -> &mut [u32] {
        // GDI may batch drawing; finish it before the CPU reads the bits.
        // SAFETY: GdiFlush has no preconditions.
        let _ = unsafe { GdiFlush() };
        let count = (self.width * self.height) as usize;
        // SAFETY: The DIB holds width * height 32-bit pixels for the
        // bitmap's lifetime, and `&mut self` makes this the only view of
        // them.
        unsafe { std::slice::from_raw_parts_mut(self.bits, count) }
    }

    /// Hand the bitmap to the image list, which copies it.
    fn add_to(self, list: HIMAGELIST) -> bool {
        // SAFETY: Deselect the bitmap first, as ImageList_Add requires.
        unsafe { SelectObject(self.dc, self.old) };
        // SAFETY: A valid list and a deselected bitmap; the list copies it.
        unsafe { ImageList_Add(list, self.bitmap, None) >= 0 }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: Restore the DC's bitmap, then delete what `new` created.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Draw the visual style's tree glyph, the chevron Explorer's folder tree
/// shows, in a `side` square centered in a canvas `height` tall. Theme
/// bitmaps carry alpha, which AlphaBlend leaves premultiplied in the zeroed
/// DIB, as the image list draws it.
fn themed_glyph(
    window: HWND,
    dpi: u32,
    side: i32,
    height: i32,
    state: i32,
    dark: bool,
) -> Option<Canvas> {
    let class = wide(if dark {
        "DarkMode_Explorer::TreeView"
    } else {
        "Explorer::TreeView"
    });
    // SAFETY: A NUL-terminated class list; the handle is closed below.
    let theme = unsafe { OpenThemeDataForDpi(Some(window), PCWSTR(class.as_ptr()), dpi) };
    if theme.is_invalid() {
        return None;
    }
    let mut canvas = Canvas::new(side, height);
    if let Some(canvas) = canvas.as_mut() {
        let top = (height - side) / 2;
        let rect = RECT {
            left: 0,
            top,
            right: side,
            bottom: top + side,
        };
        // SAFETY: A valid theme, DC and rectangle.
        let drawn =
            unsafe { DrawThemeBackground(theme, canvas.dc, TVP_GLYPH.0, state, &rect, None) };
        let visible = canvas.pixels().iter().any(|pixel| pixel >> 24 != 0);
        if drawn.is_err() || !visible {
            // SAFETY: The theme opened above.
            let _ = unsafe { CloseThemeData(theme) };
            return None;
        }
    }
    // SAFETY: The theme opened above.
    let _ = unsafe { CloseThemeData(theme) };
    canvas
}

/// Without a visual style: the Marlett arrow in the text color, with the
/// drawn coverage as alpha, centered in a canvas `side` wide and `height`
/// tall.
fn plain_glyph(
    dpi: u32,
    side: i32,
    height: i32,
    expanded: bool,
    color: COLORREF,
) -> Option<Canvas> {
    let mut canvas = Canvas::new(side, height)?;
    let mut logfont = LOGFONTW {
        lfHeight: -scale(10, dpi),
        lfCharSet: windows_api::Win32::Graphics::Gdi::SYMBOL_CHARSET,
        ..LOGFONTW::default()
    };
    let face = wide("Marlett");
    logfont.lfFaceName[..face.len()].copy_from_slice(&face);
    // SAFETY: A complete LOGFONTW; deleted below.
    let marlett = unsafe { CreateFontIndirectW(&logfont) };
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: side,
        bottom: height,
    };
    // Marlett "4" points right, "6" down.
    let mut text = [if expanded {
        u16::from(b'6')
    } else {
        u16::from(b'4')
    }];
    // SAFETY: Draw white on the zeroed DIB with the new font, then restore
    // the DC's font and delete ours.
    unsafe {
        let old = SelectObject(canvas.dc, HGDIOBJ(marlett.0));
        SetBkMode(canvas.dc, TRANSPARENT);
        SetTextColor(canvas.dc, COLORREF(0x00ff_ffff));
        DrawTextW(
            canvas.dc,
            &mut text,
            &mut rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(canvas.dc, old);
        let _ = DeleteObject(HGDIOBJ(marlett.0));
    }
    let [r, g, b] = channels(color);
    for pixel in canvas.pixels() {
        let coverage = *pixel & 0xff;
        *pixel = (coverage << 24)
            | ((r * coverage / 255) << 16)
            | ((g * coverage / 255) << 8)
            | (b * coverage / 255);
    }
    Some(canvas)
}

/// The state image list for the outline: image 1 is a collapsed folder's
/// glyph and image 2 an expanded one's, as LVIS_STATEIMAGEMASK counts them.
/// The images are at least `height` tall, with the glyph centered: the
/// list view makes its rows as tall as its tallest image.
pub(super) fn glyphs(window: HWND, dpi: u32, palette: &Palette, height: i32) -> Option<ImageList> {
    // SAFETY: GetSystemMetricsForDpi reads a metric.
    let side = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.max(16);
    let height = height.max(side);
    // SAFETY: Creates a list the caller owns through ImageList.
    let list = unsafe { ImageList_Create(side, height, ILC_COLOR32, 2, 0) };
    if list.is_invalid() {
        return None;
    }
    let list = ImageList(list);
    for (state, expanded) in [(GLPS_CLOSED.0, false), (GLPS_OPENED.0, true)] {
        let canvas = (!palette.high_contrast)
            .then(|| themed_glyph(window, dpi, side, height, state, palette.dark))
            .flatten()
            .or_else(|| plain_glyph(dpi, side, height, expanded, palette.text))?;
        if !canvas.add_to(list.0) {
            return None;
        }
    }
    Some(list)
}

/// The Shell's small icons, each copied once into a cell as tall as the
/// list's rows and centered in it. The list view draws a small image at
/// the row height of its image lists, so the system image list, whose
/// cells are only as tall as an icon, cannot give rows Explorer's height:
/// a taller list beside it makes the list read past each icon's cell. A
/// private list with tall cells does, and every icon stays whole.
pub(super) struct RowIcons {
    list: ImageList,
    system: HIMAGELIST,
    width: i32,
    height: i32,
    /// This list's index for each system image list index copied so far.
    copied: HashMap<i32, i32>,
}

impl RowIcons {
    /// An empty list of cells `height` tall, as wide as the system's icons.
    pub(super) fn new(system: HIMAGELIST, height: i32) -> Option<Self> {
        let (mut width, mut icon) = (0, 0);
        // SAFETY: A valid list and two writable integers.
        let _ = unsafe { ImageList_GetIconSize(system, Some(&mut width), Some(&mut icon)) };
        if width <= 0 || icon <= 0 {
            return None;
        }
        let height = height.max(icon);
        // SAFETY: Creates a list the caller owns through ImageList.
        let list = unsafe { ImageList_Create(width, height, ILC_COLOR32, 16, 16) };
        if list.is_invalid() {
            return None;
        }
        Some(Self {
            list: ImageList(list),
            system,
            width,
            height,
            copied: HashMap::new(),
        })
    }

    pub(super) fn handle(&self) -> HIMAGELIST {
        self.list.0
    }

    /// The height of its cells.
    pub(super) fn height(&self) -> i32 {
        self.height
    }

    /// This list's index of system icon `index`, copied on first use; -1,
    /// no image, when it cannot be copied.
    pub(super) fn index(&mut self, index: i32) -> i32 {
        if let Some(copied) = self.copied.get(&index) {
            return *copied;
        }
        let copied = copy_icon(self.system, index, self.width, self.height)
            .and_then(|canvas| {
                // SAFETY: Reads the list's image count.
                let next = unsafe {
                    windows_api::Win32::UI::Controls::ImageList_GetImageCount(self.list.0)
                };
                canvas.add_to(self.list.0).then_some(next)
            })
            .unwrap_or(-1);
        self.copied.insert(index, copied);
        copied
    }
}

/// The 32-bit pixels of `bitmap`, top-down, `width` by `height`.
fn bitmap_pixels(bitmap: HBITMAP, width: i32, height: i32) -> Option<Vec<u32>> {
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    let mut pixels = vec![0_u32; (width * height) as usize];
    // SAFETY: A memory DC for the conversion, deleted below.
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return None;
    }
    // SAFETY: The buffer holds width * height 32-bit pixels, which is what
    // `info` asks GetDIBits to write; the bitmap is not selected anywhere.
    let lines = unsafe {
        GetDIBits(
            dc,
            bitmap,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    // SAFETY: The DC created above.
    let _ = unsafe { DeleteDC(dc) };
    (lines == height).then_some(pixels)
}

/// System icon `index` in a transparent canvas `width` by `height`,
/// centered, with premultiplied alpha as the image list draws it. An icon
/// with an alpha channel keeps it; one without takes its mask as alpha.
fn copy_icon(system: HIMAGELIST, index: i32, width: i32, height: i32) -> Option<Canvas> {
    // SAFETY: A valid list; the icon is destroyed below.
    let icon = unsafe { ImageList_GetIcon(system, index, ILD_NORMAL) };
    if icon.is_invalid() {
        return None;
    }
    let mut info = ICONINFO::default();
    // SAFETY: A valid icon and a writable ICONINFO; the bitmaps it
    // returns are deleted below.
    let read = unsafe { GetIconInfo(icon, &mut info) };
    // SAFETY: The icon from ImageList_GetIcon, not used again.
    let _ = unsafe { DestroyIcon(icon) };
    read.ok()?;
    let canvas = icon_canvas(&info, width, height);
    // SAFETY: The bitmaps GetIconInfo created for the caller.
    unsafe {
        if !info.hbmColor.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
        }
        if !info.hbmMask.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
        }
    }
    canvas
}

fn icon_canvas(info: &ICONINFO, width: i32, height: i32) -> Option<Canvas> {
    if info.hbmColor.is_invalid() {
        // A monochrome icon; the system image list holds none.
        return None;
    }
    let mut size = BITMAP::default();
    // SAFETY: A valid bitmap and a writable BITMAP of its size.
    let read = unsafe {
        GetObjectW(
            HGDIOBJ(info.hbmColor.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(std::ptr::addr_of_mut!(size).cast()),
        )
    };
    if read == 0 || size.bmWidth <= 0 || size.bmHeight <= 0 {
        return None;
    }
    let (icon_width, icon_height) = (size.bmWidth, size.bmHeight);
    let color = bitmap_pixels(info.hbmColor, icon_width, icon_height)?;
    let has_alpha = color.iter().any(|pixel| pixel >> 24 != 0);
    let mask = if has_alpha {
        None
    } else {
        Some(bitmap_pixels(info.hbmMask, icon_width, icon_height)?)
    };
    let mut canvas = Canvas::new(width, height)?;
    let left = (width - icon_width) / 2;
    let top = (height - icon_height) / 2;
    let pixels = canvas.pixels();
    for y in 0..icon_height {
        let row = top + y;
        if !(0..height).contains(&row) {
            continue;
        }
        for x in 0..icon_width {
            let column = left + x;
            if !(0..width).contains(&column) {
                continue;
            }
            let source = (y * icon_width + x) as usize;
            let pixel = color[source];
            let alpha = match &mask {
                None => pixel >> 24,
                // A black mask pixel is opaque.
                Some(mask) if mask[source] & 0x00ff_ffff == 0 => 255,
                Some(_) => 0,
            };
            let channel = |shift: u32| ((pixel >> shift) & 0xff) * alpha / 255;
            pixels[(row * width + column) as usize] =
                (alpha << 24) | (channel(16) << 16) | (channel(8) << 8) | channel(0);
        }
    }
    Some(canvas)
}

/// The activation context of this DLL's manifest (resource 2), which names
/// Common Controls 6. The host's own manifest decides nothing for the DLL's
/// windows: they get version 6 only while this context is active.
fn context() -> Option<HANDLE> {
    static CONTEXT: OnceLock<Option<isize>> = OnceLock::new();
    let raw = *CONTEXT.get_or_init(|| {
        let module = module();
        if module.is_invalid() {
            return None;
        }
        let request = ACTCTXW {
            cbSize: std::mem::size_of::<ACTCTXW>() as u32,
            dwFlags: ACTCTX_FLAG_HMODULE_VALID | ACTCTX_FLAG_RESOURCE_NAME_VALID,
            // MAKEINTRESOURCE(2): ISOLATIONAWARE_MANIFEST_RESOURCE_ID.
            lpResourceName: PCWSTR(std::ptr::without_provenance(2)),
            hModule: module,
            ..ACTCTXW::default()
        };
        // SAFETY: `request` names this module's manifest resource; the
        // context lives as long as the process, as the pinned DLL does.
        unsafe { CreateActCtxW(&request) }
            .ok()
            .map(|handle| handle.0 as isize)
    });
    raw.map(|raw| HANDLE(raw as *mut _))
}

/// The DLL's activation context while it is alive.
pub(super) struct Activation(Option<usize>);

impl Activation {
    pub(super) fn enter() -> Self {
        let Some(context) = context() else {
            return Self(None);
        };
        let mut cookie = 0;
        // SAFETY: A valid context; Drop deactivates it with the cookie on
        // this thread.
        let active = unsafe { ActivateActCtx(Some(context), &mut cookie) };
        Self(active.is_ok().then_some(cookie))
    }
}

impl Drop for Activation {
    fn drop(&mut self) {
        if let Some(cookie) = self.0 {
            // SAFETY: The cookie from ActivateActCtx on this thread.
            let _ = unsafe { DeactivateActCtx(0, cookie) };
        }
    }
}
