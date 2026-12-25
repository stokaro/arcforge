//! Opens a PDF and draws its pages, within limits of time and memory.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use arcforge_core::{BuildVariant, EditionFeature};
use hayro::hayro_interpret::util::TransformExt as _;
use hayro::hayro_interpret::{
    FontResolverFn, InterpreterSettings, InterpreterWarning, RenderContent,
};
use hayro::hayro_syntax::limits::{Ended, MAX_PAGES, MAX_STREAM, watch};
use hayro::hayro_syntax::object::dict::keys::USER_UNIT;
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::{Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{RenderCache, RenderSettings};

use super::fonts::{self, Installed};
use super::meter::measure;

pub(super) const MAX_SIDE: f32 = 1600.0;
const OPEN_TIME_LIMIT: Duration = Duration::from_secs(3);
const PAGE_TIME_LIMIT: Duration = Duration::from_secs(15);
const MAX_USER_UNIT: f32 = 75_000.0;

pub(super) struct Document {
    pdf: Pdf,
    /// The size of the page contents that `pdf` keeps.
    contents: usize,
    fonts: FontResolverFn,
}

impl Document {
    /// `installed` is called when the PDF needs a font that is not in it.
    pub fn open(
        bytes: Arc<Vec<u8>>,
        installed: fn() -> Installed,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let pdf = within(OPEN_TIME_LIMIT, cancel, || Pdf::new(bytes))
            .map_err(|end| match end {
                End::Canceled => "PDF preview canceled.",
                End::TimeOver => "Opening the PDF exceeded its time limit.",
                End::Limit => "This PDF exceeds the limits of the preview.",
                End::Failed => "The PDF could not be read.",
            })?
            .map_err(|error| match error {
                LoadPdfError::Decryption(_)
                    if !BuildVariant::CURRENT.has(EditionFeature::Passwords) =>
                {
                    "This edition of ArcForge does not open encrypted PDF files."
                }
                LoadPdfError::Decryption(_) => "This PDF requires a password.",
                LoadPdfError::Invalid => "The PDF could not be read.",
            })?;
        if pdf.pages().len() > MAX_PAGES {
            return Err("This PDF has too many pages to preview.".into());
        }
        if pdf.pages().is_empty() {
            return Err("The PDF has no pages.".into());
        }
        Ok(Self {
            pdf,
            contents: 0,
            fonts: fonts::resolver(installed),
        })
    }

    pub fn pages(&self) -> &[Page<'_>] {
        self.pdf.pages()
    }

    pub fn render(
        &mut self,
        index: usize,
        cancel: &AtomicBool,
    ) -> Result<egui::ColorImage, String> {
        let page = self
            .pdf
            .pages()
            .get(index)
            .ok_or("This PDF page is unavailable.")?;
        let result = within(PAGE_TIME_LIMIT, cancel, || {
            let image = render_page(page, &self.fonts);
            (image, page.page_stream().map_or(0, <[u8]>::len))
        });
        let (image, contents) = result.map_err(|end| match end {
            End::Canceled => "PDF preview canceled.",
            End::TimeOver => "This PDF page took too long to render.",
            End::Limit => "PDF page exceeded its rendering limits.",
            End::Failed => "The PDF page could not be rendered.",
        })?;

        // A page keeps its contents as long as the document is open.
        self.contents += contents;
        if self.contents > MAX_STREAM
            && let Ok(Ok(pdf)) = within(OPEN_TIME_LIMIT, cancel, || {
                Pdf::new(self.pdf.data().clone())
            })
        {
            self.pdf = pdf;
            self.contents = 0;
        }
        image
    }
}

enum End {
    Canceled,
    TimeOver,
    Limit,
    Failed,
}

/// Runs `work`, and stops it when `cancel` is set or the time is over.
fn within<T>(limit: Duration, cancel: &AtomicBool, work: impl FnOnce() -> T) -> Result<T, End> {
    let started = Instant::now();
    let stop = Arc::new(AtomicBool::new(false));
    std::thread::scope(|scope| {
        let (finished, wait) = mpsc::channel::<()>();
        let set_stop = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("arcforge-pdf-deadline".into())
            .spawn_scoped(scope, move || {
                while !cancel.load(Ordering::Relaxed) && started.elapsed() < limit {
                    match wait.recv_timeout(Duration::from_millis(12)) {
                        Err(RecvTimeoutError::Timeout) => {}
                        _ => return,
                    }
                }
                set_stop.store(true, Ordering::Relaxed);
            })
            .map_err(|_| End::Failed)?;
        let result = watch(&stop, work);
        drop(finished);
        if cancel.load(Ordering::Relaxed) {
            return Err(End::Canceled);
        }
        if started.elapsed() >= limit {
            return Err(End::TimeOver);
        }
        result.map_err(|ended| match ended {
            Ended::Limit => End::Limit,
            Ended::Stopped | Ended::Panicked => End::Failed,
        })
    })
}

fn render_page(page: &Page<'_>, fonts: &FontResolverFn) -> Result<egui::ColorImage, String> {
    let (width, height) = page.render_dimensions();
    let (width, height) = (width * user_unit(page), height * user_unit(page));
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return Err("The PDF has invalid page dimensions.".into());
    }

    let scale = (MAX_SIDE / width.max(height)).min(2.0);
    let extent = |points: f32| (points * scale).ceil().clamp(1.0, MAX_SIDE) as u16;
    let (width, height) = (extent(width), extent(height));
    let transform =
        Affine::scale(f64::from(scale * user_unit(page))) * page.initial_transform(true).to_kurbo();
    let image_failed = Arc::new(AtomicBool::new(false));
    let warning_image_failed = Arc::clone(&image_failed);
    let settings = InterpreterSettings {
        render_content: RenderContent::PAGE,
        warning_sink: Arc::new(move |warning| {
            if matches!(warning, InterpreterWarning::ImageDecodeFailure) {
                warning_image_failed.store(true, Ordering::Relaxed);
            }
        }),
        font_resolver: Arc::clone(fonts),
        ..Default::default()
    };

    measure(page, width, height, transform, &settings);
    image_failed.store(false, Ordering::Relaxed);

    let mut context = RenderContext::new(width, height);
    hayro::render_into(
        page,
        &RenderCache::new(),
        &settings,
        &RenderSettings::default(),
        &mut context,
        transform,
    );
    context.flush();
    let mut pixmap = Pixmap::new(width, height);
    context.render_with(
        &mut pixmap,
        &mut Resources::default(),
        RasterizerSettings {
            target_init: TargetInit::Clear(WHITE),
            ..Default::default()
        },
    );

    let pixels = pixmap.data_as_u8_slice();
    if image_failed.load(Ordering::Relaxed) && pixels.iter().all(|&channel| channel == 255) {
        return Err("Could not decode page images.".into());
    }
    Ok(egui::ColorImage::from_rgba_premultiplied(
        [usize::from(width), usize::from(height)],
        pixels,
    ))
}

/// The size of a unit of the page in points, which the renderer leaves out.
fn user_unit(page: &Page<'_>) -> f32 {
    page.raw()
        .get::<f32>(USER_UNIT)
        .filter(|unit| (1.0..=MAX_USER_UNIT).contains(unit))
        .unwrap_or(1.0)
}
