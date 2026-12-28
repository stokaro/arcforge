//! Bounded previews and original-byte paging. All entry reads run on the archive worker.

use std::sync::Arc;

use arcforge_core::archive::{
    EntryPreviewPage, EntryPreviewRange, PREVIEW_WINDOW_BYTES, PreviewRangeIntegrity,
};

pub(super) struct Page {
    pub source: Arc<EntryPreviewRange>,
    pub content: EntryPreviewPage,
    pub raster: Option<uturis_picture::Format>,
    #[cfg(target_os = "macos")]
    pub pdf: bool,
    pub image: Option<Result<super::preview_image::Decoded, String>>,
    pub error: Option<String>,
}

impl Page {
    pub fn show_tabs(
        ui: &mut egui::Ui,
        visual: Option<&str>,
        image: &mut bool,
        hex: &mut bool,
    ) -> bool {
        let mut requested_image = false;
        ui.horizontal(|ui| {
            if let Some(label) = visual
                && ui.selectable_label(*image, label).clicked()
            {
                requested_image = true;
                *image = true;
            }
            if ui
                .selectable_label(!*image && !*hex, "Text (UTF-8)")
                .clicked()
            {
                *image = false;
                *hex = false;
            }
            if ui.selectable_label(!*image && *hex, "Hex").clicked() {
                *image = false;
                *hex = true;
            }
        });
        requested_image
    }

    pub fn integrity_label(&self) -> &'static str {
        match self.source.integrity() {
            PreviewRangeIntegrity::Partial => "Partial preview · Checksum unchecked",
            PreviewRangeIntegrity::CompleteUnverified => "Data not verified",
            PreviewRangeIntegrity::Verified => "Data verified",
        }
    }

    pub fn show_status(&self, ui: &mut egui::Ui) {
        ui.small(self.integrity_label());
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }

    pub fn show_bytes(
        &self,
        ui: &mut egui::Ui,
        can_read: bool,
        hex: bool,
        all_selected: bool,
        mut copy: bool,
    ) -> Option<u64> {
        if !hex && self.content.text_lossy {
            ui.small("Invalid UTF-8 appears as �.");
        }
        let page_bytes = PREVIEW_WINDOW_BYTES as u64;
        let current = self.content.window.offset / page_bytes + 1;
        let last = self.source.size().div_ceil(page_bytes).max(1);
        let mut number = current;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(can_read && current > 1, egui::Button::new("Previous"))
                .clicked()
            {
                number -= 1;
            }
            ui.add_enabled(
                can_read,
                egui::DragValue::new(&mut number)
                    .range(1..=last)
                    .prefix("Page ")
                    .suffix(format!(" of {last}")),
            );
            if ui
                .add_enabled(can_read && current < last, egui::Button::new("Next"))
                .clicked()
            {
                number = number.saturating_add(1).min(last);
            }
            copy |= ui.button("Copy Page").clicked();
        });
        if copy {
            let text = if hex {
                let mut text = String::new();
                for (line, bytes) in self.content.window.bytes.chunks(16).enumerate() {
                    if line != 0 {
                        text.push('\n');
                    }
                    self.write_line(&mut text, line, bytes);
                }
                text
            } else {
                self.content.text.clone()
            };
            ui.ctx().copy_text(text);
        }
        if hex {
            self.show_hex(ui, all_selected);
        } else {
            egui::ScrollArea::vertical()
                .id_salt((
                    "preview-text-window",
                    self.content.window.offset,
                    self.source.entry_id(),
                ))
                .show(ui, |ui| {
                    let text = paged_text_style(ui, self.content.text.as_str(), all_selected);
                    ui.label(text);
                });
        }
        (number != current).then(|| (number - 1) * page_bytes)
    }

    fn show_hex(&self, ui: &mut egui::Ui, all_selected: bool) {
        let bytes = &self.content.window.bytes;
        egui::ScrollArea::both()
            .id_salt((
                "preview-byte-window",
                self.content.window.offset,
                self.source.entry_id(),
            ))
            .show_rows(
                ui,
                ui.text_style_height(&egui::TextStyle::Monospace),
                bytes.len().div_ceil(16),
                |ui, rows| {
                    for line in rows {
                        let start = line * 16;
                        let end = (start + 16).min(bytes.len());
                        let mut text = String::with_capacity(80);
                        self.write_line(&mut text, line, &bytes[start..end]);
                        ui.add(
                            egui::Label::new(paged_text_style(ui, text, all_selected))
                                .wrap_mode(egui::TextWrapMode::Extend),
                        );
                    }
                },
            );
    }

    fn write_line(&self, text: &mut String, line: usize, bytes: &[u8]) {
        super::jobs::write_hex_row_at(text, self.content.window.offset + line as u64 * 16, bytes);
    }
}

fn paged_text_style(ui: &egui::Ui, text: impl Into<String>, selected: bool) -> egui::RichText {
    let text = egui::RichText::new(text).monospace();
    if selected {
        let selection = ui.visuals().selection;
        text.background_color(selection.bg_fill)
            .color(selection.stroke.color)
    } else {
        text
    }
}
