//! Mac Inspector byte presentation. A window opened from Hex borrows the
//! verified preview and leaves the original Overview choice intact.

use std::fmt::Write as _;
use std::sync::{Arc, Weak, mpsc};

use super::{
    ArchiveWorkspace, EntryId, NativeControl, PendingHexCopy, PreparedDocument, PreviewDisplay,
    appearance::ContrastScroll, jobs, preview_row_page, preview_summary, quiet_color, side_pane,
};

#[derive(Default)]
pub(super) struct InspectorHex {
    requested: Option<(u64, EntryId)>,
    previous: Option<Representation>,
    pub(super) control: Option<egui::Rect>,
    pub(super) copy: Option<CopyRequest>,
    page: usize,
}

pub(super) struct CopyRequest {
    selection: (u64, EntryId),
    payload: Weak<Vec<u8>>,
    worker: PendingHexCopy,
}

impl InspectorHex {
    pub(super) fn clear_payload(&mut self) {
        self.control = None;
        self.copy = None;
        self.page = 0;
    }
}

struct Representation {
    hex: bool,
    visual: bool,
}

impl ArchiveWorkspace {
    fn hex_inspector_visible(&self) -> bool {
        self.uses_native_inspector_tabs() && self.show_inspector && self.inspector_tab == 2
    }

    pub(super) fn begin_inspector_preview(&mut self) {
        self.inspector_hex.copy = None;
        self.inspector_hex.requested = self.preview_window.filter(|_| self.hex_inspector_visible());
        self.inspector_hex.previous = None;
    }

    // The automatic read can finish after Space. Apply the choice once, to
    // the member that opened the window, without starting a second read.
    pub(super) fn apply_inspector_hex(&mut self) -> bool {
        let Some(preview) = &self.preview else {
            return false;
        };
        let key = (self.generation, preview.preview.entry_id);
        if self.inspector_hex.requested != Some(key) || self.preview_window != Some(key) {
            return false;
        }
        self.inspector_hex.previous = Some(Representation {
            hex: self.preview_hex,
            visual: self.preview_show_image,
        });
        self.preview_hex = true;
        self.preview_show_image = false;
        true
    }

    pub(super) fn restore_before_hex(&mut self) {
        let requested = self.inspector_hex.requested.take();
        if let Some(previous) = self.inspector_hex.previous.take()
            && let Some(preview) = &self.preview
            && requested == Some((self.generation, preview.preview.entry_id))
        {
            self.preview_hex = previous.hex;
            self.preview_show_image = previous.visual;
        }
    }

    /// Bounds of the AppKit Copy All Hex button in document coordinates.
    pub fn native_hex_copy_control(&self) -> Option<egui::Rect> {
        self.inspector_hex.control
    }

    fn eligible_hex_bytes(&self) -> Option<&Arc<Vec<u8>>> {
        let payload = &self.preview.as_ref()?.preview;
        (self.hex_inspector_visible()
            && !self.source_changed
            && self.selected == Some(payload.entry_id)
            && self.selection_count() == 1
            && !payload.bytes.is_empty()
            && payload.bytes.len() <= jobs::DESKTOP_PREVIEW_BYTES as usize)
            .then_some(&payload.bytes)
    }

    pub(super) fn copy_inspector_hex(&mut self, context: &egui::Context) {
        let Some(bytes) = self.eligible_hex_bytes() else {
            return;
        };
        let selection = (
            self.generation,
            self.selected.expect("eligible selected file"),
        );
        let payload = Arc::downgrade(bytes);
        let bytes = Arc::clone(bytes);
        self.inspector_hex.copy = None;
        self.preview_hex_copy = None;
        if let Some(worker) = PendingHexCopy::start(bytes, context, self.help.desktop.as_deref()) {
            self.inspector_hex.copy = Some(CopyRequest {
                selection,
                payload,
                worker,
            });
        } else {
            self.status = "Could not prepare Hex for copying.".into();
        }
    }

    pub(super) fn poll_inspector_hex_copy(&mut self, context: &egui::Context) {
        let Some(request) = self.inspector_hex.copy.take() else {
            return;
        };
        let Some(bytes) = self.eligible_hex_bytes() else {
            return;
        };
        if self.generation != request.selection.0
            || self.selected != Some(request.selection.1)
            || request.payload.as_ptr() != Arc::as_ptr(bytes)
        {
            return;
        }
        match request.worker.text.try_recv() {
            Ok(text) => {
                if let Some(desktop) = self.help.desktop.as_deref()
                    && let Some(copied) = request.worker.publish(desktop, &text)
                {
                    self.show_copy_notice(
                        context,
                        copied,
                        ("All Hex rows copied.", "Hex copied"),
                        ("Could not copy Hex.", "Copy failed"),
                    );
                }
            }
            Err(mpsc::TryRecvError::Empty) => self.inspector_hex.copy = Some(request),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.status = "Could not prepare Hex for copying.".into();
            }
        }
    }

    pub(super) fn show_inspector_hex(&mut self, ui: &mut egui::Ui, document: &PreparedDocument) {
        if self.selection_count() > 1 {
            ui.weak("Select one file to see its bytes.");
            return;
        }
        if let Some(entry) = self.selected_preview_entry(document) {
            self.inspector_file_heading(ui, entry, !self.source_changed);
        }
        let Some(preview) = self.preview.as_ref().filter(|preview| {
            !self.source_changed && self.selected == Some(preview.preview.entry_id)
        }) else {
            self.inspector_file_preview(ui, document, PreviewDisplay::Hex);
            return;
        };
        let eligible = self.eligible_hex_bytes().is_some();
        let bytes = &preview.preview.bytes;
        ui.label(
            egui::RichText::new(preview_summary(&preview.preview))
                .small()
                .color(quiet_color(ui)),
        );
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new("Offset    Bytes")
                .monospace()
                .color(quiet_color(ui)),
        );
        super::horizontal_hairline(ui);
        // The narrow Inspector uses eight bytes per line. The separate
        // window and clipboard retain the sixteen-byte rows and ASCII.
        let page = preview_row_page(ui, bytes.len().div_ceil(8), &mut self.inspector_hex.page);
        let reserve = if eligible { 38.0 } else { 0.0 };
        let style = ui.style().clone();
        side_pane::macos_pane_scroll_style(ui, self.native_pane_scrollbars_always_visible);
        egui::ScrollArea::both()
            .id_salt((
                "inspector-hex",
                self.generation,
                preview.preview.entry_id,
                page.start,
            ))
            .auto_shrink([false, false])
            .max_height((ui.available_height() - reserve).max(0.0))
            .show_rows_contrasted(
                ui,
                ui.text_style_height(&egui::TextStyle::Monospace),
                page.len(),
                |ui, rows| {
                    ui.set_style(style.clone());
                    for index in rows {
                        let offset = (page.start + index) * 8;
                        let mut row = format!("{offset:08x} ");
                        for byte in &bytes[offset..(offset + 8).min(bytes.len())] {
                            write!(row, " {byte:02x}").expect("writing to a String");
                        }
                        ui.add(
                            egui::Label::new(egui::RichText::new(row).monospace())
                                .wrap_mode(egui::TextWrapMode::Extend),
                        );
                    }
                },
            );
        ui.set_style(style);
        if eligible {
            ui.add_space(4.0);
            let (bounds, _) = ui.allocate_exact_size(egui::vec2(116.0, 26.0), egui::Sense::hover());
            if ui.clip_rect().contains_rect(bounds) {
                self.inspector_hex.control = Some(bounds);
                self.native_stop(ui, NativeControl::InspectorHexCopy, bounds);
            }
        }
    }
}
