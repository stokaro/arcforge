use std::mem::size_of;
use std::ptr::null;

use windows_api::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
};
use windows_api::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows_api::Win32::UI::WindowsAndMessaging::HICON as WicIcon;
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows_sys::Win32::UI::Shell::{
    SHDefExtractIconW, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES,
    SHGetFileInfoW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};

use super::ComApartment;

struct Icon(HICON);

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: The Shell transferred ownership of the non-null icon handle.
        unsafe { DestroyIcon(self.0) };
    }
}

/// Get the shell's icon for a suffix, or the generic folder for `None`.
/// The returned bitmap is premultiplied RGBA at the requested backing size.
pub fn file_type_icon(extension: Option<&str>, pixels: u16) -> Option<Vec<u8>> {
    if !(8..=64).contains(&pixels) {
        return None;
    }
    let (name, attributes) = match extension {
        Some(extension) => {
            if extension.is_empty() || extension.len() > 32 || extension.contains('\0') {
                return None;
            }
            (format!("arcforge-type.{extension}"), FILE_ATTRIBUTE_NORMAL)
        }
        None => ("arcforge-folder".to_owned(), FILE_ATTRIBUTE_DIRECTORY),
    };
    let _apartment = ComApartment::enter().ok()?;
    let name: Vec<_> = name.encode_utf16().chain([0]).collect();
    let mut information = SHFILEINFOW::default();
    let size_flag = if pixels <= 16 { SHGFI_SMALLICON } else { 0 };
    // SAFETY: The UTF-16 name is terminated and the output has its declared size.
    // USEFILEATTRIBUTES makes this a type query without accessing the path.
    let found = unsafe {
        SHGetFileInfoW(
            name.as_ptr(),
            attributes,
            &mut information,
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_USEFILEATTRIBUTES | size_flag,
        )
    };
    if information.hIcon.is_null() {
        return None;
    }
    let icon = Icon(information.hIcon);
    if found == 0 {
        return None;
    }

    let mut rgba = premultiplied_bgra(&icon, pixels)?;
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(rgba)
}

pub(super) const MENU_ICON_SIDES: std::ops::RangeInclusive<u16> = 16..=80;

/// The handler's installed Windows icon. The association worker owns COM.
pub(super) fn application_icon(location: &str, index: i32, pixels: u16) -> Option<Vec<u8>> {
    if !MENU_ICON_SIDES.contains(&pixels) {
        return None;
    }
    let path = super::wide(location);
    let mut handle = std::ptr::null_mut();
    // SAFETY: The installed association supplies a NUL-terminated icon path.
    // The function writes an owned icon to the only requested out parameter.
    let status = unsafe {
        SHDefExtractIconW(
            path.as_ptr(),
            index,
            0,
            &mut handle,
            std::ptr::null_mut(),
            u32::from(pixels),
        )
    };
    #[cfg(feature = "native-capture")]
    if std::env::var_os("ARCFORGE_PROBE_ASSOC_ICON").is_some() {
        eprintln!(
            "arcforge association icon: extraction_status={status:#010x}, handle_present={}",
            !handle.is_null()
        );
    }
    if handle.is_null() {
        return None;
    }
    let icon = Icon(handle);
    if status != 0 {
        return None;
    }
    let bitmap = premultiplied_bgra(&icon, pixels);
    #[cfg(feature = "native-capture")]
    if std::env::var_os("ARCFORGE_PROBE_ASSOC_ICON").is_some() {
        eprintln!(
            "arcforge association icon: WIC_pixels={}, visible_alpha={}",
            bitmap.as_ref().map(Vec::len).unwrap_or_default(),
            bitmap.as_ref().is_some_and(|bgra| bgra
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] != 0))
        );
    }
    bitmap
}

fn premultiplied_bgra(icon: &Icon, pixels: u16) -> Option<Vec<u8>> {
    let side = u32::from(pixels);
    let stride = side * 4;
    let mut bgra = vec![0; (side * stride) as usize];
    // SAFETY: COM is initialized on this worker. The icon remains owned until
    // WIC finishes. The null rectangle requests the entire sized bitmap, and
    // the packed output owns exactly side * stride bytes.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let bitmap = factory.CreateBitmapFromHICON(WicIcon(icon.0)).ok()?;
        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &bitmap,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;
        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&converter, side, side, WICBitmapInterpolationModeFant)
            .ok()?;
        scaler.CopyPixels(null(), stride, &mut bgra).ok()?;
    }
    Some(bgra)
}

#[cfg(test)]
mod tests {
    #[test]
    fn shell_icons_provide_pixels_and_alpha_at_both_backing_sizes() {
        for side in [16, 32] {
            let size = usize::from(side);
            for kind in [
                None,
                Some("txt"),
                Some("png"),
                Some("arcforge-unknown-type-test"),
            ] {
                let rgba = super::file_type_icon(kind, side).expect("shell file-type image");
                assert_eq!(rgba.len(), size * size * 4);
                assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
            }
        }
        assert!(super::file_type_icon(None, 65).is_none());
    }
}
