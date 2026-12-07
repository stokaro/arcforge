use std::io::Write;
use std::process::ExitCode;

use gtk::gdk::Display;
use gtk::gdk_pixbuf::Pixbuf;
use gtk::gio;
use gtk::gio::prelude::FileExt;
use gtk::{IconLookupFlags, IconTheme, TextDirection};

pub(super) fn run(mut arguments: impl Iterator<Item = String>) -> ExitCode {
    let Some(side) = arguments.next().and_then(|side| side.parse::<u16>().ok()) else {
        return ExitCode::from(2);
    };
    let extension = arguments.next();
    if !(8..=64).contains(&side) || arguments.next().is_some() {
        return ExitCode::from(2);
    }
    if let Some(ext) = &extension
        && (ext.is_empty()
            || ext.len() > 32
            || !ext
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '+')))
    {
        return ExitCode::from(2);
    }
    let Some((symbolic, rgba)) = load_icon(extension.as_deref(), side) else {
        return ExitCode::from(super::UNAVAILABLE);
    };
    let mut output = std::io::stdout().lock();
    match output
        .write_all(&[u8::from(symbolic)])
        .and_then(|()| output.write_all(&rgba))
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::from(super::UNAVAILABLE),
    }
}

fn load_icon(extension: Option<&str>, side: u16) -> Option<(bool, Vec<u8>)> {
    let icon = match extension {
        Some(extension) => gio::content_type_get_icon(&icon_content_type(extension)?),
        None => gio::content_type_get_icon("inode/directory"),
    };
    gtk::init().ok()?;
    let display = Display::default()?;
    let theme = IconTheme::for_display(&display);
    if !theme.has_gicon(&icon) {
        return None;
    }
    let size = i32::from(side);
    let artwork = theme.lookup_by_gicon(
        &icon,
        size,
        1,
        TextDirection::None,
        IconLookupFlags::FORCE_REGULAR,
    );
    // A theme can offer only symbolic artwork even with FORCE_REGULAR.
    // Keep that distinction when handing the bitmap to the workspace.
    let symbolic = artwork.is_symbolic();
    let file = artwork.file()?;
    let pixbuf = if let Some(path) = file.path() {
        Pixbuf::from_file_at_scale(path, size, size, true).ok()?
    } else if file.has_uri_scheme("resource") {
        let stream = file.read(gio::Cancellable::NONE).ok()?;
        Pixbuf::from_stream_at_scale(&stream, size, size, true, gio::Cancellable::NONE).ok()?
    } else {
        return None;
    };
    let rgba = to_premultiplied_rgba(&pixbuf, usize::from(side), symbolic)?;
    Some((symbolic, rgba))
}

fn icon_content_type(extension: &str) -> Option<gtk::glib::GString> {
    let name = format!("arcforge-type.{extension}");
    // GIO can mark a known MIME type as uncertain when only the name is
    // available. The suffix is sufficient for artwork. Unknown types fall back.
    let (content_type, _) = gio::content_type_guess(Some(name.as_str()), None);
    (!gio::content_type_is_unknown(&content_type)).then_some(content_type)
}

fn to_premultiplied_rgba(pixbuf: &Pixbuf, side: usize, symbolic: bool) -> Option<Vec<u8>> {
    let width = usize::try_from(pixbuf.width()).ok()?;
    let height = usize::try_from(pixbuf.height()).ok()?;
    if width > side || height > side {
        return None;
    }
    let stride = usize::try_from(pixbuf.rowstride()).ok()?;
    let channels = if pixbuf.has_alpha() { 4 } else { 3 };
    let bytes = pixbuf.read_pixel_bytes();
    let bytes = bytes.as_ref();
    let x = (side - width) / 2;
    let y = (side - height) / 2;
    let mut rgba = vec![0; side * side * 4];
    for row in 0..height {
        let source = row * stride;
        let source = bytes.get(source..source + width * channels)?;
        let dest = ((y + row) * side + x) * 4;
        let dest = &mut rgba[dest..dest + width * 4];
        for (src, dest) in source
            .chunks_exact(channels)
            .zip(dest.as_chunks_mut::<4>().0)
        {
            let alpha = src.get(3).copied().unwrap_or(255);
            if symbolic {
                // A white alpha mask takes the workspace's actual foreground.
                dest.fill(alpha);
            } else {
                for (dst, src) in dest[..3].iter_mut().zip(src) {
                    *dst = ((u16::from(*src) * u16::from(alpha) + 127) / 255) as u8;
                }
                dest[3] = alpha;
            }
        }
    }
    Some(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_image_type_resolves_without_sniffing_file_contents() {
        assert_eq!(icon_content_type("png").as_deref(), Some("image/png"));
        assert!(icon_content_type("arcforge-unknown-type-test").is_none());
    }

    #[test]
    fn a_non_square_theme_icon_keeps_its_aspect_and_premultiplies_alpha() {
        let pixels = gtk::glib::Bytes::from_static(&[200, 80, 20, 128, 40, 50, 60, 255]);
        let icon = Pixbuf::from_bytes(&pixels, gtk::gdk_pixbuf::Colorspace::Rgb, true, 8, 2, 1, 8);
        let rgba = to_premultiplied_rgba(&icon, 4, false).unwrap();
        assert_eq!(&rgba[20..28], &[100, 40, 10, 128, 40, 50, 60, 255]);
        assert!(rgba[..20].iter().chain(&rgba[28..]).all(|byte| *byte == 0));
    }

    #[test]
    fn symbolic_artwork_preserves_coverage_as_a_white_mask() {
        let pixels = gtk::glib::Bytes::from_static(&[0, 0, 0, 128, 0, 0, 0, 255]);
        let icon = Pixbuf::from_bytes(&pixels, gtk::gdk_pixbuf::Colorspace::Rgb, true, 8, 2, 1, 8);
        let rgba = to_premultiplied_rgba(&icon, 4, true).unwrap();
        assert_eq!(&rgba[20..28], &[128, 128, 128, 128, 255, 255, 255, 255]);
        assert!(rgba[..20].iter().chain(&rgba[28..]).all(|byte| *byte == 0));
    }
}
