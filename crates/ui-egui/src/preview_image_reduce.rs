//! Previews of PNG and TIFF images that are too large to decode whole
//! (#547). Each row, strip or tile is averaged into the preview as it is
//! decoded and then dropped, so the full raster is never in memory.

use std::io::{BufRead, Cursor, Read, Seek};

use arcforge_core::archive::CancellationToken;
use image::{DynamicImage, RgbaImage, metadata::Orientation};
use tiff::decoder::{ChunkType, DecodingResult};
use tiff::tags::{PlanarConfiguration, Tag};

/// The largest decoded row, strip or tile. A 16-bit strip or tile also has
/// an 8-bit copy of half its size. The preview's own sums take at most
/// 64 MiB more, and its table of columns at most 32 MiB.
const MAX_PART_BYTES: usize = 96 * 1024 * 1024;
/// A wider image would need a large table of columns alone.
const MAX_WIDTH: u64 = 16 * 1024 * 1024;
const CANCELED: &str = "Image preview canceled.";

/// Averages pixels of a `source` image into a smaller one. Every source
/// pixel is added exactly once, in any order.
struct Reducer {
    source: [u32; 2],
    size: [u32; 2],
    /// Sums of the red, green and blue, each times alpha, and of alpha.
    sums: Vec<[u32; 4]>,
    /// The preview column of each source column.
    columns: Vec<u16>,
}

impl Reducer {
    /// A preview of at most `side` pixels a side, never larger than the
    /// source.
    fn new(source: [u32; 2], side: u16) -> Result<Self, String> {
        let [width, height] = source.map(u64::from);
        let longest = width.max(height);
        let target = longest.min(u64::from(side));
        let scaled = |length: u64| (length * target / longest.max(1)).max(1) as u32;
        let size = [scaled(width), scaled(height)];
        // The sums of one preview pixel must fit 32 bits.
        let samples = width.div_ceil(u64::from(size[0])) * height.div_ceil(u64::from(size[1]));
        if width == 0 || height == 0 || width > MAX_WIDTH || samples > u64::from(u32::MAX / 255) {
            return Err(format!(
                "A preview cannot show an image of {width} × {height} pixels."
            ));
        }
        let mut columns = Vec::new();
        let mut sums = Vec::new();
        columns
            .try_reserve_exact(width as usize)
            .and_then(|()| sums.try_reserve_exact(size[0] as usize * size[1] as usize))
            .map_err(|_| "There is not enough memory for the image preview.".to_owned())?;
        columns.extend((0..width).map(|x| (x * u64::from(size[0]) / width) as u16));
        sums.resize(size[0] as usize * size[1] as usize, [0; 4]);
        Ok(Self {
            source,
            size,
            sums,
            columns,
        })
    }

    /// Adds RGBA `pixels` of the source row `y`, the first at column `x`
    /// and each next one `step` columns on.
    fn add(&mut self, [x, y]: [u32; 2], step: u32, pixels: impl Iterator<Item = [u8; 4]>) {
        let width = self.size[0] as usize;
        let row = (u64::from(y) * u64::from(self.size[1]) / u64::from(self.source[1])) as usize;
        let Some(row) = self.sums.get_mut(row * width..(row + 1) * width) else {
            return;
        };
        let columns = self.columns.get(x as usize..).unwrap_or_default();
        for (&column, pixel) in columns.iter().step_by(step as usize).zip(pixels) {
            let [red, green, blue, alpha] = pixel.map(u32::from);
            let sum = &mut row[usize::from(column)];
            let weighted = |value: u32| (value * alpha + 127) / 255;
            sum[0] += weighted(red);
            sum[1] += weighted(green);
            sum[2] += weighted(blue);
            sum[3] += alpha;
        }
    }

    fn finish(self) -> Result<DynamicImage, String> {
        let columns = samples(self.source[0], self.size[0]);
        let rows = samples(self.source[1], self.size[1]);
        let mut pixels = Vec::with_capacity(self.sums.len() * 4);
        for (sums, &rows) in self.sums.chunks(self.size[0] as usize).zip(&rows) {
            for (&[red, green, blue, alpha], &columns) in sums.iter().zip(&columns) {
                let color = |sum: u32| {
                    let sum = u64::from(sum) * 255 + u64::from(alpha / 2);
                    (sum / u64::from(alpha.max(1))).min(255) as u8
                };
                let count = u64::from(columns) * u64::from(rows);
                let alpha = ((u64::from(alpha) + count / 2) / count) as u8;
                pixels.extend([color(red), color(green), color(blue), alpha]);
            }
        }
        let [width, height] = self.size;
        RgbaImage::from_raw(width, height, pixels)
            .map(DynamicImage::ImageRgba8)
            .ok_or_else(|| "The image decoder returned an invalid preview size.".into())
    }
}

/// How many of `source` columns or rows go into each of `size`.
fn samples(source: u32, size: u32) -> Vec<u32> {
    let mut counts = vec![0; size as usize];
    for index in 0..u64::from(source) {
        counts[(index * u64::from(size) / u64::from(source)) as usize] += 1;
    }
    counts
}

/// `bytes` of 1 to 4 samples a pixel as RGBA: gray, gray with alpha, RGB or
/// RGBA.
fn rgba(bytes: &[u8], samples: usize) -> impl Iterator<Item = [u8; 4]> + '_ {
    bytes.chunks_exact(samples).map(move |pixel| match *pixel {
        [gray] => [gray, gray, gray, 255],
        [gray, alpha] => [gray, gray, gray, alpha],
        [red, green, blue] => [red, green, blue, 255],
        [red, green, blue, alpha, ..] => [red, green, blue, alpha],
        [] => [0; 4],
    })
}

/// The first column and row of each Adam7 pass, and the distance to the
/// next ones.
const ADAM7: [[u32; 4]; 7] = [
    [0, 0, 8, 8],
    [4, 0, 8, 8],
    [0, 4, 4, 8],
    [2, 0, 4, 4],
    [0, 2, 2, 4],
    [1, 0, 2, 2],
    [0, 1, 1, 2],
];

pub(super) fn png(
    input: impl BufRead + Seek,
    side: u16,
    cancel: &CancellationToken,
) -> Result<DynamicImage, String> {
    let limits = png::Limits {
        bytes: MAX_PART_BYTES,
    };
    let mut decoder = png::Decoder::new_with_limits(input, limits);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let mut reader = decoder.read_info().map_err(png_error)?;
    let (width, height) = reader.info().size();
    let orientation = reader
        .info()
        .exif_metadata
        .as_deref()
        .and_then(Orientation::from_exif_chunk);
    let interlaced = reader.info().interlaced;
    let channels = reader.output_color_type().0.samples();
    if reader
        .output_line_size(width)
        .is_none_or(|line| line > MAX_PART_BYTES)
    {
        return Err(part_too_large("row"));
    }
    let mut reducer = Reducer::new([width, height], side)?;
    let whole: &[[u32; 4]] = &[[0, 0, 1, 1]];
    for &[x, y, across, down] in if interlaced { &ADAM7 } else { whole } {
        // A pass without a column has no rows either.
        if x >= width {
            continue;
        }
        for y in (y..height).step_by(down as usize) {
            if cancel.is_cancelled() {
                return Err(CANCELED.into());
            }
            let row = reader
                .next_row()
                .map_err(png_error)?
                .ok_or("The PNG ends before its last row.")?;
            reducer.add([x, y], across, rgba(row.data(), channels));
        }
    }
    // Finish the first frame's image data and CRC before publishing pixels.
    if reader.next_row().map_err(png_error)?.is_some() {
        return Err("The PNG contains more rows than its first frame declares.".into());
    }
    let mut image = reducer.finish()?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    Ok(image)
}

fn png_error(error: png::DecodingError) -> String {
    match error {
        png::DecodingError::LimitsExceeded => part_too_large("row"),
        _ => "PNG data could not be decoded. The original bytes remain available in Hex.".into(),
    }
}

/// Refuses a TIFF with a row of a strip or tile over the limit. The decoder
/// may allocate one such row from the declared width alone, which a file of
/// a few bytes can put near 2^32 pixels.
pub(super) fn check_tiff(bytes: &[u8]) -> Result<(), String> {
    tiff_decoder(Cursor::new(bytes)).map(drop)
}

fn tiff_decoder<R: Read + Seek>(input: R) -> Result<tiff::decoder::Decoder<R>, String> {
    let mut limits = tiff::decoder::Limits::default();
    limits.decoding_buffer_size = MAX_PART_BYTES;
    limits.intermediate_buffer_size = MAX_PART_BYTES;
    let mut decoder = tiff::decoder::Decoder::new(input)
        .map_err(tiff_error)?
        .with_limits(limits);
    let samples = decoder
        .find_tag_unsigned::<u16>(Tag::SamplesPerPixel)
        .map_err(tiff_error)?
        .unwrap_or(1);
    let bits = decoder
        .find_tag_unsigned_vec::<u16>(Tag::BitsPerSample)
        .map_err(tiff_error)?
        .and_then(|bits| bits.into_iter().max())
        .unwrap_or(1);
    let (columns, _) = decoder.chunk_dimensions();
    let row = (u64::from(columns) * u64::from(samples) * u64::from(bits)).div_ceil(8);
    if row > MAX_PART_BYTES as u64 {
        return Err(part_too_large("strip or tile"));
    }
    Ok(decoder)
}

pub(super) fn tiff(
    input: impl Read + Seek,
    side: u16,
    cancel: &CancellationToken,
) -> Result<DynamicImage, String> {
    let mut decoder = tiff_decoder(input)?;
    let (width, height) = decoder.dimensions().map_err(tiff_error)?;
    let color = decoder.colortype().map_err(tiff_error)?;
    let orientation = decoder
        .find_tag(Tag::Orientation)
        .map_err(tiff_error)?
        .and_then(|value| Orientation::from_exif(u8::try_from(value.into_u16().ok()?).ok()?));
    // A scan in black and white packs eight pixels in a byte.
    let packed = color == tiff::ColorType::Gray(1);
    let (channels, cmyk) = match color {
        tiff::ColorType::Gray(1 | 8 | 16) => (1, false),
        tiff::ColorType::GrayA(_) => (2, false),
        tiff::ColorType::RGB(_) => (3, false),
        tiff::ColorType::RGBA(_) => (4, false),
        tiff::ColorType::CMYK(_) => (4, true),
        _ => return Err(UNSUPPORTED_TIFF.into()),
    };
    let planar = decoder
        .find_tag_unsigned::<u16>(Tag::PlanarConfiguration)
        .map_err(tiff_error)?;
    // Each plane would be a pass of its own over the image.
    if planar == Some(PlanarConfiguration::Planar.to_u16()) && channels > 1 {
        return Err(UNSUPPORTED_TIFF.into());
    }
    let count = match decoder.get_chunk_type() {
        ChunkType::Strip => decoder.strip_count(),
        ChunkType::Tile => decoder.tile_count(),
    }
    .map_err(tiff_error)?;
    let (part_width, part_height) = decoder.chunk_dimensions();
    if part_width == 0 || part_height == 0 {
        return Err(INVALID_TIFF.into());
    }
    let across = width.div_ceil(part_width);
    let mut reducer = Reducer::new([width, height], side)?;
    for index in 0..count {
        if cancel.is_cancelled() {
            return Err(CANCELED.into());
        }
        let (x, y) = (
            index % across * part_width,
            u64::from(index / across) * u64::from(part_height),
        );
        let Some(y) = u32::try_from(y).ok().filter(|&y| y < height) else {
            return Err(INVALID_TIFF.into());
        };
        let (columns, _) = decoder.chunk_data_dimensions(index);
        let samples = match decoder.read_chunk(index).map_err(tiff_error)? {
            DecodingResult::U8(samples) => samples,
            // The high byte, as the PNG reader takes.
            DecodingResult::U16(samples) => {
                samples.iter().map(|sample| (sample >> 8) as u8).collect()
            }
            _ => return Err(UNSUPPORTED_TIFF.into()),
        };
        let row_bytes = if packed {
            columns.div_ceil(8) as usize
        } else {
            columns as usize * channels
        };
        for (y, row) in (y..height).zip(samples.chunks_exact(row_bytes.max(1))) {
            if cancel.is_cancelled() {
                return Err(CANCELED.into());
            }
            if packed {
                reducer.add([x, y], 1, bits(row).take(columns as usize));
            } else if cmyk {
                reducer.add([x, y], 1, row.as_chunks().0.iter().map(cmyk_as_rgba));
            } else {
                reducer.add([x, y], 1, rgba(row, channels));
            }
        }
    }
    let mut image = reducer.finish()?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    Ok(image)
}

/// The pixels of a row in black and white, the first in the highest bit.
fn bits(row: &[u8]) -> impl Iterator<Item = [u8; 4]> + '_ {
    row.iter().flat_map(|byte| {
        (0..8).rev().map(move |bit| {
            let gray = if byte >> bit & 1 == 1 { 255 } else { 0 };
            [gray, gray, gray, 255]
        })
    })
}

/// The conversion the image crate uses for a TIFF it decodes whole.
fn cmyk_as_rgba(pixel: &[u8; 4]) -> [u8; 4] {
    let key = 1.0 - f32::from(pixel[3]) / 255.0;
    let light = |ink: u8| ((255.0 - f32::from(ink)) * key) as u8;
    [light(pixel[0]), light(pixel[1]), light(pixel[2]), 255]
}

const INVALID_TIFF: &str =
    "TIFF data could not be decoded. The original bytes remain available in Hex.";
const UNSUPPORTED_TIFF: &str = "This TIFF is too large to decode whole, and its color format does not support a reduced preview. Open it in your default image app or view the bytes in Hex.";

fn tiff_error(error: tiff::TiffError) -> String {
    match error {
        tiff::TiffError::LimitsExceeded => part_too_large("strip or tile"),
        tiff::TiffError::UnsupportedError(_) => UNSUPPORTED_TIFF.into(),
        _ => INVALID_TIFF.into(),
    }
}

fn part_too_large(part: &str) -> String {
    format!(
        "One {part} of this image needs more than {} MiB to decode, which is the preview's limit. Open it in your default image app or view the bytes in Hex.",
        MAX_PART_BYTES / (1024 * 1024)
    )
}

#[cfg(test)]
mod tests {
    use image::{GenericImageView as _, ImageFormat, RgbImage};

    use super::*;

    const SIZE: [u32; 2] = [61, 43];

    /// A gradient with a hard edge, so that a shifted, mirrored or
    /// repeated row or column shows.
    fn pixel(x: u32, y: u32) -> [u8; 4] {
        let edge = if x > 40 && y < 10 { 200 } else { 20 };
        [(x * 4) as u8, (y * 5) as u8, edge, (255 - x * 3) as u8]
    }

    /// The reducer's answer computed directly: the average of each block.
    fn expected(side: u16, opaque: bool) -> RgbaImage {
        let mut reducer = Reducer::new(SIZE, side).unwrap();
        for y in 0..SIZE[1] {
            let row = (0..SIZE[0]).map(|x| {
                let [red, green, blue, alpha] = pixel(x, y);
                [red, green, blue, if opaque { 255 } else { alpha }]
            });
            reducer.add([0, y], 1, row);
        }
        reducer.finish().unwrap().into_rgba8()
    }

    fn encoded_png(interlaced: bool, sixteen: bool) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut info = png::Info::with_size(SIZE[0], SIZE[1]);
        info.color_type = png::ColorType::Rgba;
        info.bit_depth = if sixteen {
            png::BitDepth::Sixteen
        } else {
            png::BitDepth::Eight
        };
        info.interlaced = interlaced;
        let mut writer = png::Encoder::with_info(&mut bytes, info)
            .unwrap()
            .write_header()
            .unwrap();
        let whole: &[[u32; 4]] = &[[0, 0, 1, 1]];
        let mut raw = Vec::new();
        for &[x, y, across, down] in if interlaced { &ADAM7 } else { whole } {
            for y in (y..SIZE[1]).step_by(down as usize) {
                // The encoder takes an interlaced image's rows with their
                // filter bytes already in place.
                raw.push(0);
                for x in (x..SIZE[0]).step_by(across as usize) {
                    for sample in pixel(x, y) {
                        raw.push(sample);
                        if sixteen {
                            raw.push(0x55);
                        }
                    }
                }
            }
        }
        let mut stream = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut stream, &raw).unwrap();
        writer
            .write_chunk(png::chunk::IDAT, &stream.finish().unwrap())
            .unwrap();
        writer.finish().unwrap();
        bytes
    }

    #[test]
    fn a_png_is_the_average_of_its_blocks_in_every_layout() {
        let cancel = CancellationToken::new();
        for side in [7, 20, 61, 2048] {
            for (interlaced, sixteen) in
                [(false, false), (true, false), (false, true), (true, true)]
            {
                let bytes = encoded_png(interlaced, sixteen);
                let reduced = png(Cursor::new(&bytes), side, &cancel)
                    .unwrap()
                    .into_rgba8();
                assert_eq!(
                    reduced,
                    expected(side, false),
                    "side {side}, interlaced {interlaced}, 16 bits {sixteen}"
                );
            }
        }
    }

    #[test]
    fn an_image_that_fits_keeps_its_pixels() {
        let reduced = expected(2048, false);
        assert_eq!(reduced.dimensions(), (SIZE[0], SIZE[1]));
        for (x, y, found) in reduced.enumerate_pixels() {
            let wanted = pixel(x, y);
            for (found, wanted) in found.0.into_iter().zip(wanted) {
                // Low alpha loses precision in the multiplied sums.
                assert!(found.abs_diff(wanted) <= 2, "{x} {y}");
            }
        }
    }

    #[test]
    fn a_transparent_pixel_gives_no_color() {
        let mut reducer = Reducer::new([2, 1], 1).unwrap();
        reducer.add([0, 0], 1, [[200, 100, 50, 255], [0, 255, 0, 0]].into_iter());
        let reduced = reducer.finish().unwrap().into_rgba8();
        assert_eq!(reduced.get_pixel(0, 0).0, [200, 100, 50, 128]);
    }

    fn tiff_of(
        write: impl FnOnce(&mut tiff::encoder::TiffEncoder<Cursor<&mut Vec<u8>>>),
    ) -> Vec<u8> {
        let mut bytes = Vec::new();
        write(&mut tiff::encoder::TiffEncoder::new(Cursor::new(&mut bytes)).unwrap());
        bytes
    }

    #[test]
    fn a_tiff_is_the_average_of_its_blocks() {
        use tiff::encoder::colortype::{CMYK8, Gray8, RGB8, RGB16, RGBA8};
        let cancel = CancellationToken::new();
        let pixels = || (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| pixel(x, y)));
        let rgb: Vec<u8> = pixels().flat_map(|[r, g, b, _]| [r, g, b]).collect();
        let rgba: Vec<u8> = pixels().flatten().collect();
        let wide: Vec<u16> = rgb
            .iter()
            .map(|&sample| u16::from(sample) << 8 | 0x7f)
            .collect();
        let strips = |rows: u32, sixteen: bool| {
            tiff_of(|encoder| {
                if sixteen {
                    let mut image = encoder.new_image::<RGB16>(SIZE[0], SIZE[1]).unwrap();
                    image.rows_per_strip(rows).unwrap();
                    image.write_data(&wide).unwrap();
                } else {
                    let mut image = encoder.new_image::<RGB8>(SIZE[0], SIZE[1]).unwrap();
                    image.rows_per_strip(rows).unwrap();
                    image.write_data(&rgb).unwrap();
                }
            })
        };
        for side in [7, 20, 2048] {
            for (rows, sixteen) in [(1, false), (5, false), (43, false), (5, true)] {
                let reduced = tiff(Cursor::new(&strips(rows, sixteen)), side, &cancel).unwrap();
                assert_eq!(
                    reduced.into_rgba8(),
                    expected(side, true),
                    "side {side}, {rows} rows a strip, 16 bits {sixteen}"
                );
            }
            let alpha = tiff_of(|encoder| {
                encoder
                    .write_image::<RGBA8>(SIZE[0], SIZE[1], &rgba)
                    .unwrap();
            });
            let reduced = tiff(Cursor::new(&alpha), side, &cancel)
                .unwrap()
                .into_rgba8();
            assert_eq!(reduced, expected(side, false), "RGBA, side {side}");
        }

        // Gray and CMYK against the whole decode of the image crate.
        let gray: Vec<u8> = rgb.chunks(3).map(|pixel| pixel[0]).collect();
        let encoded = [
            tiff_of(|encoder| {
                encoder
                    .write_image::<Gray8>(SIZE[0], SIZE[1], &gray)
                    .unwrap()
            }),
            tiff_of(|encoder| {
                encoder
                    .write_image::<CMYK8>(SIZE[0], SIZE[1], &rgba)
                    .unwrap()
            }),
        ];
        for bytes in encoded {
            let whole = image::load_from_memory_with_format(&bytes, ImageFormat::Tiff).unwrap();
            let reduced = tiff(Cursor::new(&bytes), 2048, &cancel).unwrap();
            for (x, y, pixel) in whole.pixels() {
                assert_eq!(reduced.get_pixel(x, y), pixel, "{x} {y}");
            }
        }
    }

    /// An uncompressed TIFF with `entries` and its one strip or its tiles
    /// after them, for the layouts the encoder does not write.
    fn raw_tiff(entries: &[(u16, u32)], parts: &[Vec<u8>], tiles: bool) -> Vec<u8> {
        let (offsets, counts) = if tiles { (324, 325) } else { (273, 279) };
        let mut tags: Vec<(u16, u32, Vec<u32>)> = entries
            .iter()
            .map(|&(tag, value)| (tag, 1, vec![value]))
            .collect();
        let lengths: Vec<u32> = parts.iter().map(|part| part.len() as u32).collect();
        tags.push((offsets, lengths.len() as u32, Vec::new()));
        tags.push((counts, lengths.len() as u32, lengths.clone()));
        tags.sort_by_key(|(tag, ..)| *tag);
        // Header, directory, then the two lists, then the parts.
        let lists = 8 + 2 + tags.len() as u32 * 12 + 4;
        let data = lists + lengths.len() as u32 * 8;
        let mut starts = Vec::new();
        let mut next = data;
        for length in &lengths {
            starts.push(next);
            next += length;
        }
        let mut bytes = b"II*\0\x08\0\0\0".to_vec();
        bytes.extend((tags.len() as u16).to_le_bytes());
        for (tag, count, values) in &tags {
            bytes.extend(tag.to_le_bytes());
            bytes.extend(4u16.to_le_bytes());
            bytes.extend(count.to_le_bytes());
            let value = if *count > 1 {
                lists + if *tag == offsets { 0 } else { *count * 4 }
            } else if *tag == offsets {
                starts[0]
            } else {
                values[0]
            };
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend([0; 4]);
        for value in starts.iter().chain(&lengths) {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend(parts.concat());
        bytes
    }

    const BLACK_AND_WHITE: [(u16, u32); 5] =
        [(256, SIZE[0]), (257, SIZE[1]), (258, 1), (259, 1), (277, 1)];

    fn white(x: u32, y: u32) -> bool {
        (x / 3 + y / 5).is_multiple_of(2) || x == y
    }

    /// `rows` of `columns` pixels packed into bytes, from the corner `at`.
    fn packed(at: [u32; 2], [columns, rows]: [u32; 2]) -> Vec<u8> {
        (at[1]..at[1] + rows)
            .flat_map(|y| {
                (0..columns.div_ceil(8)).map(move |byte| {
                    (0..8).fold(0, |bits, bit| {
                        bits << 1 | u8::from(white(at[0] + byte * 8 + bit, y))
                    })
                })
            })
            .collect()
    }

    #[test]
    fn a_scan_in_black_and_white_keeps_every_pixel() {
        let cancel = CancellationToken::new();
        let strip = packed([0, 0], SIZE);
        for white_is_zero in [false, true] {
            let mut entries = BLACK_AND_WHITE.to_vec();
            entries.push((262, u32::from(!white_is_zero)));
            entries.push((278, SIZE[1]));
            let bytes = raw_tiff(&entries, std::slice::from_ref(&strip), false);
            let reduced = tiff(Cursor::new(&bytes), 2048, &cancel)
                .unwrap()
                .into_rgba8();
            let whole = image::load_from_memory_with_format(&bytes, ImageFormat::Tiff).unwrap();
            for (x, y, found) in reduced.enumerate_pixels() {
                let gray = if white(x, y) != white_is_zero { 255 } else { 0 };
                assert_eq!(found.0, [gray, gray, gray, 255], "{x} {y}");
                assert_eq!(whole.get_pixel(x, y), *found, "{x} {y}");
            }
        }
        // Tiles of 16 pixels a side, the last ones wider than the picture.
        let mut entries = BLACK_AND_WHITE.to_vec();
        entries.extend([(262, 1), (322, 16), (323, 16)]);
        let tiles: Vec<Vec<u8>> = (0..SIZE[1].div_ceil(16))
            .flat_map(|y| {
                (0..SIZE[0].div_ceil(16)).map(move |x| packed([x * 16, y * 16], [16, 16]))
            })
            .collect();
        let reduced = tiff(
            Cursor::new(&raw_tiff(&entries, &tiles, true)),
            2048,
            &cancel,
        )
        .unwrap();
        for (x, y, found) in reduced.into_rgba8().enumerate_pixels() {
            let gray = if white(x, y) { 255 } else { 0 };
            assert_eq!(found.0, [gray, gray, gray, 255], "{x} {y}");
        }
    }

    #[test]
    fn a_tile_of_billions_of_columns_is_refused_before_decoding() {
        let entries = [
            (256, 8),
            (257, 8),
            (258, 8),
            (259, 1),
            (262, 2),
            (277, 4),
            (322, 0xffff_fff0),
            (323, 16),
        ];
        let bytes = raw_tiff(&entries, &[vec![0; 64]], true);
        let refusal = check_tiff(&bytes).expect_err("one row would take 16 GiB");
        assert!(refusal.contains("96 MiB"), "{refusal}");
        assert_eq!(
            tiff(Cursor::new(&bytes), 20, &CancellationToken::new()),
            Err(part_too_large("strip or tile"))
        );
    }

    #[test]
    fn cut_short_or_canceled_data_is_an_error() {
        let png_bytes = encoded_png(false, false);
        let image = RgbImage::from_fn(SIZE[0], SIZE[1], |x, y| {
            let [red, green, blue, _] = pixel(x, y);
            image::Rgb([red, green, blue])
        });
        let mut tiff_bytes = Cursor::new(Vec::new());
        image.write_to(&mut tiff_bytes, ImageFormat::Tiff).unwrap();
        let tiff_bytes = tiff_bytes.into_inner();
        let cancel = CancellationToken::new();
        assert!(png(Cursor::new(&png_bytes[..png_bytes.len() / 2]), 20, &cancel).is_err());
        assert!(
            tiff(
                Cursor::new(&tiff_bytes[..tiff_bytes.len() / 2]),
                20,
                &cancel
            )
            .is_err()
        );
        assert!(tiff(Cursor::new(b"II*\0"), 20, &cancel).is_err());
        cancel.cancel();
        assert_eq!(
            png(Cursor::new(&png_bytes), 20, &cancel),
            Err(CANCELED.into())
        );
        assert_eq!(
            tiff(Cursor::new(&tiff_bytes), 20, &cancel),
            Err(CANCELED.into())
        );
    }

    #[test]
    fn impossible_dimensions_are_refused_before_anything_is_allocated() {
        for source in [[0, 5], [5, 0], [u32::MAX, 1], [u32::MAX, u32::MAX]] {
            assert!(Reducer::new(source, 2048).is_err(), "{source:?}");
        }
        assert_eq!(Reducer::new([40_000, 3], 2048).unwrap().size, [2048, 1]);
    }
}
