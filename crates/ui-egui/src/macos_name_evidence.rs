//! Read-only evidence from the source record. A staged path belongs to the
//! projected document and must never be shown as the saved name.

use super::{
    ArchiveEntry, ArchiveWorkspace, EntryId, NameProvenance, NativeControl, PreparedDocument,
    appearance::ContrastScroll, escape_display, horizontal_hairline, quiet_color, typography,
};

#[derive(Default)]
pub(super) struct Disclosure {
    expanded: Option<(u64, EntryId)>,
    control: Option<(egui::Rect, bool)>,
    encoding: Option<egui::Rect>,
}

impl Disclosure {
    pub(super) fn clear_controls(&mut self) {
        self.control = None;
        self.encoding = None;
    }
}

impl ArchiveWorkspace {
    /// AppKit draws the disclosure triangle and the button that opens the
    /// same interpretation review as Shift-Command-E.
    pub fn native_metadata_control(&self) -> Option<(egui::Rect, bool)> {
        self.name_evidence.control
    }

    pub fn native_encoding_control(&self) -> Option<egui::Rect> {
        self.name_evidence.encoding
    }

    pub(super) fn toggle_name_evidence(&mut self, context: &egui::Context) {
        let Some(id) = self.selected else { return };
        if !self.show_inspector
            || self.inspector_tab != 1
            || self.source_changed
            || self.selection_count() != 1
            || self.name_evidence.control.is_none()
        {
            return;
        }
        let key = (self.generation, id);
        self.name_evidence.expanded = (self.name_evidence.expanded != Some(key)).then_some(key);
        context.request_repaint();
    }

    pub(super) fn show_name_evidence(
        &mut self,
        ui: &mut egui::Ui,
        document: &PreparedDocument,
        entry: &ArchiveEntry,
    ) {
        let Some(saved) = document.source.entry(entry.id) else {
            return;
        };
        let expanded = self.name_evidence.expanded == Some((self.generation, entry.id));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (bounds, _) = ui.allocate_exact_size(egui::vec2(20.0, 22.0), egui::Sense::hover());
            if self.scrolling_native_stop(ui, NativeControl::InspectorMetadata, bounds) {
                self.name_evidence.control = Some((bounds, expanded));
            }
            ui.add(
                egui::Label::new(
                    egui::RichText::new("Filename and Archive Metadata")
                        .font(typography::semibold(typography::INSPECTOR_SECTION)),
                )
                .wrap(),
            );
        });
        if expanded {
            let source = document.source.capabilities();
            let stream = source.provider == arcforge_core::archive::stream::STREAM_PROVIDER;
            let provider_name = saved.name.provenance == NameProvenance::SourceName;
            let title = if stream {
                "Derived path"
            } else if provider_name {
                "Provider path"
            } else {
                "Saved path"
            };
            ui.add_space(6.0);
            ui.label(egui::RichText::new(title).small().color(quiet_color(ui)));
            show_path(ui, saved);
            // A stream's raw_name_hex is generated from its payload label.
            // It can change just by renaming the file in Finder.
            if stream {
                ui.weak("This path comes from the compressed file’s name.");
            } else if !saved.raw_name_hex.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(if provider_name {
                        "Provider filename bytes"
                    } else {
                        "Original filename bytes"
                    })
                    .small()
                    .color(quiet_color(ui)),
                );
                show_bytes(ui, ("name-bytes", entry.id), &saved.raw_name_hex);
                if source.format.id.starts_with("zip")
                    && !saved.raw_local_name_hex.is_empty()
                    && saved.raw_local_name_hex != saved.raw_name_hex
                {
                    ui.label(
                        egui::RichText::new("Local header filename bytes")
                            .small()
                            .color(quiet_color(ui)),
                    );
                    show_bytes(
                        ui,
                        ("local-name-bytes", entry.id),
                        &saved.raw_local_name_hex,
                    );
                }
            } else {
                ui.weak("No filename bytes recorded.");
            }
            if self.toolbar_state().can_filename_encoding {
                ui.add_space(8.0);
                let (bounds, _) =
                    ui.allocate_exact_size(egui::vec2(164.0, 26.0), egui::Sense::hover());
                if self.scrolling_native_stop(ui, NativeControl::InspectorEncoding, bounds) {
                    self.name_evidence.encoding = Some(bounds);
                }
            }
        }
        ui.add_space(12.0);
        horizontal_hairline(ui);
        ui.add_space(12.0);
    }
}

// Bound layout work to the visible rows without cutting off the saved suffix.
fn show_path(ui: &mut egui::Ui, saved: &ArchiveEntry) {
    const WIDTH: usize = 32;
    let path = &saved.name.display;
    if path.len() <= WIDTH * 3 {
        ui.label(saved.name.shown());
        return;
    }
    egui::ScrollArea::both()
        .id_salt(("saved-path", saved.id))
        .max_height(90.0)
        .show_rows_contrasted(
            ui,
            ui.text_style_height(&egui::TextStyle::Body),
            path.len().div_ceil(WIDTH),
            |ui, rows| {
                for row in rows {
                    let start = path.floor_char_boundary(row * WIDTH);
                    let end = path.floor_char_boundary(((row + 1) * WIDTH).min(path.len()));
                    let part = &path[start..end];
                    let text = if saved.name.provenance == NameProvenance::EscapedBytes {
                        part.to_owned()
                    } else {
                        escape_display(part)
                    };
                    ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend));
                }
            },
        );
}

// Keep the full name reachable without formatting an entire long path on
// every frame. Each pair of source hex digits represents one recorded byte.
fn show_bytes(ui: &mut egui::Ui, id: (&str, EntryId), hex: &str) {
    const DIGITS: usize = 20;
    egui::ScrollArea::both()
        .id_salt(id)
        .max_height(100.0)
        .show_rows_contrasted(
            ui,
            ui.text_style_height(&egui::TextStyle::Monospace),
            hex.len().div_ceil(DIGITS),
            |ui, rows| {
                for row in rows {
                    let first = row * DIGITS;
                    let digits = &hex.as_bytes()[first..(first + DIGITS).min(hex.len())];
                    let mut line = String::with_capacity(30);
                    for (offset, pair) in digits.chunks(2).enumerate() {
                        if offset > 0 {
                            line.push(' ');
                        }
                        line.extend(
                            pair.iter()
                                .map(|digit| char::from(digit.to_ascii_uppercase())),
                        );
                    }
                    ui.add(
                        egui::Label::new(egui::RichText::new(line).monospace())
                            .wrap_mode(egui::TextWrapMode::Extend),
                    );
                }
            },
        );
}
