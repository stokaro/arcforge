//! A quick look at a JPEG or PNG file before the system decodes it.
//!
//! Image I/O shows a damaged file as far as it can, and says nothing about it:
//! `CGImageSourceGetStatusAtIndex` is `kCGImageStatusComplete` for a JPEG that
//! is cut to a tenth. The file itself tells more, without decoding it.

use uturis_picture::Format;

/// Whether the file has its end, and a PNG has the right checksums too.
///
/// A good file can fail, for example one with extra bytes that every decoder
/// skips. So `false` means only that a decoder that reports damage should look.
/// Damage in the middle of a JPEG stays hidden, because a JPEG has no checksum.
pub(super) fn seems_whole(format: Format, bytes: &[u8]) -> bool {
    match format {
        Format::Jpeg => jpeg_end(bytes).is_some(),
        Format::Png => png_end(bytes).is_some(),
        _ => true,
    }
}

/// Follows the chunks to the last one. Each has a checksum.
fn png_end(bytes: &[u8]) -> Option<()> {
    let mut rest = bytes.get(8..)?;
    loop {
        let (length, chunk) = rest.split_first_chunk()?;
        let length = usize::try_from(u32::from_be_bytes(*length)).ok()?;
        let (body, end) = chunk.split_at_checked(length.checked_add(4)?)?;
        let (sum, next) = end.split_first_chunk()?;
        if crc32fast::hash(body) != u32::from_be_bytes(*sum) {
            return None;
        }
        if body.starts_with(b"IEND") {
            return Some(());
        }
        rest = next;
    }
}

/// Follows the segments and scans to the marker of the end.
fn jpeg_end(bytes: &[u8]) -> Option<()> {
    let mut rest = bytes.get(2..)?;
    loop {
        rest = rest.strip_prefix(&[0xff])?;
        let (&marker, segment) = rest.split_first()?;
        rest = match marker {
            // The end.
            0xd9 => return Some(()),
            // Fill bytes: the next one can be the marker.
            0xff => rest,
            // These have no contents.
            0x01 | 0xd0..=0xd7 => segment,
            _ => {
                let length = u16::from_be_bytes(*segment.first_chunk()?);
                let next = segment.get(usize::from(length)..)?;
                // After the head of a scan come its pixels.
                if marker == 0xda {
                    next_marker(next)?
                } else {
                    next
                }
            }
        };
    }
}

/// Skips the pixels of a scan. A `0xff` in them has a zero or the number of a
/// restart behind it.
fn next_marker(mut pixels: &[u8]) -> Option<&[u8]> {
    loop {
        pixels = &pixels[memchr::memchr(0xff, pixels)?..];
        match pixels.get(1)? {
            0 | 0xd0..=0xd7 => pixels = &pixels[2..],
            _ => return Some(pixels),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use image::ImageFormat;

    use super::*;

    fn encoded(format: ImageFormat) -> Vec<u8> {
        let pixels = image::RgbImage::from_fn(64, 64, |x, y| {
            image::Rgb([(x * 37 + y * 101) as u8, (x * y) as u8, (x ^ (y * 7)) as u8])
        });
        let mut bytes = Cursor::new(Vec::new());
        pixels.write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn a_file_without_its_end_is_found_wherever_it_is_cut() {
        for (format, kind) in [
            (Format::Jpeg, ImageFormat::Jpeg),
            (Format::Png, ImageFormat::Png),
        ] {
            let bytes = encoded(kind);
            assert!(seems_whole(format, &bytes), "{format:?}");
            for length in 0..bytes.len() {
                assert!(
                    !seems_whole(format, &bytes[..length]),
                    "{format:?}, {length}"
                );
            }
            let extra = [&bytes[..], &[0; 300]].concat();
            assert!(
                seems_whole(format, &extra),
                "{format:?} with bytes behind it"
            );
        }
    }

    #[test]
    fn a_changed_byte_of_a_png_is_found_wherever_it_is() {
        let good = encoded(ImageFormat::Png);
        for place in 8..good.len() {
            let mut bytes = good.clone();
            bytes[place] ^= 0x10;
            assert!(!seems_whole(Format::Png, &bytes), "{place}");
        }
    }

    #[test]
    fn a_jpeg_can_have_scans_restarts_fill_bytes_and_a_small_picture() {
        // A segment with an end marker inside, fill bytes, a scan with a
        // restart, a marker without contents, and another scan.
        let mut bytes = b"\xff\xd8\xff\xe1\x00\x06\xff\xd8\xff\xd9\xff\xff\xff".to_vec();
        bytes.extend(b"\xda\x00\x02\x12\xff\x00\x34\xff\xd0\x56\xff\x01");
        bytes.extend(b"\xff\xda\x00\x02\x78\xff\xff\xd9");
        assert!(seems_whole(Format::Jpeg, &bytes));
        // The end of the small picture is not the end of the file.
        assert!(!seems_whole(Format::Jpeg, &bytes[..bytes.len() - 1]));
        // Zeros in place of the end.
        let end = bytes.len() - 5;
        bytes[end..].fill(0);
        assert!(!seems_whole(Format::Jpeg, &bytes));
    }
}
