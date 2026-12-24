use crate::bit_reader::BitWriter;
use crate::filter::FilterResult;
use crate::limits::{size_fits, stop_flag};
use crate::object::stream::{ImageColorSpace, ImageData, ImageDecodeParams};
use alloc::borrow::Cow;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;
use hayro_jpeg2000::{ColorSpace, DecodeSettings};

impl ImageColorSpace {
    fn num_components(&self) -> u8 {
        match self {
            Self::Gray => 1,
            Self::Rgb => 3,
            Self::Cmyk => 4,
            Self::Unknown(num) => *num,
        }
    }
}

pub(crate) fn decode(data: &[u8], params: &ImageDecodeParams) -> Option<FilterResult<'static>> {
    use crate::object::stream::ImageColorSpace;

    if !headers_fit(data) {
        return None;
    }

    let settings = DecodeSettings {
        resolve_palette_indices: false,
        strict: false,
        target_resolution: params.target_dimension,
        cancel: stop_flag()
            .map(|stop| hayro_jpeg2000::CancelHandle::new(move || stop.load(Ordering::Relaxed))),
    };

    let image = params
        .num_components
        .filter(|_| !params.is_indexed)
        .and_then(|channels| hayro_jpeg2000::Image::from_codestream(data, channels, &settings).ok())
        .or_else(|| hayro_jpeg2000::Image::new(data, &settings).ok())?;

    let width = image.width();
    let height = image.height();
    let bpc = if params.is_indexed {
        image.original_bit_depth()
    } else {
        8
    };
    let cs = match image.color_space() {
        ColorSpace::Gray => ImageColorSpace::Gray,
        ColorSpace::RGB => ImageColorSpace::Rgb,
        ColorSpace::CMYK => ImageColorSpace::Cmyk,
        ColorSpace::Unknown { num_channels } => ImageColorSpace::Unknown(*num_channels),
        ColorSpace::Icc {
            num_channels: num_components,
            ..
        } => match num_components {
            1 => ImageColorSpace::Gray,
            3 => ImageColorSpace::Rgb,
            4 => ImageColorSpace::Cmyk,
            _ => return None,
        },
    };
    let has_alpha = image.has_alpha();
    if !size_fits(width, height, cs.num_components() + u8::from(has_alpha)) {
        return None;
    }
    let mut decoder_context = hayro_jpeg2000::DecoderContext::default();
    let bitmap = image.decode(&mut decoder_context).ok()?.data_u8().ok()?;

    let (mut data, mut alpha) = if !has_alpha {
        (bitmap, None)
    } else {
        let total_channels = cs.num_components() + 1;
        let mut color_channels = Vec::with_capacity(
            (bitmap.len() / total_channels as usize) * cs.num_components() as usize,
        );
        let mut alpha_channel = Vec::with_capacity(bitmap.len() / total_channels as usize);

        for sample in bitmap.chunks_exact(total_channels as usize) {
            let (alpha, color) = sample.split_last()?;
            alpha_channel.push(*alpha);
            color_channels.extend_from_slice(color);
        }

        (color_channels, Some(alpha_channel))
    };

    // The decoder always outputs 8 bits.
    if bpc != 8 {
        data = scale(&data, bpc, cs.num_components(), width, height)?;
        alpha = alpha.and_then(|alpha| scale(&alpha, bpc, cs.num_components(), width, height));
    }

    Some(FilterResult {
        data: Cow::Owned(data),
        image_data: Some(ImageData {
            alpha,
            color_space: Some(cs),
            bits_per_component: bpc,
            width,
            height,
        }),
    })
}

fn scale(
    data: &[u8],
    bit_per_component: u8,
    num_components: u8,
    width: u32,
    height: u32,
) -> Option<Vec<u8>> {
    if bit_per_component == 0 || bit_per_component > 32 {
        return None;
    }

    let div_factor = ((1 << 8) - 1) as f32;
    let mul_factor = ((1_u32 << bit_per_component) - 1) as f32;

    let bits_per_row = (width as usize)
        .checked_mul(num_components as usize)?
        .checked_mul(bit_per_component as usize)?;
    let input_len = bits_per_row.div_ceil(8).checked_mul(height as usize)?;
    let mut input = vec![0; input_len];
    let mut writer = BitWriter::new(&mut input, bit_per_component)?;
    let components_per_row = (num_components as usize).checked_mul(width as usize)?;

    for bytes in data.chunks_exact(components_per_row) {
        for byte in bytes {
            let scaled = ((*byte as f32 / div_factor) * mul_factor + 0.5) as u32;
            writer.write(scaled)?;
        }

        writer.align();
    }

    let final_pos = writer.cur_pos();
    input.truncate(final_pos);

    Some(input)
}

/// Whether the headers in `data` ask for no more tiles and code blocks than the decoder can hold.
///
/// It makes a list of all tiles, and then one of the code blocks of each tile, before it reads
/// them. The headers can be in many places, so this looks for their markers in all of the data.
/// What looks like one by chance only makes the estimate higher.
fn headers_fit(data: &[u8]) -> bool {
    const MAX_TILES: u64 = 1 << 16;
    const MAX_COMPONENT_TILES: u64 = 1 << 18;
    const MAX_BLOCK_BYTES: u64 = 64 << 20;

    let mut coding = Coding {
        layers: 1,
        block: (6, 6),
    };
    for (idx, _) in data
        .windows(2)
        .enumerate()
        .filter(|(_, marker)| marker[0] == 0xFF)
    {
        let _ = coding.read(&data[idx + 1..]);
    }

    data.windows(4)
        .enumerate()
        .filter(|(_, bytes)| *bytes == [0xFF, 0x4F, 0xFF, 0x51])
        .filter_map(|(idx, _)| ImageSize::read(&data[idx + 8..]))
        .all(|size| {
            let components = size.components;
            // One tile at a time, for all resolutions, with those that only touch it.
            let across = (size.tile.0 >> coding.block.0) + 1;
            let down = (size.tile.1 >> coding.block.1) + 1;
            let blocks = across
                .saturating_mul(down)
                .saturating_add(6 * (across + down) + 388);
            let block_bytes = blocks
                .saturating_mul(256 + 24 * coding.layers)
                .saturating_mul(components);

            u32::try_from(size.image.0)
                .ok()
                .zip(u32::try_from(size.image.1).ok())
                .is_some_and(|(width, height)| size_fits(width, height, 1))
                && size.tiles <= MAX_TILES
                && size.tiles * components <= MAX_COMPONENT_TILES
                && block_bytes <= MAX_BLOCK_BYTES
        })
}

/// The most layers, and the smallest code block, as powers of two.
struct Coding {
    layers: u64,
    block: (u8, u8),
}

impl Coding {
    /// Reads a coding style, whose marker starts with the byte before `data`.
    fn read(&mut self, data: &[u8]) -> Option<()> {
        // For all components, or for one with an index of one or two bytes.
        let styles: &[usize] = match data.first()? {
            0x52 => &[3],
            0x53 => &[4, 5],
            _ => return None,
        };
        for &start in styles {
            let mut fields = start + 1;
            if data[0] == 0x52 {
                let layers = u16::from_be_bytes([*data.get(5)?, *data.get(6)?]);
                if *data.get(4)? > 4 || !(1..=32).contains(&layers) {
                    return None;
                }
                self.layers = self.layers.max(u64::from(layers));
                fields = 8;
            }
            let Some(&[levels, width, height, _, transform]) = data.get(fields..fields + 5) else {
                continue;
            };
            if levels > 32 || width > 8 || height > 8 || width + height > 8 || transform > 1 {
                continue;
            }
            self.block.0 = self.block.0.min(width + 2);
            self.block.1 = self.block.1.min(height + 2);
            // A precinct can be smaller than a block, and has half of its size in most subbands.
            if data[start] & 1 != 0 {
                for sizes in data.iter().skip(fields + 5).take(usize::from(levels) + 1) {
                    self.block.0 = self.block.0.min((sizes & 0xF).saturating_sub(1));
                    self.block.1 = self.block.1.min((sizes >> 4).saturating_sub(1));
                }
            }
        }
        Some(())
    }
}

struct ImageSize {
    image: (u64, u64),
    /// The size of a tile within the image.
    tile: (u64, u64),
    tiles: u64,
    components: u64,
}

impl ImageSize {
    fn read(data: &[u8]) -> Option<Self> {
        let field = |idx: usize| {
            let bytes = data.get(idx * 4..idx * 4 + 4)?;
            Some(u64::from(u32::from_be_bytes(bytes.try_into().ok()?)))
        };
        let components = u64::from(u16::from_be_bytes([*data.get(32)?, *data.get(33)?]));
        // The samples of a component can be further apart.
        let spacing = |idx: usize| {
            let components = data[34..].chunks_exact(3).take(components as usize);
            components
                .map(|component| component[idx])
                .min()
                .map(u64::from)
        };
        let axis = |idx: usize| {
            let (end, start) = (field(idx)?, field(idx + 2)?);
            let (tile, first) = (field(idx + 4)?, field(idx + 6)?);
            let spacing = spacing(idx + 1)?.max(1);
            let image = end.saturating_sub(start).div_ceil(spacing);
            let tiles = end.saturating_sub(first).checked_div(tile)? + 1;
            Some((image, image.min(tile.div_ceil(spacing)), tiles))
        };
        let (width, tile_width, columns) = axis(0)?;
        let (height, tile_height, rows) = axis(1)?;

        Some(Self {
            image: (width, height),
            tile: (tile_width, tile_height),
            tiles: columns.saturating_mul(rows),
            components,
        })
    }
}
