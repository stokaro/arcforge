//! Previews of PDF files. A worker thread draws the pages with `uturis-pdf`,
//! which ArcForge shares with other programs. This file has the view, ArcForge's
//! limits and its texts.

use super::appearance::ContrastScroll as _;

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};

use arcforge_core::{BuildVariant, EditionFeature};
use uturis_base::{Error, Gap, LimitKind, Limits, Stop};
use uturis_pdf::{DRAW_TIME, Fonts, OPEN_TIME, PdfFile, Request};

/// The most pages of a PDF with a preview, here and in Quick Look.
pub(super) const MAX_PAGES: usize = 10_000;
const MAX_SIDE: u16 = 1600;
/// The most pixels for each point of a page.
const MAX_SCALE: f32 = 2.0;
const CACHED_PAGES: usize = 6;
static RENDERER_BUSY: AtomicBool = AtomicBool::new(false);

pub(super) fn recognizes(bytes: &[u8]) -> bool {
    bytes.starts_with(b"%PDF-")
}

struct DocumentLayout {
    pages: usize,
    first_page_aspect: f32,
    /// Why pages can be missing, if the PDF does not say how many it has.
    note: Option<&'static str>,
}

impl DocumentLayout {
    fn new(document: &PdfFile) -> Self {
        let size = (0..document.pages()).find_map(|page| document.page_size(page).ok());
        let aspect = size.map_or(1.0, |size| size.height / size.width);
        Self {
            pages: document.pages() as usize,
            first_page_aspect: if aspect.is_finite() && aspect > 0.0 {
                aspect.clamp(0.125, 8.0)
            } else {
                1.0
            },
            note: document.pages_gap().map(|gap| match gap {
                Gap::EndMissing => "The PDF ends too early, so pages can be missing.",
                Gap::Damaged => "The PDF is damaged, so pages can be missing.",
            }),
        }
    }
}

fn open(bytes: Arc<Vec<u8>>, fonts: &Fonts, stop: &Stop) -> Result<PdfFile, String> {
    let mut limits = Limits::default();
    // The archive worker has read the bytes within a limit of its own.
    limits.input_bytes = u64::MAX;
    limits.frames = MAX_PAGES as u32;
    let stop = stop.clone().with_time_limit(OPEN_TIME);
    PdfFile::from_bytes(bytes, &limits, fonts, &stop).map_err(|error| open_message(&error).into())
}

fn open_message(error: &Error) -> &'static str {
    match error {
        Error::Stopped => "PDF preview canceled.",
        Error::OutOfTime => "Opening the PDF exceeded its time limit.",
        Error::Limit {
            kind: LimitKind::Frames,
            ..
        } => "This PDF has too many pages to preview.",
        Error::Limit { .. } => "This PDF exceeds the limits of the preview.",
        Error::PasswordNeeded if !BuildVariant::CURRENT.has(EditionFeature::Passwords) => {
            "ArcForge Unpacker can’t preview encrypted PDFs."
        }
        Error::PasswordNeeded => "This PDF requires a password.",
        // The crate has the same kind if it cannot start its thread.
        Error::NotSupported { what } if !what.contains("encryption") => {
            "Could not start the PDF preview."
        }
        Error::NotSupported { .. } if !BuildVariant::CURRENT.has(EditionFeature::Passwords) => {
            "ArcForge Unpacker can’t preview encrypted PDFs."
        }
        Error::NotSupported { .. } => "The preview does not know the encryption of this PDF.",
        Error::NoSuchPage { .. } => "The PDF has no pages.",
        Error::EndMissing => "The PDF ends too early, and none of its pages can be read.",
        _ => "The PDF could not be read.",
    }
}

/// A page as pixels, and what a person should know about it.
#[derive(Debug)]
struct Drawn {
    image: egui::ColorImage,
    note: Option<String>,
}

fn draw(document: &mut PdfFile, index: usize, stop: &Stop) -> Result<Drawn, String> {
    let request = Request::within(index as u32, u32::from(MAX_SIDE)).with_scale(MAX_SCALE);
    let stop = stop.clone().with_time_limit(DRAW_TIME);
    match document.draw(&request, &stop) {
        Ok(picture) => Ok(Drawn {
            image: super::preview_image::color_image(&picture),
            note: super::not_shown::note(&picture.not_shown),
        }),
        Err(error) => Err(match error {
            Error::Stopped => "PDF preview canceled.",
            Error::OutOfTime => "This PDF page took too long to render.",
            Error::Limit { .. } => "PDF page exceeded its rendering limits.",
            Error::EndMissing => "This page is missing, because the PDF ends too early.",
            // Also if the renderer fails at something in a good page.
            Error::Damaged { .. } => {
                "This page cannot be shown. It is damaged, or the preview cannot draw it."
            }
            _ => "The PDF page could not be rendered.",
        }
        .into()),
    }
}

enum Reply {
    Document(Result<DocumentLayout, String>),
    Page(usize, Result<Drawn, String>),
}

struct Page {
    texture: egui::TextureHandle,
    note: Option<String>,
}

struct RendererSlot;

impl Drop for RendererSlot {
    fn drop(&mut self) {
        RENDERER_BUSY.store(false, Ordering::Release);
    }
}

/// The pages of a PDF in a native capture.
#[cfg(feature = "native-capture")]
pub(super) struct CapturedPages {
    /// The number of pages of the file.
    pub count: usize,
    /// For each page that was on the screen: nothing if it is drawn, or the
    /// reason in its place.
    pub reasons: Vec<Option<String>>,
}

/// One worker owns the parsed PDF. An uninterruptible parser/decoder call
/// cannot hold up the archive worker or spawn an unbounded queue of renderers.
pub(super) struct PdfPreview {
    requests: SyncSender<usize>,
    replies: Receiver<Reply>,
    stop: Stop,
    layout: Option<Result<DocumentLayout, String>>,
    pending: bool,
    window_scroll_offset: f32,
    pages: VecDeque<(usize, Result<Page, String>)>,
}

impl PdfPreview {
    pub fn start(bytes: Arc<Vec<u8>>, ctx: &egui::Context) -> Result<Option<Self>, String> {
        if RENDERER_BUSY.swap(true, Ordering::Acquire) {
            return Ok(None);
        }
        let slot = RendererSlot;
        let (requests, incoming) = mpsc::sync_channel(1);
        let (outgoing, replies) = mpsc::sync_channel(1);
        let stop = Stop::new();
        let render_stop = stop.clone();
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
                match open(bytes, &Fonts::installed(), &render_stop) {
                    Ok(mut document) if !render_stop.is_stopped() => {
                        if !send(Reply::Document(Ok(DocumentLayout::new(&document)))) {
                            return;
                        }
                        while let Ok(index) = incoming.recv() {
                            if render_stop.is_stopped() {
                                break;
                            }
                            let result = draw(&mut document, index, &render_stop);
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
            stop,
            layout: None,
            pending: false,
            window_scroll_offset: 0.0,
            pages: VecDeque::new(),
        }))
    }

    #[cfg(target_os = "macos")]
    pub fn failed_to_open(&self) -> bool {
        matches!(self.layout, Some(Err(_)))
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        id: impl egui::AsIdSalt,
        pane_scroller: Option<bool>,
        window: bool,
    ) {
        loop {
            let reply = match self.replies.try_recv() {
                Ok(reply) => reply,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    // The renderer owed an answer when a defect ended it.
                    if self.layout.is_none() || self.pending {
                        self.pending = false;
                        self.layout = Some(Err(super::queue::LOST.into()));
                    }
                    break;
                }
            };
            match reply {
                Reply::Document(result) => self.layout = Some(result),
                Reply::Page(index, result) => {
                    self.pending = false;
                    if self.pages.len() == CACHED_PAGES {
                        self.pages.pop_front();
                    }
                    self.pages.push_back((
                        index,
                        result.map(|drawn| Page {
                            texture: ui.ctx().load_texture(
                                format!("pdf-preview-page-{index}"),
                                drawn.image,
                                egui::TextureOptions::LINEAR,
                            ),
                            note: drawn.note,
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
        if let Some(note) = layout.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        }
        // A single page has no number, and a line above it only for a note.
        let has_line = count > 1
            || self
                .pages
                .iter()
                .any(|(_, page)| page.as_ref().is_ok_and(|page| page.note.is_some()));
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
            let image_height = (fit_width * aspect).clamp(48.0, f32::from(MAX_SIDE));
            let label_height = if has_line {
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
                    let (row, page_response) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), page_height),
                        egui::Sense::hover(),
                    );
                    if !ui.is_rect_visible(row) {
                        continue;
                    }
                    let image_rect =
                        egui::Rect::from_min_max(row.min + egui::vec2(0.0, label_height), row.max);
                    let found = self.pages.iter().position(|(page, _)| *page == index);
                    let cached = found.and_then(|position| self.pages.remove(position));
                    let number = (count > 1).then(|| format!("Page {} of {count}", index + 1));
                    let note = cached
                        .as_ref()
                        .and_then(|(_, page)| page.as_ref().ok()?.note.as_deref());
                    let mut status = "Loading page…";
                    if cached.is_none() && !self.pending {
                        match self.requests.try_send(index) {
                            Ok(()) => self.pending = true,
                            Err(mpsc::TrySendError::Disconnected(_)) => {
                                status = "The PDF renderer stopped.";
                            }
                            Err(mpsc::TrySendError::Full(_)) => {}
                        }
                    }
                    #[cfg(not(target_os = "macos"))]
                    let _ = page_response;
                    // The page and its error are painted directly. Give the
                    // Mac reader a single label with the same page number.
                    // A partial page already has a label in page_note.
                    #[cfg(target_os = "macos")]
                    if note.is_none() {
                        page_response.widget_info(|| {
                            let name = number.as_deref().unwrap_or("PDF page");
                            let label = match cached.as_ref().map(|(_, result)| result) {
                                Some(Ok(_)) => name.to_owned(),
                                Some(Err(error)) => format!("{name} · {error}"),
                                None => format!("{name} · {status}"),
                            };
                            egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), label)
                        });
                    }
                    if let Some(note) = note {
                        page_note(ui, row, number.as_deref(), note);
                    } else if let Some(number) = number {
                        ui.painter().text(
                            egui::pos2(row.center().x, row.top()),
                            egui::Align2::CENTER_TOP,
                            number,
                            font.clone(),
                            ui.visuals().weak_text_color(),
                        );
                    }
                    match cached.as_ref().map(|(_, result)| result) {
                        Some(Ok(Page { texture, .. })) => {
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

    /// What the pages show, or `None` while one of them is loading.
    #[cfg(feature = "native-capture")]
    pub fn capture_pages(&self) -> Result<Option<CapturedPages>, String> {
        let count = match &self.layout {
            Some(Ok(layout)) => layout.pages,
            Some(Err(error)) => return Err(error.clone()),
            None => return Ok(None),
        };
        // Showing the pages asks for the next one as soon as one is there.
        if self.pending || self.pages.is_empty() {
            return Ok(None);
        }
        let mut pages: Vec<_> = self
            .pages
            .iter()
            .map(|(index, page)| (*index, page.as_ref().err().cloned()))
            .collect();
        pages.sort_unstable_by_key(|(index, _)| *index);
        let reasons = pages.into_iter().map(|(_, reason)| reason).collect();
        Ok(Some(CapturedPages { count, reasons }))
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
        self.stop.stop();
    }
}

/// The line above a page of which something is missing. A text that is too long
/// for the line ends in dots, and the pointer over it shows all of it.
fn page_note(ui: &mut egui::Ui, row: egui::Rect, number: Option<&str>, note: &str) {
    let text = match number {
        Some(number) => format!("{number} · {note}"),
        None => note.to_owned(),
    };
    let text = egui::RichText::new(text).color(ui.visuals().warn_fg_color);
    let height = ui.text_style_height(&egui::TextStyle::Body);
    let line = egui::Rect::from_min_size(row.min, egui::vec2(row.width(), height));
    // A child does not move the place of the next page.
    ui.new_child(
        egui::UiBuilder::new()
            .max_rect(line)
            .layout(egui::Layout::top_down(egui::Align::Center)),
    )
    .add(egui::Label::new(text).truncate());
}

pub(super) fn loading(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.weak("Loading PDF…");
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;
    use std::time::{Duration, Instant};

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
        let stop = Stop::new();
        let mut pdf = open(payload.bytes, &Fonts::installed(), &stop)
            .expect("parse the verified PDF payload");
        phases.push(phase("open", started));
        assert_eq!(pdf.pages(), 3);
        for (name, index, color) in [
            ("first", 0, egui::Color32::RED),
            ("last", 2, egui::Color32::BLUE),
            ("first_again", 0, egui::Color32::RED),
        ] {
            let started = Instant::now();
            let raster = draw(&mut pdf, index, &stop)
                .unwrap_or_else(|error| panic!("{name}: {error}"))
                .image;
            phases.push(phase(name, started));
            assert_eq!(raster.resolution(), [1024, 1024]);
            assert_eq!(raster.pixels()[512 * 1024 + 512], color);
        }
        if include_scan {
            let started = Instant::now();
            let scan = draw(&mut pdf, 1, &stop).map(|drawn| drawn.image);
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

    /// Draws the first page of a PDF on a computer without fonts.
    fn first_page(pdf: Arc<Vec<u8>>) -> Result<Drawn, String> {
        let stop = Stop::new();
        draw(&mut open(pdf, &Fonts::none(), &stop)?, 0, &stop)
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

    #[test]
    fn rasterizes_each_page_and_rejects_bad_input() {
        let stop = Stop::new();
        let bytes = four_page_pdf();
        assert!(recognizes(&bytes));
        assert!(!recognizes(b"<p>The %PDF- header is absent.</p>"));
        let mut pdf = open(bytes, &Fonts::none(), &stop).expect("PDF fixture parses");
        assert_eq!(pdf.pages(), 4);
        for (index, color) in [
            egui::Color32::RED,
            egui::Color32::GREEN,
            egui::Color32::BLUE,
            egui::Color32::from_rgb(255, 0, 255),
        ]
        .into_iter()
        .enumerate()
        {
            let page = draw(&mut pdf, index, &stop).expect("page fits the limits");
            assert_eq!(page.image.resolution(), [80, 120]);
            assert_eq!(page.image.pixels()[4000], color);
            assert_eq!(page.note, None);
        }
        let invalid = first_page(Arc::new(b"%PDF-1.4\ninvalid\n%%EOF".to_vec()));
        assert_eq!(invalid.unwrap_err(), "The PDF could not be read.");
        let cut = first_page(Arc::new(b"%PDF-1.4\ninvalid".to_vec()));
        assert_eq!(
            cut.unwrap_err(),
            "The PDF ends too early, and none of its pages can be read."
        );
    }

    fn stream(entries: &str, data: &[u8]) -> Vec<u8> {
        let mut object = format!("<< {entries} /Length {} >>\nstream\n", data.len()).into_bytes();
        object.extend_from_slice(data);
        object.extend_from_slice(b"\nendstream");
        object
    }

    fn deflated(data: &[u8]) -> Vec<u8> {
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    /// One page with these contents, where the objects of `others` start at number 5.
    fn page_with(contents: Vec<u8>, resources: &str, others: &[Vec<u8>]) -> Arc<Vec<u8>> {
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 400] /Contents 4 0 R /Resources << {resources} >> >>"
        );
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            page.into_bytes(),
            contents,
        ];
        objects.extend_from_slice(others);
        pdf_with_objects(&objects)
    }

    #[test]
    fn a_canceled_pdf_ends_early() {
        let ends_with = |pdf: Arc<Vec<u8>>, reasons: &[&str]| {
            let stop = Stop::new();
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    std::thread::sleep(Duration::from_millis(100));
                    stop.stop();
                });
                let started = Instant::now();
                let error = open(pdf, &Fonts::none(), &stop)
                    .and_then(|mut pdf| draw(&mut pdf, 0, &stop))
                    .unwrap_err();
                assert!(reasons.contains(&error.as_str()), "{error}");
                assert!(started.elapsed() < Duration::from_secs(2));
            });
        };

        // Each level of the page tree has the next one twice.
        let mut tree = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Count 9 /Kids 3 0 R >>".to_owned(),
        ];
        for next in 4..60 {
            let node = format!("<< /Type /Pages /Kids {next} 0 R >>");
            tree.push(format!("[{node} {node}]"));
        }
        // A fast computer comes to the limit for pages before the stop.
        ends_with(
            pdf_with_objects(&tree),
            &[
                "PDF preview canceled.",
                "This PDF has too many pages to preview.",
            ],
        );

        // The end of the image could be at each of these places.
        let mut contents = b"BI /W 1 /H 1 /BPC 8 /CS /G ID ".to_vec();
        contents.extend(b"EI \xFF".repeat(2_000_000));
        let contents = stream("/Filter /FlateDecode", &deflated(&contents));
        ends_with(page_with(contents, "", &[]), &["PDF preview canceled."]);
    }

    #[test]
    fn a_pdf_has_at_most_ten_thousand_pages() {
        let with_pages = |count| {
            let kids = "<< /Type /Page /MediaBox [0 0 9 9] >>".repeat(count);
            pdf_with_objects(&[
                "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
                format!("<< /Type /Pages /Count {count} /Kids [{kids}] >>"),
            ])
        };
        let stop = Stop::new();
        let pdf = open(with_pages(10_000), &Fonts::none(), &stop).unwrap();
        assert_eq!(pdf.pages(), 10_000);
        let error = open(with_pages(10_001), &Fonts::none(), &stop).err();
        assert_eq!(
            error.as_deref(),
            Some("This PDF has too many pages to preview.")
        );
    }

    #[test]
    fn a_page_that_asks_for_too_much_says_so() {
        // Each of 26 forms draws the next one twice.
        let forms = |count: usize| {
            (0..count)
                .map(|form| {
                    let next = 6 + form;
                    let entries = format!(
                        "/Type /XObject /Subtype /Form /BBox [0 0 400 400] \
                         /Resources << /XObject << /F {next} 0 R >> >>"
                    );
                    stream(&entries, b"/F Do /F Do 0 0 400 400 re f")
                })
                .chain([stream(
                    "/Type /XObject /Subtype /Form /BBox [0 0 400 400]",
                    b"0 0 400 400 re f",
                )])
                .collect::<Vec<_>>()
        };
        let page = |count| {
            let contents = stream("", b"/F Do");
            first_page(page_with(
                contents,
                "/XObject << /F 5 0 R >>",
                &forms(count),
            ))
        };
        assert!(page(2).is_ok());
        assert_eq!(
            page(26).unwrap_err(),
            "PDF page exceeded its rendering limits."
        );
    }

    /// A page with a stamp and a picture that cannot be decoded, which leave it
    /// white, and one without its object between two good pages.
    fn damaged_pdf() -> Arc<Vec<u8>> {
        let page = |more: &str, contents: u32| {
            format!("<< /Type /Page /MediaBox [0 0 40 60] /Contents {contents} 0 R {more} >>")
                .into_bytes()
        };
        pdf_with_objects(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 3 /Kids [3 0 R 50 0 R 5 0 R] >>".to_vec(),
            page(
                "/Resources << /XObject << /I 7 0 R >> >> /Annots [<< /Type /Annot \
                 /Subtype /Stamp /F 4 /Rect [0 0 40 60] /AP << /N 8 0 R >> >>]",
                4,
            ),
            stream("", b"40 0 0 60 0 0 cm /I Do"),
            page("", 6),
            stream("", b"0 0 1 rg 0 0 40 60 re f"),
            stream(
                "/Type /XObject /Subtype /Image /ColorSpace /DeviceGray /Width 40 /Height 60 \
                 /BitsPerComponent 8 /Filter /DCTDecode",
                b"invalid jpeg",
            ),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 40 60]",
                b"1 0 0 rg 0 0 40 60 re f",
            ),
        ])
    }

    const MISSING: &str = "1 image on this page could not be shown. 1 annotation is not shown.";

    #[test]
    fn a_broken_page_keeps_its_place_and_each_page_says_what_is_missing() {
        let stop = Stop::new();
        let mut pdf = open(damaged_pdf(), &Fonts::none(), &stop).unwrap();
        let layout = DocumentLayout::new(&pdf);
        assert_eq!((layout.pages, layout.note), (3, None));
        assert!((layout.first_page_aspect - 1.5).abs() < 0.01);

        let first = draw(&mut pdf, 0, &stop).unwrap();
        let white = |pixel: &egui::Color32| *pixel == egui::Color32::WHITE;
        assert!(first.image.pixels().iter().all(white));
        assert_eq!(first.note.as_deref(), Some(MISSING));
        assert_eq!(
            draw(&mut pdf, 1, &stop).unwrap_err(),
            "This page cannot be shown. It is damaged, or the preview cannot draw it."
        );
        let last = draw(&mut pdf, 2, &stop).unwrap();
        assert_eq!(last.image.pixels()[0], egui::Color32::BLUE);
        assert_eq!(last.note, None);
    }

    #[test]
    fn an_error_speaks_of_encryption_only_if_the_pdf_is_encrypted() {
        let no_thread = Error::not_supported("a PDF, because no thread could be started");
        assert_eq!(open_message(&no_thread), "Could not start the PDF preview.");
        let unknown = Error::not_supported("this encryption of a PDF");
        assert!(open_message(&unknown).contains("encrypt"));
    }

    #[test]
    fn a_pdf_without_its_end_says_that_pages_can_be_missing() {
        let whole = four_page_pdf();
        // The third page and all behind it are lost, and the list of pages too.
        let end = whole.windows(7).position(|text| text == b"7 0 obj");
        let pdf = Arc::new(whole[..end.unwrap()].to_vec());
        let pdf = open(pdf, &Fonts::none(), &Stop::new()).unwrap();
        assert_eq!(
            DocumentLayout::new(&pdf).note,
            Some("The PDF ends too early, so pages can be missing.")
        );
    }

    #[test]
    fn an_encrypted_pdf_opens_only_without_a_password() {
        const OWNER: &str = "2055c756c72e1ad702608e8196acad447ad32d17cff583235f6dd15fed7dab67";
        let bytes = |hex: &str| {
            (0..hex.len())
                .step_by(2)
                .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
                .collect::<Vec<_>>()
        };
        let encrypted = |handler: &str, user: &str, contents: &str| {
            let mut pdf = pdf_with_objects(&[
                b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
                b"<< /Type /Page /MediaBox [0 0 40 60] /Contents 4 0 R >>".to_vec(),
                stream("", &bytes(contents)),
                format!("<< /Filter /Standard {handler} /P -4 /O <{OWNER}> /U <{user}> >>")
                    .into_bytes(),
            ])
            .to_vec();
            let trailer = pdf.windows(5).rposition(|text| text == b"/Root").unwrap();
            let id = b"/Encrypt 5 0 R /ID [(0123456789abcdef) (0123456789abcdef)] ";
            pdf.splice(trailer..trailer, id.iter().copied());
            first_page(Arc::new(pdf)).map(|page| page.image)
        };

        let open = encrypted(
            "/V 1 /R 2",
            "a64e367000e34d42af67b3be5c91f5f87f252a369c6a874ea40a79129903a526",
            "80c4f1d260c0f3d76f3a247bde1096f3dd29e66b9133cc4b",
        );
        let with_password = encrypted(
            "/V 1 /R 2",
            "c862c99b5925110c4f69d50f873d61f8461556883a9ed53f8924ea991033998e",
            "0a990d79ea1970a42a67921d7eb83812eba046ade26f5a50",
        );
        // The pages are not encrypted. The password is for the attachments only.
        let drawing = b"1 0 0 rg 0 0 40 60 re f\n".map(|byte| format!("{byte:02x}"));
        let attachments = encrypted(
            "/V 4 /R 4 /Length 128 /CF << /StdCF << /CFM /AESV2 >> >> /StmF /Identity /StrF /Identity /EFF /StdCF",
            &"00".repeat(32),
            &drawing.concat(),
        );
        if BuildVariant::CURRENT.has(EditionFeature::Passwords) {
            assert_eq!(open.unwrap().pixels()[0], egui::Color32::RED);
            assert_eq!(attachments.unwrap().pixels()[0], egui::Color32::RED);
            assert_eq!(with_password.unwrap_err(), "This PDF requires a password.");
        } else {
            let message = "ArcForge Unpacker can’t preview encrypted PDFs.";
            assert_eq!(open.unwrap_err(), message);
            assert_eq!(attachments.unwrap_err(), message);
            assert_eq!(with_password.unwrap_err(), message);
        }
    }

    /// Starts a preview as soon as no other test has the only renderer.
    fn start(bytes: Arc<Vec<u8>>, context: &egui::Context) -> PdfPreview {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let started = PdfPreview::start(Arc::clone(&bytes), context);
            if let Some(pdf) = started.expect("start the test renderer") {
                return pdf;
            }
            assert!(Instant::now() < deadline, "no renderer became free");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Shows the preview until the first page is there, and gives that frame.
    fn settled_frame(bytes: Arc<Vec<u8>>, width: f32) -> egui::FullOutput {
        let context = egui::Context::default();
        let mut pdf = start(bytes, &context);
        let deadline = Instant::now() + Duration::from_secs(10);
        let size = egui::vec2(width, 900.0);
        loop {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            };
            let was_loaded = pdf.pages.iter().any(|(index, _)| *index == 0);
            let mut output = context.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| pdf.show(ui, "notes", None, true));
            });
            output.textures_delta.clear();
            if was_loaded {
                return output;
            }
            assert!(Instant::now() < deadline, "the first page never came");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_line_above_a_page_says_what_is_missing() {
        let painted = |output: &egui::FullOutput, text: &str| {
            super::super::tests::painted_text_rect(output, text).is_some()
        };
        let output = settled_frame(damaged_pdf(), 700.0);
        assert!(painted(&output, &format!("Page 1 of 3 · {MISSING}")));

        // A single page has the line only for a note.
        let mut single = damaged_pdf().to_vec();
        let list = b"/Count 3 /Kids [3 0 R 50 0 R 5 0 R]";
        let at = single.windows(list.len()).position(|text| text == list);
        let new = format!("{:<1$}", "/Count 1 /Kids [3 0 R]", list.len());
        single[at.unwrap()..][..list.len()].copy_from_slice(new.as_bytes());
        let output = settled_frame(Arc::new(single), 700.0);
        assert!(painted(&output, MISSING));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_mac_reader_hears_the_renderer_stop_instead_of_waiting_for_a_page() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut pdf = PdfPreview {
            requests: mpsc::sync_channel(1).0,
            replies: mpsc::sync_channel(1).1,
            stop: Stop::new(),
            layout: Some(Ok(DocumentLayout {
                pages: 1,
                first_page_aspect: 1.0,
                note: None,
            })),
            pending: false,
            window_scroll_offset: 0.0,
            pages: VecDeque::new(),
        };
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            pdf.show(ui, "Inspector", Some(false), false);
        });
        output.textures_delta.clear();
        let message = "The PDF renderer stopped.";
        assert!(super::super::tests::painted_text_rect(&output, message).is_some());
        let tree = output.platform_output.accesskit_update.unwrap();
        let mut labels = tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == egui::accesskit::Role::Label)
            .filter_map(|(_, node)| node.label().or(node.value()));
        assert!(labels.any(|name| name == "PDF page · The PDF renderer stopped."));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_mac_reader_can_distinguish_a_damaged_page_between_readable_pages() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut pdf = start(damaged_pdf(), &context);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(180.0, 980.0),
                    )),
                    ..Default::default()
                },
                |ui| pdf.show(ui, "Inspector", Some(false), false),
            );
            output.textures_delta.clear();
            if pdf.pages.len() == 3 {
                let tree = output.platform_output.accesskit_update.unwrap();
                let mut labels = tree
                    .nodes
                    .iter()
                    .filter(|(_, node)| node.role() == egui::accesskit::Role::Label)
                    .filter_map(|(_, node)| {
                        Some((node.bounds()?.y0, node.label().or(node.value())?))
                    })
                    .filter(|(_, text)| text.starts_with("Page "))
                    .collect::<Vec<_>>();
                assert_eq!(labels.len(), 3, "{labels:?}");
                labels.sort_by(|a, b| a.0.total_cmp(&b.0));
                assert_eq!(labels[0].1, format!("Page 1 of 3 · {MISSING}"));
                assert!(
                    labels[1]
                        .1
                        .starts_with("Page 2 of 3 · This page cannot be shown.")
                );
                assert_eq!(labels[2].1, "Page 3 of 3");
                break;
            }
            assert!(Instant::now() < deadline, "all three pages must settle");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_pdf_viewport_supports_keyboard_navigation_and_scrolling() {
        let context = egui::Context::default();
        let mut pdf = start(four_page_pdf(), &context);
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
