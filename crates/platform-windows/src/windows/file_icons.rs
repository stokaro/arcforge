use std::mem::size_of;
use std::ptr::null;

use windows_api::Win32::Foundation::GENERIC_READ;
use windows_api::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows_api::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows_api::Win32::UI::WindowsAndMessaging::HICON as WicIcon;
use windows_api::core::PCWSTR;
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows_sys::Win32::UI::Shell::{
    SHDefExtractIconW, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES,
    SHGetFileInfoW, SHLoadIndirectString,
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
    if location.starts_with("@{")
        && let Some(bitmap) = packaged_icon(location, pixels)
    {
        return Some(bitmap);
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
    if handle.is_null() {
        return None;
    }
    let icon = Icon(handle);
    if status != 0 {
        return None;
    }
    premultiplied_bgra(&icon, pixels)
}

fn packaged_icon(location: &str, pixels: u16) -> Option<Vec<u8>> {
    // Packaged handlers can supply a Shell resource reference to their
    // application logo. Resolve it for the current user's installed package.
    let location = super::wide(location);
    let mut path = vec![0u16; 32_768];
    // SAFETY: The input is NUL-terminated and the output buffer spans the
    // supplied character count. The reserved parameter is null.
    let result = unsafe {
        SHLoadIndirectString(
            location.as_ptr(),
            path.as_mut_ptr(),
            path.len() as u32,
            null(),
        )
    };
    if result != 0 || path[0] == 0 || !path.contains(&0) {
        return None;
    }

    let factory = imaging_factory()?;
    // SAFETY: The resolved path is NUL-terminated and remains alive for
    // the read-only decoder call. The installed logo is decoded by WIC.
    let decoder = unsafe {
        factory.CreateDecoderFromFilename(
            PCWSTR(path.as_ptr()),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )
    }
    .ok()?;
    // SAFETY: The decoder remains live while WIC converts its frame.
    let bitmap = unsafe { decoder.GetFrame(0).ok()? };
    scale_bgra(&factory, &bitmap, pixels)
}

fn imaging_factory() -> Option<IWICImagingFactory> {
    // SAFETY: The caller has initialized COM on this worker.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() }
}

fn premultiplied_bgra(icon: &Icon, pixels: u16) -> Option<Vec<u8>> {
    let factory = imaging_factory()?;
    // SAFETY: The icon remains owned until WIC finishes.
    let bitmap = unsafe { factory.CreateBitmapFromHICON(WicIcon(icon.0)).ok()? };
    scale_bgra(&factory, &bitmap, pixels)
}

fn scale_bgra(
    factory: &IWICImagingFactory,
    bitmap: &IWICBitmapSource,
    pixels: u16,
) -> Option<Vec<u8>> {
    let side = u32::from(pixels);
    let stride = side * 4;
    let mut bgra = vec![0; (side * stride) as usize];
    // SAFETY: The source and factory stay live throughout the conversion.
    // The null rectangle requests the entire sized bitmap, and the packed
    // output owns exactly side * stride bytes.
    unsafe {
        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                bitmap,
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
