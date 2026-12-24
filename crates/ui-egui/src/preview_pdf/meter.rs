//! Estimates what a page needs before it is drawn.
//!
//! The renderer keeps every outline, picture and mask of a page until the end, and nothing stops
//! it while it fills the pixels. A small file can ask for more memory and time than there is, so
//! the meter interprets the page first, adds up the estimates, and ends the work at a limit.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use hayro::hayro_interpret::encode::{EncodedShadingPattern, EncodedShadingType};
use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::pattern::{Pattern, TilingPattern};
use hayro::hayro_interpret::util::x_y_advances;
use hayro::hayro_interpret::{
    BlendMode, CacheKey as _, ClipPath, Context, Device, DrawMode, DrawProps, Image,
    ImageDrawProps, InterpreterCache, InterpreterSettings, Paint, SoftMask, StrokeProps,
    interpret_page,
};
use hayro::hayro_syntax::limits::{check, data_size, exceed};
use hayro::hayro_syntax::object::dict::keys::{
    COLORSPACE, FUNCTION_TYPE, HEIGHT, MASK, SMASK, WIDTH,
};
use hayro::hayro_syntax::object::{Array, Name, Object, Stream};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Affine, BezPath, PathEl, Point, Rect, Vec2};

use super::fonts::{Numbers, Probe};

/// The renderer keeps about 30 bytes for each block of 4 x 4 pixels that an edge crosses.
const MAX_BLOCKS: f64 = 16e6;
/// Pictures, masks and cached glyphs.
const MAX_BYTES: f64 = 512e6;
/// The time that the renderer cannot be stopped, on a fast computer.
const MAX_SECONDS: f64 = 5.0;

/// The side of a block.
const BLOCK: f64 = 4.0;
/// The renderer draws smaller glyphs once and keeps the picture.
const MAX_CACHED_GLYPH: f64 = 128.0;
/// The renderer draws a line without its dashes when they are shorter.
const MIN_DASH_PERIOD: f64 = 0.1;
/// The pixels of a shading that are drawn first to measure the time.
const SAMPLES: f64 = 256.0;
/// The seconds from which a larger part of a shading is measured.
const SMALL_ESTIMATE: f64 = 0.05;
/// The seconds after which a part is large enough to tell that the whole takes too long.
const LONG_SAMPLE: f64 = 0.25;
/// Reading more stencils takes time, and fewer do not need much memory.
const UNREAD_STENCILS: u32 = 32;

// Measured on an Apple M-series processor, for one pixel, and rounded up.
const PLAIN: f64 = 0.2e-9;
const GRADIENT: f64 = 0.7e-9;
const PICTURE: f64 = 4e-9;
const BLENDED: f64 = 1e-9;
/// The modes that take the hue, saturation, color or luminosity.
const BLENDED_AS_COLOR: f64 = 6e-9;
/// For one byte of a calculator function.
const EVALUATED: f64 = 0.6e-9;
/// For a group, without its pixels.
const GROUP: Cost = Cost {
    blocks: 0.0,
    bytes: 1024.0,
    seconds: 20e-6,
};

#[derive(Debug, Default, Clone, Copy)]
struct Cost {
    blocks: f64,
    bytes: f64,
    seconds: f64,
}

/// Ends the watched work when `page` needs more than the limits.
///
/// Tells which numbers the glyphs of missing fonts have, for the resolver that draws the page.
pub(super) fn measure(
    page: &Page<'_>,
    width: u16,
    height: u16,
    transform: Affine,
    settings: &InterpreterSettings,
) -> Numbers {
    let bounds = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
    let cache = InterpreterCache::new();
    let fonts = Arc::new(Probe::default());
    let settings = InterpreterSettings {
        font_resolver: fonts.resolver(),
        ..settings.clone()
    };
    let mut context = Context::new(transform, bounds, &cache, page.xref(), settings);
    let mut meter = Meter::new(bounds, fonts);
    interpret_page(page, &mut context, &mut meter);
    meter.numbers
}

struct Meter {
    page: Rect,
    cost: Cost,
    /// How many times the renderer repeats what is drawn now, for the copies of a pattern cell.
    copies: f64,
    clips: Vec<Clip>,
    groups: Vec<Group>,
    masks: HashSet<u128>,
    outlines: HashMap<u128, Outline>,
    glyphs: HashSet<(u128, [u64; 5])>,
    stencils: u32,
    fonts: Arc<Probe>,
    numbers: Numbers,
}

#[derive(Clone, Copy)]
struct Clip {
    area: Rect,
    blocks: f64,
}

struct Group {
    /// What is drawn in it so far.
    area: Rect,
    mode: BlendMode,
}

/// A glyph in the units of its font.
#[derive(Clone, Copy)]
struct Outline {
    segments: f64,
    /// The sum of the widths and of the heights of the segments.
    extent: Vec2,
    bounds: Rect,
}

/// A shape on the page.
#[derive(Clone, Copy)]
struct Area {
    blocks: f64,
    bounds: Rect,
    /// The length of its outline in pixels, also outside the page.
    length: f64,
}

impl Meter {
    fn new(page: Rect, fonts: Arc<Probe>) -> Self {
        Self {
            page,
            cost: Cost::default(),
            copies: 1.0,
            clips: Vec::new(),
            groups: Vec::new(),
            masks: HashSet::new(),
            outlines: HashMap::new(),
            glyphs: HashSet::new(),
            stencils: 0,
            fonts,
            numbers: Numbers::new(),
        }
    }

    fn add(&mut self, cost: Cost) {
        let Cost {
            blocks,
            bytes,
            seconds,
        } = &mut self.cost;
        *blocks += cost.blocks * self.copies;
        *bytes += cost.bytes * self.copies;
        *seconds += cost.seconds * self.copies;
        // A sum that is not a number is over the limit too.
        let fits = *blocks <= MAX_BLOCKS && *bytes <= MAX_BYTES && *seconds <= MAX_SECONDS;
        if !fits {
            exceed();
        }
    }

    /// Adds a picture that the renderer makes or keeps.
    fn picture(&mut self, pixels: f64) {
        self.add(Cost {
            bytes: 4.0 * pixels,
            seconds: 2.0 * PLAIN * pixels,
            ..Cost::default()
        });
    }

    fn blocks(&mut self, blocks: f64) {
        self.add(Cost {
            blocks,
            ..Cost::default()
        });
    }

    fn clip(&self) -> Clip {
        self.clips.last().copied().unwrap_or(Clip {
            area: self.page,
            blocks: 0.0,
        })
    }

    /// Adds a shape with this time for each of its pixels.
    fn draw(&mut self, area: Area, pixel: f64) {
        let clip = self.clip();
        let visible = common(area.bounds, clip.area);
        self.add(Cost {
            blocks: area.blocks + clip.blocks * share(visible, clip.area),
            // The renderer keeps a command for each strip of 256 x 4 pixels.
            bytes: visible.area() / 64.0,
            seconds: visible.area() * pixel,
        });
        if let Some(group) = self.groups.last_mut() {
            group.area = if group.area.is_zero_area() {
                visible
            } else {
                group.area.union(visible)
            };
        }
    }

    fn rect(&self, rect: Rect) -> Area {
        let bounds = common(rect, self.page);
        Area {
            blocks: 2.0 + bounds.height() / BLOCK * 2.0,
            bounds,
            length: 0.0,
        }
    }

    fn mask(&mut self, mask: Option<&SoftMask<'_>>) {
        if let Some(mask) = mask
            && self.masks.insert(mask.cache_key())
        {
            self.picture(self.page.area());
            self.nested(|meter| mask.interpret(meter));
        }
    }

    /// Runs `work` for something that the renderer draws by itself and then uses as a picture.
    fn nested(&mut self, work: impl FnOnce(&mut Self)) {
        let clips = std::mem::take(&mut self.clips);
        let groups = std::mem::take(&mut self.groups);
        let masks = std::mem::take(&mut self.masks);
        work(self);
        self.clips = clips;
        self.groups = groups;
        self.masks = masks;
    }

    /// Adds what a pattern needs for a shape with these bounds.
    fn paint(&mut self, paint: &Paint<'_>, bounds: Rect) {
        let Paint::Pattern(pattern) = paint else {
            return;
        };
        let area = common(bounds, self.page);
        match &**pattern {
            Pattern::Shading(shading) => {
                let encoded = shading.encode();
                let is_gradient = matches!(
                    &encoded.shading_type,
                    EncodedShadingType::RadialAxial(gradient)
                        if gradient.as_svg_gradient(&encoded, 0.01).is_some()
                );
                if !is_gradient {
                    self.shading(&encoded, area);
                }
            }
            Pattern::Tiling(tiling) => self.tiling(tiling, area),
        }
    }

    /// Adds a shading that the renderer draws to a picture first, one pixel after the other.
    fn shading(&mut self, shading: &EncodedShadingPattern, area: Rect) {
        let size = (area.width() + 1.0) * (area.height() + 1.0);
        self.picture(size);

        // Smaller pictures tell how long that takes. They also take the time to get started, so
        // larger ones follow until that no longer matters.
        let mut scale = (SAMPLES / size).sqrt().min(1.0);
        let mut last = f64::INFINITY;
        loop {
            let started = Instant::now();
            let (width, height, _) = shading.sample_texture(area, scale as f32, |_| {});
            let elapsed = started.elapsed().as_secs_f64();
            let seconds = elapsed * size / (f64::from(width) * f64::from(height));
            let is_enough = scale == 1.0
                || seconds < SMALL_ESTIMATE
                || seconds > last / 2.0 && seconds < MAX_SECONDS
                || elapsed > LONG_SAMPLE;
            self.add(Cost {
                seconds: if is_enough { seconds } else { elapsed },
                ..Cost::default()
            });
            if is_enough {
                break;
            }
            last = seconds;
            scale = (scale * 2.0).min(1.0);
        }
    }

    fn tiling(&mut self, tiling: &TilingPattern<'_>, area: Rect) {
        let area = tiling.matrix.inverse().transform_rect_bbox(area);
        let (x, y) = x_y_advances(&tiling.matrix);
        let cell = tiling.bbox;
        // The size of the picture and the copies of the cell in it, along one axis.
        let axis = |scale: f64, cell: f64, step: f32, visible: f64| {
            let step = f64::from(step.abs());
            if visible >= step {
                ((step * scale).max(1.0), (cell / step).ceil().max(1.0))
            } else {
                (
                    (visible * scale).max(1.0) + 1.0,
                    ((cell + visible) / step).ceil().max(1.0),
                )
            }
        };
        let (width, columns) = axis(x.length(), cell.width(), tiling.x_step, area.width());
        let (height, rows) = axis(y.length(), cell.height(), tiling.y_step, area.height());

        let copies = self.copies;
        self.picture(width * height);
        self.copies *= columns * rows;
        // Each copy interprets the cell again.
        self.blocks(16.0);
        let page = std::mem::replace(&mut self.page, Rect::new(0.0, 0.0, width, height));
        let scale = Affine::scale_non_uniform(x.length(), y.length());
        self.nested(|meter| {
            tiling.interpret(meter, scale * Affine::translate(-cell.origin().to_vec2()));
        });
        self.page = page;
        self.copies = copies;
    }

    fn stencil(&mut self, paint: &Paint<'_>, bounds: Rect) {
        if matches!(paint, Paint::Pattern(_)) {
            // The renderer makes a mask of the whole page.
            self.picture(self.page.area());
            self.paint(paint, bounds);
        }
    }

    fn fill(&mut self, path: &BezPath, props: &DrawProps<'_>) {
        let area = self.outline(path, props.transform, 0.0);
        self.paint(&props.paint, area.bounds);
        self.mask(props.soft_mask.as_ref());
        self.draw(area, pixel(&props.paint, props.blend_mode));
    }

    fn stroke(&mut self, path: &BezPath, props: &DrawProps<'_>, stroke: &StrokeProps) {
        let (x, y) = x_y_advances(&props.transform);
        let scale = x.length().max(y.length());
        let width = (f64::from(stroke.line_width) * scale).max(1.0);
        let reach = width / 2.0 * f64::from(stroke.miter_limit).max(std::f64::consts::SQRT_2);
        let mut area = self.outline(path, props.transform, reach);
        // The two sides of a thin line are in the same blocks.
        area.blocks *= (1.0 + width / BLOCK).min(2.0);

        area.blocks += dashes(stroke, scale, area);
        self.paint(&props.paint, area.bounds);
        self.mask(props.soft_mask.as_ref());
        self.draw(area, pixel(&props.paint, props.blend_mode));
    }

    /// The path on the page, where each of its lines can color what is within `reach` of it.
    fn outline(&self, path: &BezPath, transform: Affine, reach: f64) -> Area {
        let (mut blocks, mut length) = (0.0, 0.0);
        let mut bounds: Option<Rect> = None;
        segments(path, |from, to| {
            let line = Rect::from_points(transform * from, transform * to);
            length += line.width() + line.height();
            let line = line.inflate(reach, reach);
            bounds = Some(bounds.map_or(line, |bounds| bounds.union(line)));
            blocks += 1.0 + crossed(line, self.page);
        });
        Area {
            blocks,
            bounds: common(bounds.unwrap_or(Rect::ZERO), self.page),
            length,
        }
    }

    /// The area of a glyph, or `None` when the renderer draws nothing for it.
    fn glyph(&mut self, glyph: &Glyph<'_>, transform: Affine, cached: bool) -> Option<Area> {
        let Glyph::Outline(glyph) = glyph else {
            return None;
        };
        self.fonts.see(glyph, &mut self.numbers);
        let key = glyph.identifier().glyph_key();
        let outline = *self.outlines.entry(key).or_insert_with(|| {
            let path = glyph.outline();
            let mut outline = Outline {
                segments: 0.0,
                extent: Vec2::ZERO,
                bounds: path.control_box(),
            };
            segments(&path, |from, to| {
                outline.segments += 1.0;
                outline.extent += Vec2::new((to.x - from.x).abs(), (to.y - from.y).abs());
            });
            outline
        });
        if outline.segments == 0.0 {
            return None;
        }

        let bounds = transform.transform_rect_bbox(outline.bounds);
        if cached && bounds.width() <= MAX_CACHED_GLYPH && bounds.height() <= MAX_CACHED_GLYPH {
            let [a, b, c, d, x, _] = transform.as_coeffs();
            let position = (x * 4.0).round().rem_euclid(4.0);
            if self
                .glyphs
                .insert((key, [a, b, c, d, position].map(f64::to_bits)))
            {
                let size = (bounds.width() + 2.0) * (bounds.height() + 2.0);
                self.picture(size);
            }
            return Some(self.rect(bounds));
        }

        let [a, b, c, d, _, _] = transform.as_coeffs();
        let Vec2 { x, y } = outline.extent;
        let length = (a.abs() + b.abs()) * x + (c.abs() + d.abs()) * y;
        let most = (self.page.width() + self.page.height()) / BLOCK * outline.segments;
        let bounds = common(bounds, self.page);
        Some(Area {
            blocks: outline.segments
                + if bounds.is_zero_area() {
                    0.0
                } else {
                    (length / BLOCK).min(most)
                },
            bounds,
            length,
        })
    }

    fn glyphs(
        &mut self,
        run: &GlyphRun<'_, '_>,
        props: &DrawProps<'_>,
        stroke: Option<&StrokeProps>,
    ) {
        let cached = stroke.is_none() && matches!(props.paint, Paint::Color(_));
        let mut all: Option<Rect> = None;
        for glyph in run.glyphs() {
            check();
            let transform = props.transform * glyph.transform();
            if let Some(mut area) = self.glyph(glyph, transform, cached) {
                if let Some(stroke) = stroke {
                    let (x, y) = x_y_advances(&props.transform);
                    let scale = x.length().max(y.length());
                    area.blocks = 2.0 * area.blocks + dashes(stroke, scale, area);
                }
                all = Some(all.map_or(area.bounds, |all| all.union(area.bounds)));
                self.draw(area, pixel(&props.paint, props.blend_mode));
            }
        }
        if let Some(bounds) = all {
            self.paint(&props.paint, bounds);
        }
        self.mask(props.soft_mask.as_ref());
    }
}

impl<'a> Device<'a> for Meter {
    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, mode: &DrawMode) {
        match mode {
            DrawMode::Fill(_) => self.fill(path, &props),
            DrawMode::Stroke(stroke) => self.stroke(path, &props, stroke),
            DrawMode::FillAndStroke(_, stroke) => {
                self.fill(path, &props);
                self.stroke(path, &props, stroke);
            }
            DrawMode::Invisible => {}
        }
    }

    fn push_clip_path(&mut self, path: &ClipPath) {
        let outer = self.clip();
        let area = self.outline(&path.path, Affine::IDENTITY, 0.0);
        let visible = common(area.bounds, outer.area);
        let blocks = area.blocks + outer.blocks * share(visible, outer.area);
        self.blocks(blocks);
        self.clips.push(Clip {
            area: visible,
            blocks,
        });
    }

    fn push_transparency_group(
        &mut self,
        _opacity: f32,
        mask: Option<SoftMask<'a>>,
        mode: BlendMode,
        _isolated: bool,
        _knockout: bool,
    ) {
        self.mask(mask.as_ref());
        self.add(GROUP);
        self.groups.push(Group {
            area: Rect::ZERO,
            mode,
        });
    }

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        if !matches!(mode, DrawMode::Invisible) {
            for glyph in run.glyphs() {
                if let Glyph::Type3(shape) = &**glyph {
                    shape.interpret(self, props.transform, glyph.transform(), &props.paint);
                }
            }
        }
        match mode {
            DrawMode::Fill(_) => self.glyphs(run, &props, None),
            DrawMode::Stroke(stroke) => self.glyphs(run, &props, Some(stroke)),
            DrawMode::FillAndStroke(_, stroke) => {
                self.glyphs(run, &props, None);
                self.glyphs(run, &props, Some(stroke));
            }
            DrawMode::Invisible => {}
        }
    }

    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        let (width, height) = (f64::from(image.width()), f64::from(image.height()));
        let bounds = props
            .transform
            .transform_rect_bbox(Rect::new(0.0, 0.0, width, height));
        if !bounds.overlaps(self.page) {
            return;
        }

        let (x, y) = x_y_advances(&props.transform);
        let (x, y) = (x.length(), y.length());
        let drawn = (width * x, height * y);
        let stream = match &image {
            Image::Stencil(stencil) => stencil.stream(),
            Image::Raster(raster) => raster.stream(),
        };
        self.picture(kept((image.width(), image.height()), drawn, stream));
        let dict = stream.dict();
        if dict.contains_key(SMASK) || dict.contains_key(MASK) {
            // The renderer keeps the mask in a picture of its own when it has another size.
            let mask = [SMASK, MASK]
                .iter()
                .find_map(|key| dict.get::<Stream<'_>>(key));
            let mask = mask.as_ref().unwrap_or(stream);
            let side = |key| mask.dict().get::<u32>(key).unwrap_or(0);
            self.picture(kept((side(WIDTH), side(HEIGHT)), drawn, mask));
            self.add(GROUP);
        }
        if let Some(code) = tint_code(stream) {
            self.add(Cost {
                seconds: code * width * height * EVALUATED,
                ..Cost::default()
            });
        }
        if let Image::Stencil(stencil) = &image {
            self.stencils += 1;
            if self.stencils > UNREAD_STENCILS {
                let target = ((width * x).ceil() as u32, (height * y).ceil() as u32);
                stencil.with_stencil(|_, paint| self.stencil(paint, bounds), Some(target));
            }
        }
        let area = self.rect(bounds);
        self.mask(props.soft_mask.as_ref());
        self.draw(area, PICTURE + blending(props.blend_mode));
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn pop_transparency_group(&mut self) {
        if let Some(group) = self.groups.pop() {
            let area = self.rect(group.area);
            self.draw(area, PLAIN + blending(group.mode));
        }
    }
}

/// The blocks for the dashes of an outline. The renderer makes all of them, also outside the page.
fn dashes(stroke: &StrokeProps, scale: f64, area: Area) -> f64 {
    let period: f32 = stroke.dash_array.iter().map(|length| length.abs()).sum();
    let period = f64::from(period) * scale;
    if period < MIN_DASH_PERIOD || area.bounds.is_zero_area() {
        return 0.0;
    }
    4.0 * area.length / period * stroke.dash_array.len() as f64
}

/// The pixels of the picture that the renderer keeps for an image that covers `drawn` pixels.
fn kept(size: (u32, u32), drawn: (f64, f64), image: &Stream<'_>) -> f64 {
    let (width, height) = data_size(image, size);
    let (width, height) = (f64::from(width), f64::from(height));
    // The renderer scales a picture down before it draws it, and not up.
    if drawn.0 < width || drawn.1 < height {
        (drawn.0 + 1.0).min(32767.0) * (drawn.1 + 1.0).min(32767.0)
    } else {
        width * height
    }
}

/// The time to draw a pixel with this paint.
fn pixel(paint: &Paint<'_>, mode: BlendMode) -> f64 {
    let paint = match paint {
        Paint::Color(_) => PLAIN,
        Paint::Pattern(_) => GRADIENT,
    };
    paint + blending(mode)
}

fn blending(mode: BlendMode) -> f64 {
    match mode {
        BlendMode::Normal => 0.0,
        BlendMode::Hue | BlendMode::Saturation | BlendMode::Color | BlendMode::Luminosity => {
            BLENDED_AS_COLOR
        }
        _ => BLENDED,
    }
}

/// The size of the function that turns the inks of an image into colors.
///
/// The renderer evaluates it for each pixel. For a single ink it makes a table first.
fn tint_code(image: &Stream<'_>) -> Option<f64> {
    let space = image.dict().get::<Array<'_>>(COLORSPACE)?;
    let mut space = space.iter::<Object<'_>>();
    let Object::Name(name) = space.next()? else {
        return None;
    };
    if name != Name::new(b"DeviceN")? {
        return None;
    }
    let Object::Stream(function) = space.nth(2)? else {
        return None;
    };
    if function.dict().get::<u8>(FUNCTION_TYPE) != Some(4) {
        return None;
    }
    Some(function.decoded().ok()?.len() as f64)
}

/// Calls `line` for the segments of `path`, with the control points of a curve as its corners.
fn segments(path: &BezPath, mut line: impl FnMut(Point, Point)) {
    let (mut start, mut last) = (Point::ZERO, Point::ZERO);
    let mut to = |last: &mut Point, point: Point| {
        line(*last, point);
        *last = point;
    };
    for element in path.elements() {
        match *element {
            PathEl::MoveTo(point) => (start, last) = (point, point),
            PathEl::LineTo(point) => to(&mut last, point),
            PathEl::QuadTo(a, point) => {
                to(&mut last, a);
                to(&mut last, point);
            }
            PathEl::CurveTo(a, b, point) => {
                to(&mut last, a);
                to(&mut last, b);
                to(&mut last, point);
            }
            PathEl::ClosePath => to(&mut last, start),
        }
    }
}

/// The blocks that a line with these bounds crosses on the page.
fn crossed(line: Rect, page: Rect) -> f64 {
    // What is left of the page still decides which pixels are inside of the shape.
    let below = line.y0.max(page.y0);
    let height = line.y1.min(page.y1) - below;
    if height < 0.0 || line.x0 > page.x1 {
        return 0.0;
    }
    let width = (line.x1.min(page.x1) - line.x0.max(page.x0)).max(0.0);
    (width + height) / BLOCK
}

/// The part of `a` in `b`, which can be empty.
fn common(a: Rect, b: Rect) -> Rect {
    let area = a.intersect(b);
    if area.is_finite() { area } else { b }
}

/// How much of `whole` is in `part`.
fn share(part: Rect, whole: Rect) -> f64 {
    if whole.is_zero_area() {
        0.0
    } else {
        part.area() / whole.area()
    }
}
