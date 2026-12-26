mod fonts;
mod meter;
mod raster;

use super::appearance::ContrastScroll as _;

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};

use raster::{Document, MAX_SIDE};

/// Forms, patterns and masks can be nested, and each level takes some of the stack.
const STACK_SIZE: usize = 16 << 20;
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
    fn new(document: &Document) -> Self {
        let (width, height) = document.pages()[0].render_dimensions();
        let aspect = height / width;
        Self {
            pages: document.pages().len(),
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
            .stack_size(STACK_SIZE)
            .spawn(move || {
                let _slot = slot;
                let send = |reply| {
                    let delivered = outgoing.send(reply).is_ok();
                    ctx.request_repaint_of(owner);
                    ctx.request_repaint_of(super::preview_window_id(owner));
                    delivered
                };
                match Document::open(bytes, fonts::installed, &render_cancel) {
                    Ok(mut document) if !render_cancel.load(Ordering::Relaxed) => {
                        if !send(Reply::Document(Ok(DocumentLayout::new(&document)))) {
                            return;
                        }
                        while let Ok(index) = incoming.recv() {
                            if render_cancel.load(Ordering::Relaxed) {
                                break;
                            }
                            let result = document.render(index, &render_cancel);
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

#[cfg(test)]
mod tests {
    use super::*;
    use arcforge_core::{BuildVariant, EditionFeature};
    use std::io::Write as _;
    use std::sync::Mutex;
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
        let cancel = AtomicBool::new(false);
        let mut pdf = Document::open(payload.bytes, fonts::installed, &cancel)
            .expect("parse the verified PDF payload");
        phases.push(phase("open", started));
        assert_eq!(pdf.pages().len(), 3);
        for (name, index, color) in [
            ("first", 0, egui::Color32::RED),
            ("last", 2, egui::Color32::BLUE),
            ("first_again", 0, egui::Color32::RED),
        ] {
            let started = Instant::now();
            let raster = pdf
                .render(index, &cancel)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            phases.push(phase(name, started));
            assert_eq!(raster.resolution(), [1024, 1024]);
            assert_eq!(raster.pixels()[512 * 1024 + 512], color);
        }
        if include_scan {
            let started = Instant::now();
            let scan = pdf.render(1, &cancel);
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

    fn no_fonts() -> fontique::Collection {
        fontique::Collection::new(fontique::CollectionOptions {
            shared: false,
            system_fonts: false,
        })
    }

    /// A computer without fonts, so that the tests do not depend on this one.
    fn none() -> fonts::Installed {
        Arc::new(Mutex::new(fonts::Fonts::new(no_fonts())))
    }

    /// Draws the first page.
    fn render(pdf: Arc<Vec<u8>>) -> Result<egui::ColorImage, String> {
        render_with(pdf, none)
    }

    fn render_with(
        pdf: Arc<Vec<u8>>,
        installed: fn() -> fonts::Installed,
    ) -> Result<egui::ColorImage, String> {
        let cancel = AtomicBool::new(false);
        Document::open(pdf, installed, &cancel)?.render(0, &cancel)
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
            let raster = render(pdf_with_jpeg_scan(width, height, &jpeg)).unwrap();
            assert_eq!(raster.resolution(), [200, 200]);
            assert!(raster.pixels()[100 * 200 + 50].r() < 64);
            assert!(raster.pixels()[100 * 200 + 150].r() > 240);
        }
    }

    #[test]
    fn a_blank_render_after_a_scan_decode_failure_reports_the_image_error() {
        let error = render(pdf_with_jpeg_scan(4608, 4096, b"invalid jpeg")).unwrap_err();
        assert_eq!(error, "Could not decode page images.");
    }

    #[test]
    fn rasterizes_each_page_and_rejects_bad_input() {
        let cancel = AtomicBool::new(false);
        let bytes = four_page_pdf();
        assert!(recognizes(&bytes));
        assert!(!recognizes(b"<p>The %PDF- header is absent.</p>"));
        let mut pdf = Document::open(bytes, none, &cancel).expect("PDF fixture parses");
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
            let raster = pdf.render(index, &cancel).expect("page fits the limits");
            assert_eq!(raster.resolution(), [80, 120]);
            assert_eq!(raster.pixels()[4000], color);
        }
        assert!(Document::open(Arc::new(b"%PDF-1.4\ninvalid".to_vec()), none, &cancel).is_err());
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

    fn page_with_operators(operators: &str, resources: &str, others: &[Vec<u8>]) -> Arc<Vec<u8>> {
        let contents = stream("/Filter /FlateDecode", &deflated(operators.as_bytes()));
        page_with(contents, resources, others)
    }

    fn page_with_image(entries: &str, data: &[u8], times: usize) -> Arc<Vec<u8>> {
        let image = stream(&format!("/Type /XObject /Subtype /Image {entries}"), data);
        page_with_operators(
            &"q 400 0 0 400 0 0 cm /I Do Q ".repeat(times),
            "/XObject << /I 5 0 R >>",
            &[image],
        )
    }

    /// A page that shows `texts`, one below the other, with these fonts.
    fn page_with_text(texts: &[(&str, String)]) -> egui::ColorImage {
        let (mut operators, mut fonts) = (String::new(), String::new());
        for (index, (text, font)) in texts.iter().enumerate() {
            let y = 340 - 60 * index;
            operators += &format!("BT /F{index} 40 Tf 10 {y} Td {text} Tj ET ");
            fonts += &format!("/F{index} {font} ");
        }
        let resources = format!("/Font << {fonts} >>");
        let unicode = b"1 begincodespacerange <0000> <FFFF> endcodespacerange \
                        2 beginbfchar <0010> <00AD> <0101> <0041> endbfchar";
        render(page_with_operators(
            &operators,
            &resources,
            &[stream("", unicode)],
        ))
        .unwrap()
    }

    /// A font that the PDF does not contain, with a glyph number for each two bytes of the text.
    fn numbered_font(name: &str, entries: &str) -> String {
        format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H {entries} \
             /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} /DW 900 \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>] >>"
        )
    }

    /// A standard font, with the same distance between the characters.
    fn named_font(name: &str) -> String {
        let widths = "900 ".repeat(256);
        format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding \
             /FirstChar 0 /LastChar 255 /Widths [{widths}] >>"
        )
    }

    #[test]
    fn a_missing_font_shows_the_right_characters_for_its_numbers() {
        // A z “ ” Á ó € -
        let numbers = "<0024005D00B300B400C8007900BC0010>";
        let names = r"(Az\223\224\301\363\200-)";
        for (missing, standard) in [
            ("ArialMT", "Helvetica"),
            ("Arial,Bold", "Helvetica-Bold"),
            ("ABCDEF+Arial-BoldItalicMT", "Helvetica-BoldOblique"),
            ("TimesNewRomanPSMT", "Times-Roman"),
            ("Times#20New#20Roman,Italic", "Times-Italic"),
            ("CourierNewPS-BoldMT", "Courier-Bold"),
            ("Verdana", "Helvetica"),
        ] {
            let shown = page_with_text(&[(numbers, numbered_font(missing, ""))]);
            assert!(shown != page_with_text(&[]), "{missing}");
            assert!(
                shown == page_with_text(&[(names, named_font(standard))]),
                "{missing}"
            );
        }

        // The PDF says that glyph 16 is a soft hyphen, which the standard fonts do not have.
        let arial = numbered_font("ArialMT", "/ToUnicode 5 0 R");
        assert!(
            page_with_text(&[("<0010>", arial)])
                == page_with_text(&[("(-)", named_font("Helvetica"))])
        );
    }

    #[test]
    fn a_missing_font_shows_nothing_for_numbers_without_a_known_character() {
        let blank = page_with_text(&[]);
        for (font, numbers) in [
            ("Calibri", "<002400450100>"),
            ("NotoSans-Regular", "<002400450100>"),
            ("Helvetica", "<002400450100>"),
            // The numbers of Arial Black are those of Arial only at the start.
            ("Arial-Black", "<00B300B40100>"),
            ("ArialMT", "<0001010203FFD7FFFF24FFFF>"),
        ] {
            assert!(
                page_with_text(&[(numbers, numbered_font(font, ""))]) == blank,
                "{font}"
            );
        }

        // Helvetica stands in for all of these. Each keeps the characters that are known.
        let with_name = ("<0101>", numbered_font("NotoSans", "/ToUnicode 5 0 R"));
        let arial = ("<0024>", numbered_font("ArialMT", ""));
        let unknown = ("<0024>", numbered_font("NotoSans", ""));
        let letter = ("(A)", named_font("Helvetica"));
        assert!(
            page_with_text(&[with_name, arial, unknown])
                == page_with_text(&[letter.clone(), letter])
        );
    }

    const OPEN_SANS: &[u8] = include_bytes!("../assets/fonts/OpenSans-Regular.ttf");

    /// A computer that has only one font, which can get another name for its family.
    fn only(font: Vec<u8>, family_name: Option<&str>) -> fonts::Installed {
        let mut installed = no_fonts();
        let names = fontique::FontInfoOverride {
            family_name,
            ..Default::default()
        };
        installed.register_fonts(fontique::Blob::from(font), Some(names));
        Arc::new(Mutex::new(fonts::Fonts::new(installed)))
    }

    /// A computer that has only Open Sans.
    fn open_sans() -> fonts::Installed {
        only(OPEN_SANS.to_vec(), None)
    }

    /// Open Sans with other bytes in place of `old`, which it has once.
    fn changed_open_sans(old: &[u8], new: &[u8]) -> Vec<u8> {
        let mut font = OPEN_SANS.to_vec();
        let mut places = (0..font.len()).filter(|place| font[*place..].starts_with(old));
        let (place, None) = (places.next().unwrap(), places.next()) else {
            panic!("{old:?} is there more than once");
        };
        font[place..][..new.len()].copy_from_slice(new);
        font
    }

    /// A simple font without widths that the PDF does not contain.
    fn simple_font(name: &str, encoding: &str) -> String {
        format!("<< /Type /Font /Subtype /TrueType /BaseFont /{name} {encoding} >>")
    }

    /// The same for a page of its own.
    fn page_with_simple_font(text: &str, name: &str, encoding: &str) -> Arc<Vec<u8>> {
        page_with_font(text, &simple_font(name, encoding), name, false, Vec::new())
    }

    /// The glyph numbers of `text` in Open Sans and their widths, as `/W` has them.
    fn numbers(text: &str) -> (Vec<u32>, String) {
        use skrifa::MetadataProvider as _;
        use skrifa::instance::{LocationRef, Size};

        let font = skrifa::FontRef::new(OPEN_SANS).unwrap();
        let metrics = font.glyph_metrics(Size::new(1000.0), LocationRef::default());
        let glyphs: Vec<_> = text
            .chars()
            .map(|character| font.charmap().map(character).unwrap())
            .collect();
        let widths = glyphs
            .iter()
            .map(|glyph| {
                let width = metrics.advance_width(*glyph).unwrap();
                format!("{} [{width}] ", glyph.to_u32())
            })
            .collect();
        (glyphs.iter().map(|glyph| glyph.to_u32()).collect(), widths)
    }

    /// A page with one text and one font. The objects 5 and 6 are its descriptor and Open Sans.
    fn page_with_font(
        text: &str,
        font: &str,
        name: &str,
        embedded: bool,
        more: Vec<u8>,
    ) -> Arc<Vec<u8>> {
        let file = if embedded { "/FontFile2 6 0 R" } else { "" };
        let descriptor = format!(
            "<< /Type /FontDescriptor /FontName /{name} /Flags 32 /ItalicAngle 0 {file} >>"
        );
        page_with_operators(
            &format!("BT /F 40 Tf 10 200 Td {text} Tj ET"),
            &format!("/Font << /F {font} >>"),
            &[descriptor.into_bytes(), stream("", OPEN_SANS), more],
        )
    }

    /// Text in glyph numbers. `characters` is the entry that says which characters they are.
    fn page_with_numbers(
        name: &str,
        (glyphs, widths): &(Vec<u32>, String),
        embedded: bool,
        characters: Option<&str>,
    ) -> Arc<Vec<u8>> {
        let text: String = glyphs.iter().map(|glyph| format!("{glyph:04X}")).collect();
        let entry = characters.map_or("", |_| "/ToUnicode 7 0 R");
        let font = format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H {entry} \
             /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} \
             /W [{widths}] /FontDescriptor 5 0 R /CIDToGIDMap /Identity \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>] >>"
        );
        let map: String = characters
            .unwrap_or_default()
            .encode_utf16()
            .zip(glyphs)
            .map(|(character, glyph)| format!("<{glyph:04X}> <{character:04X}> "))
            .collect();
        let map = format!(
            "1 begincodespacerange <0000> <FFFF> endcodespacerange \
             {} beginbfchar {map} endbfchar",
            glyphs.len()
        );
        page_with_font(
            &format!("<{text}>"),
            &font,
            name,
            embedded,
            stream("", map.as_bytes()),
        )
    }

    /// Whether two pages look the same. The installed glyphs are fitted to the widths in the PDF,
    /// which can move an edge by a small part of a pixel.
    fn look_alike(one: &egui::ColorImage, other: &egui::ColorImage) -> bool {
        one.pixels()
            .iter()
            .zip(other.pixels())
            .all(|(one, other)| one.r().abs_diff(other.r()) <= 8)
    }

    #[test]
    fn glyph_numbers_of_an_installed_font_look_as_if_the_pdf_had_it() {
        let blank = page_with_text(&[]);
        for text in ["cozy my vow", "съешь булок", "δεν κλπ"] {
            let numbers = numbers(text);
            let expected = render(page_with_numbers("OpenSans", &numbers, true, None)).unwrap();
            assert!(!look_alike(&expected, &blank), "{text}");
            for name in [
                "OpenSans",
                "OpenSans-Regular",
                "ABCDEF+OpenSans",
                "Open#20Sans",
            ] {
                let page = page_with_numbers(name, &numbers, false, None);
                let shown = render_with(page.clone(), open_sans).unwrap();
                assert!(look_alike(&shown, &expected), "{text} in {name}");
                assert!(render(page).unwrap() == blank, "{text} in {name}");
            }
            // These are other fonts, and Open Sans must not stand in for them.
            for name in [
                "OpenSans-Bold",
                "OpenSans,Italic",
                "OpenSansCondensed",
                "Calibri",
            ] {
                let page = page_with_numbers(name, &numbers, false, None);
                assert!(
                    render_with(page, open_sans).unwrap() == blank,
                    "{text} in {name}"
                );
            }
        }
    }

    #[test]
    fn glyph_numbers_of_another_version_of_the_font_are_left_out() {
        let blank = page_with_text(&[]);
        // The PDF was made with a version that has one glyph less before these.
        let (glyphs, widths) = numbers("The quick fox");
        let moved: Vec<_> = glyphs.iter().map(|glyph| glyph - 1).collect();
        let moved_widths = widths
            .split_inclusive("] ")
            .map(|entry| {
                let (glyph, width) = entry.split_once(' ').unwrap();
                format!("{} {width}", glyph.parse::<u32>().unwrap() - 1)
            })
            .collect();
        let page = page_with_numbers("OpenSans", &(moved, moved_widths), false, None);
        assert!(render_with(page, open_sans).unwrap() == blank);

        // All digits have the same width, so these could as well be 235 or 346.
        let page = page_with_numbers("OpenSans", &numbers("124"), false, None);
        assert!(render_with(page, open_sans).unwrap() == blank);

        // Next to q are glyphs of the same width, and one of these could have been in its place.
        let page = |text, embedded| {
            let page = page_with_numbers("OpenSans", &numbers(text), embedded, None);
            render_with(page, open_sans).unwrap()
        };
        assert!(look_alike(
            &page("vow my cozy", false),
            &page("vow my cozy", true)
        ));
        assert!(!look_alike(
            &page("vow my q", false),
            &page("vow my q", true)
        ));
        assert!(look_alike(&page("vow my q", false), &page("vow my", true)));

        // The PDF says nothing about the widths.
        let page = page_with_numbers("OpenSans", &(glyphs, String::new()), false, None);
        assert!(render_with(page, open_sans).unwrap() == blank);
    }

    #[test]
    fn characters_that_the_pdf_names_come_from_the_installed_font() {
        let blank = page_with_text(&[]);
        for text in ["Привет, мир", "Ελληνικά", "124"] {
            let numbers = numbers(text);
            let expected = render(page_with_numbers("OpenSans", &numbers, true, None)).unwrap();
            // The numbers are those of another version, and only the characters are right.
            let glyphs: Vec<_> = (1..).take(numbers.0.len()).collect();
            let widths = numbers
                .1
                .split_inclusive("] ")
                .zip(&glyphs)
                .map(|(entry, glyph)| format!("{glyph} {}", entry.split_once(' ').unwrap().1))
                .collect();
            let page = page_with_numbers("OpenSans", &(glyphs, widths), false, Some(text));
            let shown = render_with(page, open_sans).unwrap();
            assert!(look_alike(&shown, &expected), "{text}");
        }

        // Open Sans has no Hebrew. No other glyph has the width of this one, so without the
        // character it would be shown.
        let page = |character| page_with_numbers("OpenSans", &numbers("€"), false, character);
        assert!(render_with(page(Some("א")), open_sans).unwrap() == blank);
        assert!(render_with(page(None), open_sans).unwrap() != blank);
        // A character for private use says nothing.
        assert!(render_with(page(Some("\u{f020}")), open_sans).unwrap() != blank);
    }

    #[test]
    fn known_glyph_numbers_need_the_widths_of_the_font() {
        let blank = page_with_text(&[]);
        let shown = |name, widths: &str, installed| {
            let numbers = (vec![36, 37, 38], widths.to_owned());
            render_with(page_with_numbers(name, &numbers, false, None), installed).unwrap() != blank
        };
        // This program wrote the widths of T and V after kerning.
        let kerned = "36 [722] 48 [889] 51 [556] 55 [576] 57 [593] 68 [444] 70 [444 500 444] \
                      76 [278] 79 [278 778 500 500 500]";
        assert!(shown("Times#20New#20Roman", kerned, none));

        // A, B and C, and three glyphs that got these numbers in a subset.
        for (name, widths) in [
            ("ABCDEF+ArialMT", "36 [667 667 722]"),
            ("Arial,Bold", "36 [722 722 722]"),
            ("TimesNewRomanPS-ItalicMT", "36 [611 611 667]"),
            ("CourierNewPSMT", "36 38 600"),
        ] {
            assert!(shown(name, widths, none), "{name}");
            assert!(shown(name, "", none), "{name}");
            assert!(!shown(name, "36 [278 278 556]", none), "{name}");
        }

        // The widths of Verdana are known only where it is installed.
        fn verdana() -> fonts::Installed {
            only(OPEN_SANS.to_vec(), Some("Verdana"))
        }
        let (_, own) = numbers("ABC");
        assert!(shown("Verdana", &own, verdana));
        assert!(!shown("Verdana", "36 [278 278 556]", verdana));
    }

    #[test]
    fn a_symbol_font_never_shows_letters() {
        let blank = page_with_text(&[]);
        let ansi = "/Encoding /WinAnsiEncoding";
        for name in [
            "Wingdings",
            "Wingdings-Regular",
            "Wingdings,Bold",
            "ABCDEF+Wingdings2",
            "Webdings",
            "MonotypeSorts",
        ] {
            for encoding in ["", ansi] {
                let font = simple_font(name, encoding);
                assert!(page_with_text(&[("(ABC)", font)]) == blank, "{name}");
            }
            let font = numbered_font(name, "/ToUnicode 5 0 R");
            assert!(page_with_text(&[("<0101>", font)]) == blank, "{name}");
        }

        // The glyphs of an installed one are found by the codes, whatever the PDF calls them.
        fn wingdings() -> fonts::Installed {
            let (unicode, symbols) = (
                [0, 0, 0, 1, 0, 3, 0, 1, 0, 0, 0, 12],
                [0, 0, 0, 1, 0, 3, 0, 0],
            );
            only(changed_open_sans(&unicode, &symbols), Some("Wingdings"))
        }
        let page = |text, encoding| {
            render_with(
                page_with_simple_font(text, "Wingdings", encoding),
                wingdings,
            )
            .unwrap()
        };
        let expected = page("(ABC)", "");
        assert!(expected != blank);
        assert!(expected != page("(XYZ)", ""));
        for encoding in [ansi, "/Encoding << /Differences [65 /X /Y /Z] >>"] {
            assert!(page("(ABC)", encoding) == expected, "{encoding}");
        }
    }

    /// Whether each of `names` is shown like the standard font, also where the installed font of
    /// that family has none of its characters.
    fn check_standard_symbols(standard: &str, names: &[&str], installed: fn() -> fonts::Installed) {
        let page = |name| page_with_simple_font("(abc)", name, "/Encoding /WinAnsiEncoding");
        let expected = render(page(standard)).unwrap();
        assert!(expected != page_with_text(&[]));
        for name in names {
            for installed in [none, installed] {
                let shown = render_with(page(name), installed).unwrap();
                assert!(shown == expected, "{name}");
            }
        }
    }

    #[test]
    fn symbol_is_known_by_its_other_names() {
        check_standard_symbols(
            "Symbol",
            &["SymbolMT", "Symbol,Bold", "SymbolMT,Italic"],
            || only(OPEN_SANS.to_vec(), Some("Symbol")),
        );
        // These are other fonts.
        for name in ["AppleSymbols", "SymbolsNerdFont"] {
            let page = |name| page_with_simple_font("(abc)", name, "");
            assert!(render(page(name)) == render(page("Helvetica")), "{name}");
        }
    }

    #[test]
    fn zapf_dingbats_is_known_by_its_other_names() {
        check_standard_symbols("ZapfDingbats", &["ZapfDingbats-Regular"], || {
            only(OPEN_SANS.to_vec(), Some("Zapf Dingbats"))
        });
    }

    #[test]
    fn an_installed_font_keeps_its_own_widths() {
        fn neue() -> fonts::Installed {
            only(OPEN_SANS.to_vec(), Some("Helvetica Neue"))
        }
        let page = |name| page_with_simple_font("(Widths)", name, "");
        let expected = render_with(page("OpenSans"), open_sans).unwrap();
        assert!(render_with(page("HelveticaNeue"), neue).unwrap() == expected);

        // Like the glyphs of Helvetica itself, these are not fitted to the widths in the PDF.
        let widths = |widths| {
            let page = page_with_simple_font("(W)", "HelveticaNeue", widths);
            render_with(page, neue).unwrap()
        };
        assert!(widths("/FirstChar 87 /LastChar 87 /Widths [400]") == widths(""));
    }

    #[test]
    fn a_soft_hyphen_is_shown_as_a_hyphen() {
        // The last bytes are the code with which a part of the character map starts. The part has
        // the soft hyphen, and starts after it here.
        fn without() -> fonts::Installed {
            let map = [0, 0x20, 0, 0x49, 0, 0x4a, 0, 0xa0];
            only(
                changed_open_sans(&map, &[0, 0x20, 0, 0x49, 0, 0x4a, 0, 0xae]),
                None,
            )
        }
        let blank = page_with_text(&[]);
        for installed in [none, open_sans, without] {
            let shown = |text| {
                let page = page_with_simple_font(text, "OpenSans", "/Encoding /WinAnsiEncoding");
                render_with(page, installed).unwrap()
            };
            assert!(shown("(-)") != blank);
            assert!(shown(r"(\255)") == shown("(-)"));
        }
    }

    #[test]
    fn a_simple_font_takes_greek_and_cyrillic_from_the_installed_font() {
        let blank = page_with_text(&[]);
        for (differences, text) in [
            ("/Pi /alpha /omega /Sigma", "ΠαωΣ"),
            ("/afii10017 /afii10066 /uni0451 /u044F", "Абёя"),
        ] {
            let widths: String = numbers(text)
                .1
                .split_inclusive("] ")
                .map(|entry| entry.split_once(' ').unwrap().1.replace(['[', ']'], ""))
                .collect();
            let widths = format!("/Widths [{widths}]");
            let font = |name: &str, widths: &str| {
                format!(
                    "<< /Type /Font /Subtype /TrueType /BaseFont /{name} /FontDescriptor 5 0 R \
                     /FirstChar 1 /LastChar 4 {widths} \
                     /Encoding << /Type /Encoding /Differences [1 {differences}] >> >>"
                )
            };
            let page = |widths: &str, embedded| {
                let font = font("OpenSans", widths);
                page_with_font("<01020304>", &font, "OpenSans", embedded, Vec::new())
            };
            let expected = render(page(&widths, true)).unwrap();
            assert!(!look_alike(&expected, &blank), "{text}");
            // Some PDFs have no widths. Those of the installed font are right then.
            for widths in [widths.as_str(), ""] {
                let shown = render_with(page(widths, false), open_sans).unwrap();
                assert!(look_alike(&shown, &expected), "{text} {widths}");
            }
            assert!(render(page(&widths, false)).unwrap() == blank, "{text}");
        }
    }

    /// Draws a page that has kept the renderer busy without an end. A test that waits for it would
    /// never end either, so this one gives up.
    fn render_soon(pdf: Arc<Vec<u8>>) -> egui::ColorImage {
        let (done, wait) = mpsc::channel();
        std::thread::spawn(move || done.send(render(pdf)));
        wait.recv_timeout(Duration::from_secs(10))
            .expect("the page is still not drawn")
            .unwrap()
    }

    #[test]
    fn a_dash_can_have_a_negative_length() {
        let line = |dashes| {
            let operators = format!("9 w [{dashes}] 0 d 0 200 m 400 200 l S");
            page_with_operators(&operators, "", &[])
        };
        let blank = render(page_with_operators("", "", &[])).unwrap();
        for dashes in ["-3 2", "-100 100.0001"] {
            // Each negative dash counts as one without a length, and such a dash has no ink.
            let shown = render_soon(line(dashes));
            assert!(shown == blank, "{dashes}");
        }
        assert!(render_soon(line("3 2")) != blank);
    }

    /// Open Sans with this table in place of its own `GSUB`.
    fn open_sans_with_substitutions(table: &[u8]) -> Vec<u8> {
        let mut font = OPEN_SANS.to_vec();
        let count = usize::from(u16::from_be_bytes([font[4], font[5]]));
        let mut records = (0..count).map(|index| 12 + index * 16);
        let record = records
            .find(|record| &font[*record..][..4] == b"GSUB")
            .unwrap();
        let place = font.len().next_multiple_of(4);
        font.resize(place, 0);
        font[record + 8..][..4].copy_from_slice(&(place as u32).to_be_bytes());
        font[record + 12..][..4].copy_from_slice(&(table.len() as u32).to_be_bytes());
        font.extend(table);
        font
    }

    /// One lookup with ligatures. It has the same table `tables` times, this table has the same set
    /// `sets` times, and the set the same ligature `ligatures` times.
    fn substitutions(tables: u16, sets: u16, ligatures: u16) -> Vec<u8> {
        let mut table = Vec::new();
        let mut add = |numbers: &[u16]| {
            table.extend(numbers.iter().flat_map(|number| number.to_be_bytes()));
        };
        let tag = |tag: &[u8; 4]| [0, 2].map(|at| u16::from_be_bytes([tag[at], tag[at + 1]]));
        // The places of the scripts, the features and the lookups.
        add(&[1, 0, 10, 30, 44]);
        let [one, two] = tag(b"latn");
        add(&[1, one, two, 8, 4, 0, 0, 0xffff, 1, 0]);
        let [one, two] = tag(b"liga");
        add(&[1, one, two, 8, 0, 1, 0]);
        add(&[1, 4, 4, 0, tables]);
        add(&vec![6 + 2 * tables; usize::from(tables)]);
        let (set, ligature) = (6 + 2 * sets, 2 + 2 * ligatures);
        add(&[1, set + ligature + 6, sets]);
        add(&vec![set; usize::from(sets)]);
        add(&[ligatures]);
        add(&vec![ligature; usize::from(ligatures)]);
        // Glyphs 4 and 6 become glyph 5, and the table is for glyph 4.
        add(&[5, 2, 6, 1, 1, 4]);
        table
    }

    /// A small table can stand for billions of ligatures, because its parts can be used many times.
    #[test]
    fn a_font_with_endless_substitutions_does_not_hold_up_the_page() {
        let page = |font: &[u8]| {
            let descriptor =
                "<< /Type /FontDescriptor /FontName /Own /Flags 32 /FontFile2 6 0 R >>";
            page_with_operators(
                "BT /F 40 Tf 10 200 Td (Text) Tj ET",
                "/Font << /F << /Type /Font /Subtype /TrueType /BaseFont /Own \
                 /FontDescriptor 5 0 R /Encoding /WinAnsiEncoding >> >>",
                &[
                    descriptor.into(),
                    stream("/Filter /FlateDecode", &deflated(font)),
                ],
            )
        };
        let good = page(&open_sans_with_substitutions(&substitutions(1, 1, 1)));
        let bad = page(&open_sans_with_substitutions(&substitutions(
            8000, 20_000, 6000,
        )));
        let (good, bad) = (render_soon(good), render_soon(bad));
        // The text is there, and only its edges are not fitted to the pixels.
        let dark = |page: &egui::ColorImage| {
            let pixels = page.pixels().iter();
            pixels.filter(|pixel| pixel.r() < 100).count()
        };
        assert!(dark(&good) > 300);
        assert!(dark(&bad).abs_diff(dark(&good)) < dark(&good) / 5);
        assert!(good != bad);
    }

    #[test]
    fn a_page_that_asks_for_too_much_ends_with_an_error() {
        const FLATE: &str = "/Filter /FlateDecode";
        const TWICE: &str = "/Filter [/FlateDecode /FlateDecode]";
        const GROUP: &str = "/Type /XObject /Subtype /Form /BBox [0 0 400 400] \
                             /Group << /S /Transparency /CS /DeviceGray >>";
        const IMAGE: &str = "/Type /XObject /Subtype /Image /ColorSpace /DeviceGray \
                             /BitsPerComponent 8";
        const CELL: &str = "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 400 400] \
                            /XStep 0.1 /YStep 0.1 /Resources << >>";
        let spaces = deflated(&vec![b' '; (64 << 20) + 1]);
        let cases = [
            ("contents", page_with(stream(FLATE, &spaces), "", &[])),
            (
                "contents compressed twice",
                page_with(stream(TWICE, &deflated(&spaces)), "", &[]),
            ),
            (
                "the text of one operator",
                page_with_operators(&format!("BT ({}) Tj ET", "a".repeat(2 << 20)), "", &[]),
            ),
            (
                "fills",
                page_with_operators(&"0 0 400 400 re f ".repeat(200_000), "", &[]),
            ),
            (
                "lines",
                page_with_operators(&"0 0 m 400 400 l S ".repeat(200_000), "", &[]),
            ),
            (
                "dashes",
                page_with_operators("[0.2] 0 d 0 200 m 1000000000 200 l S", "", &[]),
            ),
            (
                "groups",
                page_with_operators(
                    &"/X Do ".repeat(300_000),
                    "/XObject << /X 5 0 R >>",
                    &[stream(GROUP, b"0 0 4 4 re f")],
                ),
            ),
            (
                "forms that draw each other",
                page_with_operators(
                    "/X Do",
                    "/XObject << /X 5 0 R >>",
                    &(6..36)
                        .map(|next| {
                            let resources =
                                format!("{GROUP} /Resources << /XObject << /X {next} 0 R >> >>");
                            stream(&resources, b"0 0 400 400 re f /X Do /X Do")
                        })
                        .collect::<Vec<_>>(),
                ),
            ),
            (
                "copies of a pattern cell",
                page_with_operators(
                    "/Pattern cs /P scn 0 0 400 400 re f",
                    "/Pattern << /P 5 0 R >>",
                    &[stream(CELL, b"0 0 400 400 re f")],
                ),
            ),
            (
                "images",
                page_with_image(
                    "/Width 4096 /Height 4096 /ColorSpace /DeviceGray /BitsPerComponent 1 /Filter /FlateDecode",
                    &deflated(&vec![0; 2 << 20]),
                    500,
                ),
            ),
            (
                "masks that are larger than their image",
                page_with_operators(
                    &"q 400 0 0 400 0 0 cm /I Do Q ".repeat(300),
                    "/XObject << /I 5 0 R >>",
                    &[
                        stream(&format!("{IMAGE} /Width 1 /Height 1 /SMask 6 0 R"), &[0]),
                        stream(
                            &format!("{IMAGE} /Width 1000 /Height 1000 {FLATE}"),
                            &deflated(&vec![0; 1_000_000]),
                        ),
                    ],
                ),
            ),
        ];
        for (name, pdf) in cases {
            let error = render(pdf).expect_err(name);
            assert_eq!(error, "PDF page exceeded its rendering limits.", "{name}");
        }
    }

    /// The data of a fax where the first 2432 pixels of each row are black.
    fn fax(height: u32) -> Vec<u8> {
        // No white pixels, 2432 + 0 black ones, and the end of the row as in the row before it.
        let first = concat!("001", "00110101", "000000011101", "0000110111", "1");
        let bits = first.to_owned() + &"111".repeat(height as usize - 1);
        bits.as_bytes()
            .chunks(8)
            .map(|bits| {
                let bits = std::str::from_utf8(bits).unwrap();
                u8::from_str_radix(&format!("{bits:0<8}"), 2).unwrap()
            })
            .collect()
    }

    fn jbig2_page(width: u32, height: u32) -> Vec<u8> {
        let mut page = vec![0, 0, 0, 0, 48, 0, 1, 0, 0, 0, 19];
        for field in [width, height, 0, 0] {
            page.extend(field.to_be_bytes());
        }
        page.extend([0, 0, 0]);
        page
    }

    fn jbig2(width: u32, height: u32, fax: &[u8]) -> Vec<u8> {
        let mut jbig2 = jbig2_page(width, height);
        jbig2.extend([0, 0, 0, 1, 38, 0, 1]);
        jbig2.extend((fax.len() as u32 + 18).to_be_bytes());
        for field in [width, height, 0, 0] {
            jbig2.extend(field.to_be_bytes());
        }
        jbig2.extend([0, 1]);
        jbig2.extend(fax);
        jbig2
    }

    fn lzw(data: &[u8]) -> Vec<u8> {
        let (mut codes, mut size) = (vec![(256_u16, 9)], 9);
        let mut table = std::collections::HashMap::new();
        let mut prefix = None;
        for &byte in data {
            let Some(code) = prefix else {
                prefix = Some(u16::from(byte));
                continue;
            };
            if let Some(&longer) = table.get(&(code, byte)) {
                prefix = Some(longer);
                continue;
            }
            codes.push((code, size));
            let next = 258 + table.len() as u16;
            table.insert((code, byte), next);
            size = 16 - (next + 1).leading_zeros();
            if next == 4093 {
                codes.push((256, size));
                table.clear();
                size = 9;
            }
            prefix = Some(u16::from(byte));
        }
        codes.push((prefix.unwrap(), size));

        let (mut bytes, mut bits, mut count) = (Vec::new(), 0_u32, 0);
        for (code, size) in codes {
            bits = bits << size | u32::from(code);
            count += size;
            while count >= 8 {
                count -= 8;
                bytes.push((bits >> count) as u8);
            }
        }
        bytes.push((bits << (8 - count)) as u8);
        bytes
    }

    /// The rows of a scan where the first 2432 pixels of each row are zeros and the others are
    /// ones, as they are and for the predictors of TIFF and PNG.
    fn rows(width: u32, height: u32) -> [(String, Vec<u8>); 3] {
        let row: Vec<u8> = (0..width.div_ceil(8))
            .map(|byte| if byte < 2432 / 8 { 0 } else { 255 })
            .collect();
        let mut change = vec![0; row.len()];
        change[2432 / 8] = 0x80;
        // The first row as it is, and the others like the row before.
        let png = [&[0][..], &row].concat();
        let up = [&[2][..], &vec![0; row.len()]].concat();
        let up = up.repeat(height as usize - 1);

        let parameters = |predictor| {
            format!(
                "/DecodeParms << /Predictor {predictor} /Columns {width} /BitsPerComponent 1 >>"
            )
        };
        [
            (String::new(), row.repeat(height as usize)),
            (parameters(2), change.repeat(height as usize)),
            (parameters(15), [png, up].concat()),
        ]
    }

    /// The same scan in the three formats that programs use for a page.
    fn scans(width: u32, height: u32) -> [(String, Vec<u8>); 3] {
        let fax = fax(height);
        let [(_, rows), ..] = rows(width, height);
        [
            ("/Filter /JBIG2Decode".into(), jbig2(width, height, &fax)),
            (
                format!("/Filter /CCITTFaxDecode /DecodeParms << /K -1 /Columns {width} >>"),
                fax,
            ),
            ("/Filter /FlateDecode".into(), deflated(&rows)),
        ]
    }

    /// Draws a scan and checks the color of its zeros on the left and its ones on the right.
    fn check_scan(size: (u32, u32), entries: &str, data: &[u8], left: u8, right: u8) {
        let (width, height) = size;
        let entries = format!("/Width {width} /Height {height} /BitsPerComponent 1 {entries}");
        let raster = render(page_with_image(&entries, data, 1)).unwrap();
        let edge = (2432 * 800 / width) as usize;
        for row in [0, 400, 799] {
            let row = &raster.pixels()[row * 800..][..800];
            assert!(
                row[..edge - 1].iter().all(|pixel| pixel.r() == left)
                    && row[edge + 2..].iter().all(|pixel| pixel.r() == right),
                "{entries}"
            );
        }
    }

    /// A little more than an image may have.
    const LARGE: (u32, u32) = (4160, 4096);

    #[test]
    fn a_scan_with_600_dots_per_inch_is_drawn() {
        for (width, height) in [(4960, 7016), (5100, 6600), (7016, 9921)] {
            for (filter, data) in scans(width, height) {
                let entries = format!("/ColorSpace /DeviceGray {filter}");
                check_scan((width, height), &entries, &data, 0, 255);
            }
        }
    }

    #[test]
    fn a_large_scan_keeps_its_colors() {
        for (filter, data) in scans(LARGE.0, LARGE.1) {
            for (color, zero, one) in [
                ("/ColorSpace /DeviceGray /Decode [1 0]", 255, 0),
                ("/ImageMask true", 0, 255),
                ("/ImageMask true /Decode [1 0]", 255, 0),
                ("/ColorSpace [/Indexed /DeviceGray 1 <40FF>]", 0x40, 255),
                (
                    "/ColorSpace [/Indexed /DeviceGray 1 <40FF>] /Decode [1 0]",
                    255,
                    0x40,
                ),
            ] {
                check_scan(LARGE, &format!("{color} {filter}"), &data, zero, one);
            }
        }
    }

    #[test]
    fn a_large_scan_can_have_any_filter() {
        for (parameters, rows) in rows(LARGE.0, LARGE.1) {
            let color = format!("/ColorSpace /DeviceGray {parameters}");
            let flate = format!("{color} /Filter /FlateDecode");
            check_scan(LARGE, &flate, &deflated(&rows), 0, 255);
            check_scan(
                LARGE,
                &format!("{color} /Filter /LZWDecode"),
                &lzw(&rows),
                0,
                255,
            );
            if parameters.is_empty() {
                check_scan(LARGE, &color, &rows, 0, 255);
            }
        }
    }

    #[test]
    fn a_color_key_hides_the_same_pixels_of_a_large_scan() {
        let [.., (filter, data)] = scans(LARGE.0, LARGE.1);
        let entries = format!(
            "/Type /XObject /Subtype /Image /ColorSpace /DeviceGray /Width {} /Height {} \
             /BitsPerComponent 1 /Mask [1 1] {filter}",
            LARGE.0, LARGE.1
        );
        let raster = render(page_with_operators(
            "0.5 g 0 0 400 400 re f 400 0 0 400 0 0 cm /I Do",
            "/XObject << /I 5 0 R >>",
            &[stream(&entries, &data)],
        ))
        .unwrap();
        let row = &raster.pixels()[400 * 800..][..800];
        assert_eq!((row[100].r(), row[700].r()), (0, 128));
    }

    #[test]
    fn an_image_that_is_too_large_is_an_image_error() {
        let zeros = deflated(&vec![0; 4 << 20]);
        // The size in the data is larger than the one in the PDF.
        let (jbig2, wide_jbig2) = (jbig2_page(100_000, 100_000), jbig2_page(4000, 100));
        // A header for 4096 x 4096 pixels, in tiles of one pixel.
        let mut jpeg_2000 = vec![0xFF, 0x4F, 0xFF, 0x51, 0, 41, 0, 0];
        for field in [4096_u32, 4096, 0, 0, 1, 1, 0, 0] {
            jpeg_2000.extend(field.to_be_bytes());
        }
        jpeg_2000.extend([0, 1, 7, 1, 1]);
        jpeg_2000.extend([0xFF, 0x52, 0, 12, 0, 0, 0, 1, 0, 0, 4, 4, 0, 1]);
        jpeg_2000.extend([0xFF, 0x5C, 0, 4, 0x40, 0x40]);
        jpeg_2000.extend([0xFF, 0x90, 0, 10, 0, 0, 0, 0, 0, 0, 0, 1, 0xFF, 0x93]);
        for (entries, data) in [
            (
                "/Width 5000 /Height 5000 /BitsPerComponent 2 /Filter /FlateDecode",
                &zeros,
            ),
            (
                "/Width 16384 /Height 8193 /BitsPerComponent 1 /Filter /FlateDecode",
                &zeros,
            ),
            (
                "/Width 16384 /Height 8192 /BitsPerComponent 1 /Filter /FlateDecode",
                &vec![],
            ),
            (
                "/Width 4000000000 /Height 4000000000 /BitsPerComponent 8 /Filter /FlateDecode",
                &zeros,
            ),
            (
                "/Width 4096 /Height 4096 /BitsPerComponent 1 /Filter /CCITTFaxDecode \
                 /DecodeParms << /K -1 /Columns 4294967295 >>",
                &zeros,
            ),
            (
                "/Width 16384 /Height 8193 /BitsPerComponent 1 /Filter /CCITTFaxDecode \
                 /DecodeParms << /K -1 /Columns 16384 >>",
                &fax(8193),
            ),
            (
                "/Width 100 /Height 100 /BitsPerComponent 1 /Filter /JBIG2Decode",
                &jbig2,
            ),
            (
                "/Width 100 /Height 100 /BitsPerComponent 1 /Filter /JBIG2Decode",
                &wide_jbig2,
            ),
            (
                "/Width 4096 /Height 4096 /BitsPerComponent 8 /Filter /JPXDecode",
                &jpeg_2000,
            ),
        ] {
            let entries = format!("{entries} /ColorSpace /DeviceGray");
            let error = render(page_with_image(&entries, data, 1)).expect_err(&entries);
            assert_eq!(error, "Could not decode page images.", "{entries}");
        }
    }

    #[test]
    fn a_damaged_or_deeply_nested_pdf_does_not_stop_the_program() {
        let good = four_page_pdf();
        for end in (0..good.len()).step_by(13) {
            let _ = render(Arc::new(good[..end].to_vec()));
            let mut changed = good.to_vec();
            changed[end] ^= 0x15;
            let _ = render(Arc::new(changed));
        }

        for operators in ["[", "<</A", "q ", "/A BMC ", "BT ", "0 0 9 9 re W n "] {
            let _ = render(page_with_operators(&operators.repeat(100_000), "", &[]));
        }
        let mut tree = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_owned()];
        for next in 3..20_000 {
            tree.push(format!("<< /Type /Pages /Count 1 /Kids [{next} 0 R] >>"));
        }
        let _ = render(pdf_with_objects(&tree));
    }

    #[test]
    fn a_canceled_pdf_ends_early() {
        let canceled = |pdf: Arc<Vec<u8>>| {
            let cancel = AtomicBool::new(false);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    std::thread::sleep(Duration::from_millis(100));
                    cancel.store(true, Ordering::Relaxed);
                });
                let started = Instant::now();
                let error = Document::open(pdf, none, &cancel)
                    .and_then(|mut pdf| pdf.render(0, &cancel))
                    .unwrap_err();
                assert_eq!(error, "PDF preview canceled.");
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
        canceled(pdf_with_objects(&tree));

        // The end of the image could be at each of these places.
        let mut contents = b"BI /W 1 /H 1 /BPC 8 /CS /G ID ".to_vec();
        contents.extend(b"EI \xFF".repeat(2_000_000));
        let contents = stream("/Filter /FlateDecode", &deflated(&contents));
        canceled(page_with(contents, "", &[]));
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
        let cancel = AtomicBool::new(false);
        let pdf = Document::open(with_pages(10_000), none, &cancel).unwrap();
        assert_eq!(pdf.pages().len(), 10_000);
        let error = Document::open(with_pages(10_001), none, &cancel).err();
        assert_eq!(
            error.as_deref(),
            Some("This PDF has too many pages to preview.")
        );
    }

    #[test]
    fn a_page_unit_makes_the_page_larger() {
        let pdf = pdf_with_objects(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            b"<< /Type /Page /MediaBox [0 0 40 60] /UserUnit 5 /Contents 4 0 R >>".to_vec(),
            stream("", b"1 0 0 rg 0 0 40 30 re f"),
        ]);
        let raster = render(pdf).unwrap();
        assert_eq!(raster.resolution(), [400, 600]);
        assert_eq!(raster.pixels()[299 * 400], egui::Color32::WHITE);
        assert_eq!(raster.pixels()[300 * 400], egui::Color32::RED);
    }

    #[test]
    fn annotations_are_not_drawn() {
        let page = "<< /Type /Page /MediaBox [0 0 40 60] /Annots [<< /Type /Annot /Subtype /Stamp \
                    /F 4 /Rect [0 0 40 60] /AP << /N 4 0 R >> >>] >>";
        let raster = render(pdf_with_objects(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            page.as_bytes().to_vec(),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 40 60]",
                b"1 0 0 rg 0 0 40 60 re f",
            ),
        ]))
        .unwrap();
        assert!(
            raster
                .pixels()
                .iter()
                .all(|pixel| *pixel == egui::Color32::WHITE)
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
            render(Arc::new(pdf))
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
            let message = "This edition of ArcForge does not open encrypted PDF files.";
            assert_eq!(open.unwrap_err(), message);
            assert_eq!(attachments.unwrap_err(), message);
            assert_eq!(with_password.unwrap_err(), message);
        }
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
