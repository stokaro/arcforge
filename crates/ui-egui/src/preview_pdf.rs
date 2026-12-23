use super::appearance::ContrastScroll as _;

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

use arcforge_core::{BuildVariant, EditionFeature};
use hayro::hayro_interpret::{InterpreterSettings, InterpreterWarning};
use hayro::hayro_syntax::page::{MAX_PREVIEW_PAGE_COUNT, Page};
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{RenderCache, RenderSettings};

const MAX_SIDE: f32 = 1600.0;
const OPEN_TIME_LIMIT: Duration = Duration::from_secs(3);
const PAGE_TIME_LIMIT: Duration = Duration::from_secs(15);

const CACHED_PAGES: usize = 6;
static RENDERER_BUSY: AtomicBool = AtomicBool::new(false);

pub(super) fn recognizes(bytes: &[u8]) -> bool {
    bytes.starts_with(b"%PDF-")
}

struct DocumentLayout {
    pages: usize,
    first_page_aspect: f32,
}

impl DocumentLayout {
    fn new(pdf: &Pdf) -> Self {
        let (width, height) = pdf.pages()[0].render_dimensions();
        let aspect = height / width;
        Self {
            pages: pdf.pages().len(),
            first_page_aspect: if aspect.is_finite() && aspect > 0.0 {
                aspect.clamp(0.125, 8.0)
            } else {
                1.0
            },
        }
    }
}

enum Reply {
    Document(Result<DocumentLayout, String>),
    Page(usize, Result<egui::ColorImage, String>),
}

struct RendererSlot;

impl Drop for RendererSlot {
    fn drop(&mut self) {
        RENDERER_BUSY.store(false, Ordering::Release);
    }
}

/// One worker owns the parsed PDF. An uninterruptible parser/decoder call
/// cannot hold up the archive worker or spawn an unbounded queue of renderers.
pub(super) struct PdfPreview {
    requests: SyncSender<usize>,
    replies: Receiver<Reply>,
    cancel: Arc<AtomicBool>,
    layout: Option<Result<DocumentLayout, String>>,
    pending: bool,
    window_scroll_offset: f32,
    pages: VecDeque<(usize, Result<egui::TextureHandle, String>)>,
}

impl PdfPreview {
    pub fn start(bytes: Arc<Vec<u8>>, ctx: &egui::Context) -> Result<Option<Self>, String> {
        if RENDERER_BUSY.swap(true, Ordering::Acquire) {
            return Ok(None);
        }
        let slot = RendererSlot;
        let (requests, incoming) = mpsc::sync_channel(1);
        let (outgoing, replies) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let render_cancel = Arc::clone(&cancel);
        let owner = super::preview_owner(ctx);
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("arcforge-pdf-preview".into())
            .spawn(move || {
                let _slot = slot;
                let send = |reply| {
                    let delivered = outgoing.send(reply).is_ok();
                    ctx.request_repaint_of(owner);
                    ctx.request_repaint_of(super::preview_window_id(owner));
                    delivered
                };
                match load_pdf(bytes) {
                    Ok(pdf) if !render_cancel.load(Ordering::Relaxed) => {
                        if !send(Reply::Document(Ok(DocumentLayout::new(&pdf)))) {
                            return;
                        }
                        while let Ok(index) = incoming.recv() {
                            if render_cancel.load(Ordering::Relaxed) {
                                break;
                            }
                            let page = pdf.pages().get(index);
                            let result = page
                                .ok_or_else(|| "This PDF page is unavailable.".to_owned())
                                .and_then(|page| render_with_deadline(page, &render_cancel));
                            if !send(Reply::Page(index, result)) {
                                break;
                            }
                        }
                    }
                    Err(error) => {
                        send(Reply::Document(Err(error)));
                    }
                    _ => {}
                }
            })
            .map_err(|_| "Could not start the PDF preview.".to_owned())?;
        Ok(Some(Self {
            requests,
            replies,
            cancel,
            layout: None,
            pending: false,
            window_scroll_offset: 0.0,
            pages: VecDeque::new(),
        }))
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        id: impl egui::AsIdSalt,
        pane_scroller: Option<bool>,
        window: bool,
    ) {
        while let Ok(reply) = self.replies.try_recv() {
            match reply {
                Reply::Document(result) => self.layout = Some(result),
                Reply::Page(index, result) => {
                    self.pending = false;
                    if self.pages.len() == CACHED_PAGES {
                        self.pages.pop_front();
                    }
                    self.pages.push_back((
                        index,
                        result.map(|pixels| {
                            ui.ctx().load_texture(
                                format!("pdf-preview-page-{index}"),
                                pixels,
                                egui::TextureOptions::LINEAR,
                            )
                        }),
                    ));
                }
            }
        }
        let layout = match &self.layout {
            Some(Ok(layout)) => layout,
            Some(Err(error)) => {
                ui.colored_label(ui.visuals().warn_fg_color, error);
                return;
            }
            None => {
                loading(ui);
                return;
            }
        };
        let count = layout.pages;
        let aspect = layout.first_page_aspect;
        let height = ui.available_height().max(48.0);
        ui.scope(|ui| {
            let content_style = if let Some(always_visible) = pane_scroller {
                Some(super::side_pane::macos_pane_scroll_style(
                    ui,
                    always_visible,
                ))
            } else {
                ui.spacing_mut().scroll = egui::style::ScrollStyle {
                    kinetic: ui.spacing().scroll.kinetic,
                    ..egui::style::ScrollStyle::solid()
                };
                None
            };
            let fit_width = (ui.available_width() - ui.spacing().scroll.allocated_width()).max(1.0);
            let image_height = (fit_width * aspect).clamp(48.0, MAX_SIDE);
            let label_height = if count > 1 {
                ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y
            } else {
                0.0
            };
            let page_height = image_height + label_height;
            let mut scroll = egui::ScrollArea::vertical()
                .id_salt(id)
                .auto_shrink([false, false])
                .max_height(height);
            if window {
                // Match the row pitch of show_rows, including the space between pages.
                let pitch = page_height + ui.spacing().item_spacing.y;
                if let Some(offset) = self.page_key_offset(ui, pitch, count) {
                    scroll = scroll.vertical_scroll_offset(offset);
                }
            }
            let output = scroll.show_rows_contrasted(ui, page_height, count, |ui, range| {
                if let Some(style) = content_style {
                    ui.set_style(style);
                }
                let font = egui::TextStyle::Body.resolve(ui.style());
                for index in range {
                    let (row, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), page_height),
                        egui::Sense::hover(),
                    );
                    if !ui.is_rect_visible(row) {
                        continue;
                    }
                    if count > 1 {
                        ui.painter().text(
                            egui::pos2(row.center().x, row.top()),
                            egui::Align2::CENTER_TOP,
                            format!("Page {} of {count}", index + 1),
                            font.clone(),
                            ui.visuals().weak_text_color(),
                        );
                    }
                    let image_rect =
                        egui::Rect::from_min_max(row.min + egui::vec2(0.0, label_height), row.max);
                    let found = self.pages.iter().position(|(page, _)| *page == index);
                    let cached = found.and_then(|position| self.pages.remove(position));
                    match cached.as_ref().map(|(_, result)| result) {
                        Some(Ok(texture)) => {
                            let extent = texture.resolution_vec2();
                            let scale =
                                (image_rect.width() / extent.x).min(image_rect.height() / extent.y);
                            let rect =
                                egui::Rect::from_center_size(image_rect.center(), extent * scale);
                            egui::Image::new((texture.id(), rect.size())).paint_at(ui, rect);
                        }
                        Some(Err(error)) => {
                            let visible = image_rect.intersect(ui.clip_rect());
                            if visible.is_positive() {
                                let color = ui.visuals().warn_fg_color;
                                let galley = ui.painter().layout(
                                    error.clone(),
                                    font.clone(),
                                    color,
                                    (visible.width() - 12.0).max(1.0),
                                );
                                ui.painter().galley(
                                    visible.center() - galley.size() * 0.5,
                                    galley,
                                    color,
                                );
                            }
                        }
                        None => {
                            let mut status = "Loading page…";
                            if !self.pending {
                                match self.requests.try_send(index) {
                                    Ok(()) => self.pending = true,
                                    Err(mpsc::TrySendError::Disconnected(_)) => {
                                        status = "The PDF renderer stopped.";
                                    }
                                    Err(mpsc::TrySendError::Full(_)) => {}
                                }
                            }
                            ui.painter().text(
                                image_rect.intersect(ui.clip_rect()).center(),
                                egui::Align2::CENTER_CENTER,
                                status,
                                font.clone(),
                                ui.visuals().weak_text_color(),
                            );
                        }
                    }
                    if let Some(page) = cached {
                        self.pages.push_back(page);
                    }
                }
            });
            if window {
                self.window_scroll_offset = output.state.clamped_offset().y;
            }
        });
    }

    fn page_key_offset(&self, ui: &egui::Ui, pitch: f32, count: usize) -> Option<f32> {
        // Allow subpixel roundoff when the viewport is aligned with a page.
        let page = ((self.window_scroll_offset + 0.25) / pitch) as usize;
        let pressed =
            |key| ui.input_mut(|input| super::keys::consume(input, egui::Modifiers::NONE, key));
        let target = if pressed(egui::Key::PageDown) {
            (page + 1).min(count)
        } else if pressed(egui::Key::PageUp) {
            page.saturating_sub(1)
        } else {
            return None;
        };
        Some(target as f32 * pitch)
    }
}

impl Drop for PdfPreview {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub(super) fn loading(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.weak("Loading PDF…");
    });
}

fn load_pdf(bytes: Arc<Vec<u8>>) -> Result<Pdf, String> {
    let started = Instant::now();
    let pdf = catch_unwind(AssertUnwindSafe(|| Pdf::new(bytes)))
        .map_err(|_| "The PDF could not be read.")?
        .map_err(|error| match error {
            LoadPdfError::Decryption(_)
                if !BuildVariant::CURRENT.has(EditionFeature::Passwords) =>
            {
                "This edition of ArcForge does not open encrypted PDF files."
            }
            LoadPdfError::Decryption(_) => "This PDF requires a password.",
            LoadPdfError::Invalid => "The PDF could not be read.",
        })?;
    if started.elapsed() >= OPEN_TIME_LIMIT {
        return Err("Opening the PDF exceeded its time limit.".into());
    }
    if pdf.pages().len() > MAX_PREVIEW_PAGE_COUNT {
        return Err("This PDF has too many pages to preview.".into());
    }
    if pdf.pages().is_empty() {
        return Err("The PDF has no pages.".into());
    }
    Ok(pdf)
}

fn render_with_deadline(page: &Page<'_>, cancel: &AtomicBool) -> Result<egui::ColorImage, String> {
    let started = Instant::now();
    let stop = Arc::new(AtomicBool::new(false));
    std::thread::scope(|scope| {
        let (finished, watch) = mpsc::channel::<()>();
        let stop_rendering = Arc::clone(&stop);
        let _watchdog = std::thread::Builder::new()
            .name("arcforge-pdf-deadline".into())
            .spawn_scoped(scope, move || {
                while !cancel.load(Ordering::Relaxed) && started.elapsed() < PAGE_TIME_LIMIT {
                    match watch.recv_timeout(Duration::from_millis(12)) {
                        Err(RecvTimeoutError::Timeout) => continue,
                        _ => return,
                    }
                }
                stop_rendering.store(true, Ordering::Relaxed);
            })
            .map_err(|_| "Could not start the PDF preview.".to_owned())?;
        let limit_hit = Arc::new(AtomicBool::new(false));
        let result = catch_unwind(AssertUnwindSafe(|| {
            render_page(page, Arc::clone(&stop), Arc::clone(&limit_hit))
        }));
        drop(finished);
        if cancel.load(Ordering::Relaxed) {
            return Err("PDF preview canceled.".into());
        }
        if started.elapsed() >= PAGE_TIME_LIMIT {
            return Err("This PDF page took too long to render.".into());
        }
        if limit_hit.load(Ordering::Relaxed) {
            return Err("PDF page exceeded its rendering limits.".into());
        }
        result.unwrap_or_else(|_| Err("The PDF page could not be rendered.".into()))
    })
}

fn render_page(
    page: &Page<'_>,
    stop: Arc<AtomicBool>,
    limit_hit: Arc<AtomicBool>,
) -> Result<egui::ColorImage, String> {
    let (width, height) = page.render_dimensions();
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return Err("The PDF has invalid page dimensions.".into());
    }

    let scale = (MAX_SIDE / width.max(height)).min(2.0);
    let extent = |points: f32| (points * scale).ceil().clamp(1.0, MAX_SIDE) as u16;
    let (width, height) = (extent(width), extent(height));
    let image_failed = Arc::new(AtomicBool::new(false));
    let warning_image_failed = Arc::clone(&image_failed);
    let image = hayro::render(
        page,
        &RenderCache::new(),
        &InterpreterSettings {
            render_annotations: false,
            preview: true,
            cancelled: Some(stop),
            jbig2_work: 1 << 26,
            warning_sink: Arc::new(move |warning| match warning {
                InterpreterWarning::ContentTruncated => {
                    limit_hit.store(true, Ordering::Relaxed);
                }
                InterpreterWarning::ImageDecodeFailure => {
                    warning_image_failed.store(true, Ordering::Relaxed);
                }
                _ => {}
            }),
            ..Default::default()
        },
        &RenderSettings {
            x_scale: scale,
            y_scale: scale,
            width: Some(width),
            height: Some(height),
            bg_color: WHITE,
            max_coverage: Some(16 << 20),
            ..Default::default()
        },
    );
    let pixels = image.data_as_u8_slice();
    if image_failed.load(Ordering::Relaxed) && pixels.iter().all(|&channel| channel == 255) {
        return Err("Could not decode page images.".into());
    }
    Ok(egui::ColorImage::from_rgba_premultiplied(
        [usize::from(width), usize::from(height)],
        pixels,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    #[ignore = "run with scripts/probe_macos_pdf_ranges.py and its synthetic ZIP"]
    fn measure_builtin_pdf_acquisition() {
        use arcforge_core::archive::{
            ArchiveLimits, CancellationToken, FilenamePolicy, open_archive, preview_entry_payload,
        };

        let path = std::env::var_os("ARCFORGE_PDF_RESEARCH_ARCHIVE")
            .expect("the generated Stored ZIP with Pages.pdf");
        let include_scan = std::env::var_os("ARCFORGE_PDF_RESEARCH_SCAN").is_some();
        let mut phases = Vec::new();
        let phase = |name, start: Instant| serde_json::json!({"phase": name, "milliseconds": start.elapsed().as_secs_f64() * 1000.0});

        let archive_cancel = CancellationToken::new();
        let started = Instant::now();
        let snapshot = open_archive(
            std::path::Path::new(&path),
            &FilenamePolicy::default(),
            &ArchiveLimits::user_started(),
            &archive_cancel,
        )
        .expect("open the ZIP fixture");
        phases.push(phase("archive_open", started));
        let entry = snapshot.entry(0).expect("Pages.pdf fixture entry");
        assert_eq!(snapshot.entries.len(), 1);
        assert_eq!(entry.name.display, "Pages.pdf");
        let fixture_bytes = entry
            .recorded_size()
            .filter(|bytes| [100_664_395, 100_664_619].contains(bytes))
            .expect("one of the generated PDF layouts");
        assert_eq!(entry.recorded_packed_size(), Some(fixture_bytes));
        let load = super::super::jobs::PreviewLoad::OnDemand;
        assert!(
            !load.permits(entry),
            "the fixture is above the current whole-entry limit"
        );

        // Exercise the existing whole-payload path in this research run.
        // The size override applies only to the generated benchmark fixture.
        let limits = ArchiveLimits {
            max_preview_bytes: fixture_bytes,
            max_preview_compressed_bytes: fixture_bytes,
            ..load.limits()
        };
        let started = Instant::now();
        let payload = preview_entry_payload(&snapshot, entry.id, &limits, &archive_cancel)
            .expect("read the complete Stored entry");
        phases.push(phase("acquire", started));
        assert!(payload.crc32_verified);
        assert_eq!(payload.bytes.len() as u64, fixture_bytes);

        let started = Instant::now();
        let pdf = load_pdf(payload.bytes).expect("parse the verified PDF payload");
        phases.push(phase("open", started));
        assert_eq!(pdf.pages().len(), 3);
        let cancel = AtomicBool::new(false);
        for (name, index, color) in [
            ("first", 0, egui::Color32::RED),
            ("last", 2, egui::Color32::BLUE),
            ("first_again", 0, egui::Color32::RED),
        ] {
            let started = Instant::now();
            let raster = render_with_deadline(&pdf.pages()[index], &cancel)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            phases.push(phase(name, started));
            assert_eq!(raster.resolution(), [1024, 1024]);
            assert_eq!(raster.pixels()[512 * 1024 + 512], color);
        }
        if include_scan {
            let started = Instant::now();
            let scan = render_with_deadline(&pdf.pages()[1], &cancel);
            let mut sample = phase("scan", started);
            match scan {
                Ok(raster) => {
                    assert_eq!(raster.resolution(), [1024, 1024]);
                    let mut matching = 0;
                    for row in (64..1024).step_by(128) {
                        for column in (64..1024).step_by(128) {
                            let pixel = raster.pixels()[row * 1024 + column];
                            if pixel.g() > 170 && pixel.r() < 80 && pixel.b() < 80 {
                                matching += 1;
                            }
                        }
                    }
                    assert!(matching > 0, "the rendered page must contain the scan");
                    sample["green_samples"] = matching.into();
                    sample["scan_samples"] = 64.into();
                    sample["outcome"] = if matching == 64 {
                        "rendered".into()
                    } else {
                        "partial".into()
                    };
                }
                Err(error) => {
                    sample["outcome"] = "error".into();
                    sample["error"] = error.into();
                }
            }
            phases.push(sample);
        }
        println!(
            "ARCFORGE_PDF_RESEARCH {}",
            serde_json::json!({
                "member_bytes": fixture_bytes,
                "whole_entry_limit": load.byte_limit(),
                "crc_verified": true,
                "raster_side": 1024,
                "phases": phases,
            })
        );
    }

    fn four_page_pdf() -> Arc<Vec<u8>> {
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Count 4 /Kids [3 0 R 5 0 R 7 0 R 9 0 R] >>".to_owned(),
        ];
        for (index, color) in ["1 0 0", "0 1 0", "0 0 1", "1 0 1"].into_iter().enumerate() {
            let contents = 4 + 2 * index;
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 60] /Contents {contents} 0 R >>"
            ));
            let drawing = format!("{color} rg 0 0 40 60 re f\n");
            objects.push(format!(
                "<< /Length {} >>\nstream\n{drawing}endstream",
                drawing.len()
            ));
        }
        pdf_with_objects(&objects)
    }

    fn pdf_with_objects(objects: &[impl AsRef<[u8]>]) -> Arc<Vec<u8>> {
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let count = objects.len() + 1;
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            writeln!(pdf, "{} 0 obj", index + 1).unwrap();
            pdf.extend_from_slice(object.as_ref());
            pdf.extend_from_slice(b"\nendobj\n");
        }
        let xref = pdf.len();
        write!(pdf, "xref\n0 {count}\n0000000000 65535 f \n").unwrap();
        for offset in offsets {
            writeln!(pdf, "{offset:010} 00000 n ").unwrap();
        }
        write!(
            pdf,
            "trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
        )
        .unwrap();
        Arc::new(pdf)
    }

    fn pdf_with_jpeg_scan(width: u32, height: u32, jpeg: &[u8]) -> Arc<Vec<u8>> {
        let drawing = "q 100 0 0 100 0 0 cm /Scan Do Q\n";
        let mut scan = format!(
            "<< /Type /XObject /Subtype /Image /ColorSpace /DeviceGray /Width {width} /Height {height} /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            jpeg.len()
        )
        .into_bytes();
        scan.extend_from_slice(jpeg);
        scan.extend_from_slice(b"\nendstream");
        let contents = format!(
            "<< /Length {} >>\nstream\n{drawing}endstream",
            drawing.len()
        );
        pdf_with_objects(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".as_slice(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /XObject << /Scan 5 0 R >> >> >>",
            contents.as_bytes(),
            &scan,
        ])
    }

    #[test]
    fn a_pdf_page_with_a_large_jpeg_scan_renders_visible_pixels() {
        for (width, height) in [(640_u32, 480_u32), (4608, 4096)] {
            let mut pixels = vec![255; (width * height) as usize];
            for row in pixels.chunks_exact_mut(width as usize) {
                row[..width as usize / 2].fill(32);
            }
            let mut jpeg = Vec::new();
            image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
                .encode(&pixels, width, height, image::ExtendedColorType::L8)
                .unwrap();
            let pdf = load_pdf(pdf_with_jpeg_scan(width, height, &jpeg)).unwrap();
            let raster = render_with_deadline(&pdf.pages()[0], &AtomicBool::new(false)).unwrap();
            assert_eq!(raster.resolution(), [200, 200]);
            assert!(raster.pixels()[100 * 200 + 50].r() < 64);
            assert!(raster.pixels()[100 * 200 + 150].r() > 240);
        }
    }

    #[test]
    fn a_blank_render_after_a_scan_decode_failure_reports_the_image_error() {
        let pdf = load_pdf(pdf_with_jpeg_scan(4608, 4096, b"invalid jpeg")).unwrap();
        let error = render_with_deadline(&pdf.pages()[0], &AtomicBool::new(false)).unwrap_err();
        assert_eq!(error, "Could not decode page images.");
    }

    #[test]
    fn rasterizes_each_page_and_rejects_bad_input() {
        let cancel = AtomicBool::new(false);
        let bytes = four_page_pdf();
        assert!(recognizes(&bytes));
        assert!(!recognizes(b"<p>The %PDF- header is absent.</p>"));
        let pdf = load_pdf(bytes).expect("PDF fixture parses");
        assert_eq!(pdf.pages().len(), 4);
        for (index, color) in [
            egui::Color32::RED,
            egui::Color32::GREEN,
            egui::Color32::BLUE,
            egui::Color32::from_rgb(255, 0, 255),
        ]
        .into_iter()
        .enumerate()
        {
            let raster =
                render_with_deadline(&pdf.pages()[index], &cancel).expect("page fits the limits");
            assert_eq!(raster.resolution(), [80, 120]);
            assert_eq!(raster.pixels()[4000], color);
        }
        assert!(load_pdf(Arc::new(b"%PDF-1.4\ninvalid".to_vec())).is_err());
    }

    #[test]
    fn the_pdf_viewport_supports_keyboard_navigation_and_scrolling() {
        let context = egui::Context::default();
        let mut pdf = PdfPreview::start(four_page_pdf(), &context)
            .expect("start the test renderer")
            .expect("renderer slot available");
        let mut frame = 0;
        let mut render = |pdf: &mut PdfPreview, events| {
            frame += 1;
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320.0, 300.0),
                    )),
                    time: Some(f64::from(frame) * 0.02),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default()
                        .show(ui, |ui| pdf.show(ui, "test-pdf", None, true));
                },
            );
            output.textures_delta.clear();
            output
        };
        let on_screen = |frame: &egui::FullOutput, label: &str| {
            super::super::tests::painted_text_rect(frame, label)
                .is_some_and(|(text, clip)| clip.contains(text.center()))
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let frame = render(&mut pdf, vec![]);
            if on_screen(&frame, "Page 1 of 4")
                && pdf
                    .pages
                    .iter()
                    .any(|(index, result)| *index == 0 && result.is_ok())
            {
                assert!(!on_screen(&frame, "Page 4 of 4"));
                break;
            }
            assert!(Instant::now() < deadline, "first PDF page never settled");
            std::thread::sleep(Duration::from_millis(5));
        }
        let press = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let next = render(&mut pdf, vec![press(egui::Key::PageDown)]);
        assert!(
            on_screen(&next, "Page 2 of 4"),
            "Page Down did not advance to the second page"
        );
        let previous = render(&mut pdf, vec![press(egui::Key::PageUp)]);
        assert!(
            on_screen(&previous, "Page 1 of 4"),
            "Page Up did not return to the first page"
        );

        let wheel = |delta, phase| egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, delta),
            phase,
            source: egui::MouseWheelSource::Trackpad,
            modifiers: egui::Modifiers::NONE,
        };
        render(
            &mut pdf,
            vec![
                egui::Event::PointerMoved(egui::pos2(150.0, 120.0)),
                wheel(0.0, egui::TouchPhase::Start),
                wheel(-1500.0, egui::TouchPhase::Move),
            ],
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let frame = render(&mut pdf, vec![]);
            if pdf
                .pages
                .iter()
                .any(|(index, result)| *index == 3 && result.is_ok())
            {
                assert!(!on_screen(&frame, "Page 1 of 4"));
                break;
            }
            assert!(
                Instant::now() < deadline,
                "scroll did not reveal the fourth page"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
