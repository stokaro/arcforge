//! The Rendered view of HTML and Markdown previews (#330).
//!
//! The document was parsed off the UI thread into blocks of styled runs
//! (`arcforge_core::formatted`). Only the blocks in view are laid out: the
//! others take the height they had at this width, or an estimate until they
//! have been seen. Links and image sources show their target on hover and
//! are never opened or loaded.

use std::sync::Arc;

use arcforge_core::formatted::{Block, Content, FormattedDocument, Run, Stop, marker_text};
use egui::text::{LayoutJob, TextFormat};
use egui::text_selection::LabelSelectionState;

use super::typography;

/// Horizontal step of one list level and one quote level.
const LIST_INDENT: f32 = 18.0;
const QUOTE_INDENT: f32 = 14.0;
/// Room for a list marker, wide enough for "999."
const MARKER_WIDTH: f32 = 26.0;
/// egui draws italics by slanting the glyphs, whose tops move right by a
/// quarter of their height, about 0.2 em, over the space after them.
/// Upright text after italic text starts this much later, as an italic
/// correction does in typesetting: not after an italic space, and not
/// before a period or comma, which sit below the slanted top.
const ITALIC_CORRECTION: f32 = 0.15;

/// Block heights measured at one width and text size.
#[derive(Default)]
pub(super) struct Layout {
    key: Option<(usize, u32, u32)>,
    heights: Vec<f32>,
}

impl Layout {
    fn prepare(&mut self, document: &Arc<FormattedDocument>, width: f32, body: f32) {
        let key = (
            Arc::as_ptr(document) as usize,
            width.to_bits(),
            body.to_bits(),
        );
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        let characters_per_line = (width / (body * 0.5)).max(8.0);
        let line = body * 1.35;
        self.heights = document
            .blocks
            .iter()
            .map(|block| {
                let characters: usize = match &block.content {
                    Content::Paragraph(runs)
                    | Content::Heading { runs, .. }
                    | Content::Item { runs, .. } => runs.iter().map(|run| run.text.len()).sum(),
                    Content::Code(code) => {
                        return (code.lines().count().max(1) as f32 + 1.0) * line;
                    }
                    Content::Rule => return line,
                    Content::Table(rows) => return (rows.len() as f32 + 1.0) * line,
                };
                ((characters as f32 / characters_per_line).ceil().max(1.0) + 0.5) * line
            })
            .collect();
    }
}

/// Show the document in a vertical scroll area that fills the space left.
pub(super) fn show(
    ui: &mut egui::Ui,
    id: impl egui::AsIdSalt,
    document: &Arc<FormattedDocument>,
    layout: &mut Layout,
    selected_all: bool,
) {
    let body = egui::TextStyle::Body.resolve(ui.style()).size;
    egui::ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, false])
        .show_viewport(ui, |ui, viewport| {
            let width = ui.available_width().max(80.0);
            layout.prepare(document, width, body);
            let total: f32 = layout.heights.iter().sum::<f32>() + footer_height(ui, document);
            let (_, content) = ui.allocate_space(egui::vec2(width, total));
            let margin = viewport.height();
            let mut top = 0.0;
            let mut changed = false;
            for (index, block) in document.blocks.iter().enumerate() {
                let height = layout.heights[index];
                if top + height >= viewport.min.y - margin && top <= viewport.max.y + margin {
                    let rect = egui::Rect::from_min_size(
                        content.min + egui::vec2(0.0, top),
                        egui::vec2(width, f32::INFINITY),
                    );
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .id_salt(("formatted-block", index))
                            .max_rect(rect)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    show_block(&mut child, block, body, selected_all);
                    let measured = child.min_rect().height() + body * 0.6;
                    if (measured - height).abs() > 0.5 {
                        layout.heights[index] = measured;
                        changed = true;
                    }
                }
                top += layout.heights[index];
            }
            if let Some(stop) = document.stopped {
                let rect = egui::Rect::from_min_size(
                    content.min + egui::vec2(0.0, top),
                    egui::vec2(width, footer_height(ui, document)),
                );
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                child.weak(match stop {
                    Stop::Blocks => {
                        "The rendered view ends here: the document has too many blocks. \
                         Text shows the whole preview."
                    }
                    Stop::Text => {
                        "The rendered view ends here: the document has too much text. \
                         Text shows the whole preview."
                    }
                });
            }
            if changed {
                ui.ctx().request_repaint();
            }
        });
}

fn footer_height(ui: &egui::Ui, document: &FormattedDocument) -> f32 {
    if document.stopped.is_some() {
        ui.text_style_height(&egui::TextStyle::Body) * 3.0
    } else {
        0.0
    }
}

fn show_block(ui: &mut egui::Ui, block: &Block, body: f32, selected_all: bool) {
    let quote = f32::from(block.quote) * QUOTE_INDENT;
    let indent = quote + f32::from(block.list) * LIST_INDENT;
    let top = ui.cursor().min.y;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(indent);
        ui.vertical(|ui| match &block.content {
            Content::Paragraph(runs) => {
                show_runs(ui, runs, typography::regular(body), selected_all);
            }
            Content::Heading { level, runs } => {
                let scale = match level {
                    1 => 1.7,
                    2 => 1.45,
                    3 => 1.25,
                    4 => 1.1,
                    _ => 1.0,
                };
                show_runs(ui, runs, typography::semibold(body * scale), selected_all);
            }
            Content::Item { marker, runs } => {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let font = typography::regular(body);
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(MARKER_WIDTH, ui.text_style_height(&egui::TextStyle::Body)),
                        egui::Sense::hover(),
                    );
                    ui.painter().text(
                        rect.right_top() - egui::vec2(6.0, 0.0),
                        egui::Align2::RIGHT_TOP,
                        marker_text(*marker),
                        font.clone(),
                        ui.visuals().text_color(),
                    );
                    ui.vertical(|ui| show_runs(ui, runs, font, selected_all));
                });
            }
            Content::Code(code) => {
                egui::Frame::NONE
                    .fill(ui.visuals().faint_bg_color)
                    .corner_radius(4.0)
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        egui::ScrollArea::horizontal()
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                let mut job = LayoutJob::default();
                                job.append(
                                    code,
                                    0.0,
                                    TextFormat::simple(
                                        egui::TextStyle::Monospace.resolve(ui.style()),
                                        text_color(ui, selected_all),
                                    ),
                                );
                                highlight_all(ui, &mut job, selected_all);
                                ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend));
                            });
                    });
            }
            Content::Rule => {
                ui.add_space(body * 0.4);
                ui.separator();
            }
            Content::Table(rows) => {
                egui::ScrollArea::horizontal()
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        egui::Grid::new(ui.scope_id().with("table"))
                            .striped(true)
                            .spacing(egui::vec2(16.0, 4.0))
                            .show(ui, |ui| {
                                for row in rows {
                                    let font = if row.header {
                                        typography::semibold(body)
                                    } else {
                                        typography::regular(body)
                                    };
                                    for cell in &row.cells {
                                        show_runs_unwrapped(ui, cell, font.clone(), selected_all);
                                    }
                                    ui.end_row();
                                }
                            });
                    });
            }
        });
    });
    if block.quote > 0 {
        let bottom = ui.min_rect().bottom();
        let stroke = egui::Stroke::new(3.0, ui.visuals().widgets.noninteractive.bg_stroke.color);
        for level in 0..block.quote {
            let x = ui.min_rect().left() + f32::from(level) * QUOTE_INDENT + 3.0;
            ui.painter().vline(x, top..=bottom, stroke);
        }
    }
}

fn text_color(ui: &egui::Ui, selected_all: bool) -> egui::Color32 {
    if selected_all {
        ui.visuals().selection.stroke.color
    } else {
        ui.visuals().text_color()
    }
}

fn highlight_all(ui: &egui::Ui, job: &mut LayoutJob, selected_all: bool) {
    if selected_all {
        for section in &mut job.sections {
            section.format.background = ui.visuals().selection.bg_fill;
            section.format.color = ui.visuals().selection.stroke.color;
        }
    }
}

/// The layout of a block's runs and, for each run, its character range.
fn job(
    ui: &egui::Ui,
    runs: &[Run],
    font: egui::FontId,
    selected_all: bool,
) -> (LayoutJob, Vec<std::ops::Range<usize>>) {
    let mut job = LayoutJob::default();
    let mut ranges = Vec::with_capacity(runs.len());
    let mut characters = 0;
    let mut after_italic = false;
    let visuals = ui.visuals();
    for run in runs {
        let mut format = TextFormat::simple(font.clone(), visuals.text_color());
        if run.style.bold {
            format.font_id = typography::semibold(font.size);
        }
        if run.style.code {
            format.font_id = egui::FontId::monospace(font.size * 0.92);
            format.background = visuals.faint_bg_color;
        }
        format.italics = run.style.italic;
        if run.style.strike {
            format.strikethrough = egui::Stroke::new(1.0, format.color);
        }
        if run.style.underline {
            format.underline = egui::Stroke::new(1.0, format.color);
        }
        if run.style.image {
            format.color = visuals.weak_text_color();
            format.italics = true;
        } else if run.link.is_some() {
            format.color = visuals.hyperlink_color;
            format.underline = egui::Stroke::new(1.0, visuals.hyperlink_color);
        }
        let correction = if after_italic && !format.italics && !run.text.starts_with(['.', ',']) {
            ITALIC_CORRECTION * font.size
        } else {
            0.0
        };
        after_italic = format.italics
            && run
                .text
                .chars()
                .last()
                .is_some_and(|last| !last.is_whitespace());
        job.append(&run.text, correction, format);
        let length = run.text.chars().count();
        ranges.push(characters..characters + length);
        characters += length;
    }
    highlight_all(ui, &mut job, selected_all);
    (job, ranges)
}

fn show_runs(ui: &mut egui::Ui, runs: &[Run], font: egui::FontId, selected_all: bool) {
    let (job, ranges) = job(ui, runs, font, selected_all);
    let label = egui::Label::new(job).wrap_mode(egui::TextWrapMode::Wrap);
    paint_with_targets(ui, label, runs, &ranges, selected_all);
}

fn show_runs_unwrapped(ui: &mut egui::Ui, runs: &[Run], font: egui::FontId, selected_all: bool) {
    let (job, ranges) = job(ui, runs, font, selected_all);
    let label = egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend);
    paint_with_targets(ui, label, runs, &ranges, selected_all);
}

/// Paint a selectable label and show the target of the link or image under
/// the pointer.
fn paint_with_targets(
    ui: &mut egui::Ui,
    label: egui::Label,
    runs: &[Run],
    ranges: &[std::ops::Range<usize>],
    selected_all: bool,
) {
    let (position, galley, response) = label.selectable(!selected_all).layout_in_ui(ui);
    // Custom selection painting bypasses the label widget's accessibility
    // information. Describe just the visible runs, including inert link text.
    #[cfg(target_os = "macos")]
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), galley.text())
    });
    let hovered = response.hover_pos().and_then(|pointer| {
        let index = galley.cursor_from_pos(pointer - position).index.0;
        ranges
            .iter()
            .position(|range| range.contains(&index))
            .and_then(|run| runs[run].link.as_deref())
    });
    if ui.is_rect_visible(response.rect) {
        if selected_all {
            ui.painter()
                .galley(position, galley, ui.visuals().text_color());
        } else {
            LabelSelectionState::label_text_selection(
                ui,
                &response,
                position,
                galley,
                ui.visuals().text_color(),
                egui::Stroke::NONE,
            );
        }
    }
    if let Some(target) = hovered {
        response.on_hover_text_at_pointer(target);
    }
}

#[cfg(test)]
mod tests {
    use arcforge_core::formatted::{Run, Style};

    fn run(text: &str, italic: bool) -> Run {
        Run {
            text: text.into(),
            style: Style {
                italic,
                ..Style::default()
            },
            link: None,
        }
    }

    /// egui slants italic glyphs by moving their tops right, over the
    /// space that follows; upright text after italic text keeps a normal
    /// gap ("*battery* and" read as "batteryand").
    #[test]
    fn upright_text_after_italic_text_keeps_its_space() {
        let context = egui::Context::default();
        let mut spaces = Vec::new();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            for runs in [
                vec![run("battery", true), run(" and", false)],
                vec![run("battery", false), run(" and", false)],
                vec![run("battery", true), run(" and", true)],
                vec![run("battery", false), run(" and", true)],
                vec![run("battery", true), run(", and", false)],
                vec![run("battery ", true), run("and", false)],
            ] {
                let (job, _) = super::job(ui, &runs, egui::FontId::proportional(13.0), false);
                // egui joins sections of one format.
                spaces.push(
                    job.sections
                        .get(1)
                        .map_or(0.0, |section| section.leading_space),
                );
            }
        });
        output.textures_delta.clear();
        assert!(spaces[0] >= 13.0 * 0.1, "{spaces:?}");
        assert_eq!(spaces[1..], [0.0, 0.0, 0.0, 0.0, 0.0]);
    }
}
