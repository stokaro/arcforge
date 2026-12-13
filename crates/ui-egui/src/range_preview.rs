//! Hex paging for an original-byte preview. Reads run on the archive worker.

use std::sync::Arc;

use arcforge_core::archive::{
    EntryPreviewRange, EntryPreviewWindow, PREVIEW_WINDOW_BYTES, PreviewRangeIntegrity,
};

pub(super) struct Page {
    pub source: Arc<EntryPreviewRange>,
    pub window: EntryPreviewWindow,
    pub error: Option<String>,
}

impl Page {
    pub fn show(
        &self,
        ui: &mut egui::Ui,
        can_read: bool,
        all_selected: bool,
        mut copy: bool,
    ) -> Option<u64> {
        ui.small(match self.source.integrity() {
            PreviewRangeIntegrity::Partial => "Hex · Partial preview · Checksum unchecked",
            PreviewRangeIntegrity::CompleteUnverified => "Hex · Data not verified",
            PreviewRangeIntegrity::Verified => "Hex · Data verified",
        });
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let page_bytes = PREVIEW_WINDOW_BYTES as u64;
        let current = self.window.offset / page_bytes + 1;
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
            let mut text = String::new();
            for (line, bytes) in self.window.bytes.chunks(16).enumerate() {
                if line != 0 {
                    text.push('\n');
                }
                self.write_line(&mut text, line, bytes);
            }
            ui.ctx().copy_text(text);
        }
        egui::ScrollArea::both()
            .id_salt((
                "preview-byte-window",
                self.window.offset,
                self.source.entry_id(),
            ))
            .show_rows(
                ui,
                ui.text_style_height(&egui::TextStyle::Monospace),
                self.window.bytes.len().div_ceil(16),
                |ui, rows| {
                    for line in rows {
                        let start = line * 16;
                        let end = (start + 16).min(self.window.bytes.len());
                        let mut text = String::with_capacity(80);
                        self.write_line(&mut text, line, &self.window.bytes[start..end]);
                        let mut text = egui::RichText::new(text).monospace();
                        if all_selected {
                            let selection = ui.visuals().selection;
                            text = text
                                .background_color(selection.bg_fill)
                                .color(selection.stroke.color);
                        }
                        ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend));
                    }
                },
            );
        (number != current).then(|| (number - 1) * page_bytes)
    }

    fn write_line(&self, text: &mut String, line: usize, bytes: &[u8]) {
        super::jobs::write_hex_row_at(text, self.window.offset + line as u64 * 16, bytes);
    }
}
