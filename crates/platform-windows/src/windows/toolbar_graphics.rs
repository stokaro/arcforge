//! Render the installed Windows icon font into image lists for Common Controls.

use std::mem::size_of;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, COLOR_GRAYTEXT, COLOR_MENUTEXT,
    CreateCompatibleDC, CreateDIBSection, CreateFontIndirectW, DEFAULT_CHARSET, DIB_RGB_COLORS,
    DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW,
    GGI_MARK_NONEXISTING_GLYPHS, GdiFlush, GetGlyphIndicesW, GetSysColor, HDC, HGDIOBJ, LOGFONTW,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::{
    HIMAGELIST, ILC_COLOR32, ImageList_Add, ImageList_Create, ImageList_Destroy, SetWindowTheme,
    TB_SETBUTTONSIZE, TB_SETDISABLEDIMAGELIST, TB_SETIMAGELIST, TB_SETINDENT, TB_SETLISTGAP,
    TB_SETPADDING,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_SETFONT};

struct Object(HGDIOBJ);

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: An owned GDI font or bitmap, no longer selected into a DC.
        unsafe { DeleteObject(self.0) };
    }
}

struct Device(HDC);

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: An owned compatible memory device context.
        unsafe { DeleteDC(self.0) };
    }
}

struct Images(HIMAGELIST);

impl Drop for Images {
    fn drop(&mut self) {
        // SAFETY: The control no longer borrows the image list.
        unsafe { ImageList_Destroy(self.0) };
    }
}

pub(super) struct ToolbarGraphics {
    _font: Object,
    _enabled: Option<Images>,
    _disabled: Option<Images>,
}

impl ToolbarGraphics {
    pub fn install(toolbar: HWND, glyphs: &[u16], scale: f32, dark: bool) -> Option<Self> {
        let pixels = |value: f32| (value * scale).round().clamp(1.0, 100.0) as i32;
        let face = font("Segoe UI", pixels(13.0))?;
        // Use the system menu palette in light and high contrast settings.
        // Explorer's dark surfaces need a light image, including a distinct
        // disabled image, because GDI bitmaps do not inherit text color.
        let (normal, muted) = if dark {
            (0x00ed_eded, 0x0080_8080)
        } else {
            // SAFETY: Both arguments are valid system color indexes.
            unsafe { (GetSysColor(COLOR_MENUTEXT), GetSysColor(COLOR_GRAYTEXT)) }
        };
        let enabled = icon_images(glyphs, pixels(18.0), pixels(16.0), normal);
        let disabled = icon_images(glyphs, pixels(18.0), pixels(16.0), muted);
        let packed = |x: i32, y: i32| (x | (y << 16)) as isize;
        let image_handle = |list: &Option<Images>| list.as_ref().map_or(0, |list| list.0 as isize);
        // SAFETY: The control receives live owned font/image-list handles.
        // The returned struct keeps them valid until replaced or destroyed.
        unsafe {
            SetWindowTheme(
                toolbar,
                if dark {
                    windows_sys::core::w!("DarkMode_Explorer")
                } else {
                    windows_sys::core::w!("Explorer")
                },
                null(),
            );
            SendMessageW(toolbar, WM_SETFONT, face.0 as usize, 1);
            SendMessageW(toolbar, TB_SETIMAGELIST, 0, image_handle(&enabled));
            SendMessageW(toolbar, TB_SETDISABLEDIMAGELIST, 0, image_handle(&disabled));
            SendMessageW(toolbar, TB_SETINDENT, pixels(8.0) as usize, 0);
            SendMessageW(toolbar, TB_SETLISTGAP, pixels(6.0) as usize, 0);
            SendMessageW(toolbar, TB_SETPADDING, 0, packed(pixels(12.0), pixels(6.0)));
            SendMessageW(
                toolbar,
                TB_SETBUTTONSIZE,
                0,
                packed(pixels(24.0), pixels(34.0)),
            );
        }
        Some(Self {
            _font: face,
            _enabled: enabled,
            _disabled: disabled,
        })
    }
}

fn font(name: &str, height: i32) -> Option<Object> {
    let mut font = LOGFONTW {
        lfHeight: -height,
        lfWeight: 400,
        lfCharSet: DEFAULT_CHARSET,
        lfQuality: ANTIALIASED_QUALITY,
        ..Default::default()
    };
    for (unit, character) in font.lfFaceName.iter_mut().zip(name.encode_utf16()) {
        *unit = character;
    }
    // SAFETY: A valid, zero-initialized LOGFONTW with a bounded face name.
    let result = unsafe { CreateFontIndirectW(&font) };
    (!result.is_null()).then_some(Object(result))
}

fn icon_images(glyphs: &[u16], side: i32, height: i32, color: u32) -> Option<Images> {
    // SAFETY: A null device requests a temporary compatible screen DC.
    let dc = unsafe { CreateCompatibleDC(null_mut()) };
    if dc.is_null() {
        return None;
    }
    let dc = Device(dc);
    // SAFETY: The square list takes owned copies of color bitmaps when added.
    let images = unsafe { ImageList_Create(side, side, ILC_COLOR32, glyphs.len() as i32, 0) };
    if images.is_null() {
        return None;
    }
    let images = Images(images);
    let fluent = font("Segoe Fluent Icons", height)?;
    let mdl2 = font("Segoe MDL2 Assets", height)?;
    for &glyph in glyphs {
        let bitmap = draw_glyph(&dc, [&fluent, &mdl2], glyph, side, color)?;
        // SAFETY: The bitmap is valid, deselected from the DC, and copied.
        if unsafe { ImageList_Add(images.0, bitmap.0, null_mut()) } < 0 {
            return None;
        }
    }
    Some(images)
}

fn draw_glyph(
    dc: &Device,
    faces: [&Object; 2],
    glyph: u16,
    side: i32,
    color: u32,
) -> Option<Object> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side,
            biHeight: -side,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = null_mut();
    // SAFETY: Windows allocates the specified top-down BGRA bitmap.
    let bitmap = unsafe { CreateDIBSection(dc.0, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0) };
    if bitmap.is_null() {
        return None;
    }
    let bitmap = Object(bitmap);
    if bits.is_null() {
        return None;
    }
    // SAFETY: The DIB backing storage holds this many bytes, and access to
    // it and to the DC is confined to this thread. Complete GDI drawing
    // before accessing the shared pixel buffer. Restore all selected objects.
    unsafe {
        let len = (side * side * 4) as usize;
        std::ptr::write_bytes(bits.cast::<u8>(), 0, len);
        let original_bitmap = SelectObject(dc.0, bitmap.0);
        if original_bitmap.is_null() {
            return None;
        }
        SetBkMode(dc.0, TRANSPARENT as i32);
        SetTextColor(dc.0, 0x00ff_ffff);
        for face in faces {
            let original_font = SelectObject(dc.0, face.0);
            if original_font.is_null() {
                continue;
            }
            let mut glyph_index = 0xffff;
            let has_glyph = GetGlyphIndicesW(
                dc.0,
                &glyph,
                1,
                &mut glyph_index,
                GGI_MARK_NONEXISTING_GLYPHS,
            ) == 1
                && glyph_index != 0xffff;
            if has_glyph {
                let mut bounds = RECT {
                    left: 0,
                    top: 0,
                    right: side,
                    bottom: side,
                };
                DrawTextW(
                    dc.0,
                    &glyph,
                    1,
                    &mut bounds,
                    DT_SINGLELINE | DT_CENTER | DT_VCENTER | DT_NOPREFIX,
                );
            }
            SelectObject(dc.0, original_font);
            if has_glyph {
                break;
            }
        }
        SelectObject(dc.0, original_bitmap);
        GdiFlush();
        let color = color.to_le_bytes();
        for pixel in std::slice::from_raw_parts_mut(bits.cast::<u8>(), len)
            .as_chunks_mut::<4>()
            .0
        {
            let alpha = pixel[0].max(pixel[1]).max(pixel[2]);
            let component = |value| (u16::from(value) * u16::from(alpha) / 255) as u8;
            *pixel = [
                component(color[2]),
                component(color[1]),
                component(color[0]),
                alpha,
            ];
        }
    }
    Some(bitmap)
}
