//! A bounded sample of the selected records for the Mac Overview page.

use super::*;

const SHOW: usize = 4;
const SIDE: f32 = 48.0;

struct Item<'a> {
    path: &'a str,
    kind: String,
    size: Option<u64>,
    directory: bool,
    picture: Option<&'a ArchiveEntry>,
}

impl Item<'_> {
    fn parent(&self) -> &str {
        self.path
            .trim_end_matches('/')
            .rsplit_once('/')
            .map_or("", |(folder, _)| folder)
    }
}

impl ArchiveWorkspace {
    /// Overview shares the existing bounded decoder with Icons. Reading
    /// a sample never changes which descendants extraction will include.
    pub(super) fn folder_pictures(&mut self, ui: &mut egui::Ui, document: &PreparedDocument) {
        let Some(folder) = self.selected_folder.as_deref() else {
            return;
        };
        if self.source_changed
            || self.inspector_tab != 0
            || self.selection_count() != 1
            || ui.available_width() < 112.0
        {
            return;
        }
        let examples: Vec<_> = document
            .folder_images(folder, self.applied_list_order.filter(false))
            .take(SHOW)
            .collect();
        if examples.is_empty() {
            return;
        }
        let gap = 6.0;
        let grid = self.applied_view_mode == ViewMode::Icons;
        let side =
            ((ui.available_width() - gap) * 0.5)
                .floor()
                .min(if grid { SIDE } else { 112.0 });
        if !grid {
            if self.thumbnails.is_none() {
                self.thumbnails = thumbnails::Thumbnails::start(ui.ctx());
            }
            if let Some(cache) = &mut self.thumbnails {
                cache.begin(document, side, ui.ctx().pixels_per_point());
            }
        }
        let width = if examples.len() == 1 {
            side
        } else {
            side * 2.0 + gap
        };
        let height = if examples.len() <= 2 {
            side
        } else {
            side * 2.0 + gap
        };
        let area = ui
            .allocate_space(egui::vec2(ui.available_width(), height))
            .1;
        for (index, entry) in examples.iter().enumerate() {
            let origin = egui::pos2(
                area.center().x - width * 0.5 + (index % 2) as f32 * (side + gap),
                area.top() + (index / 2) as f32 * (side + gap),
            );
            let rect = egui::Rect::from_min_size(origin, egui::Vec2::splat(side));
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let painted = self.thumbnails.as_mut().is_some_and(|cache| {
                (!grid || cache.contains(document, entry.id))
                    && cache.paint(ui, rect, document, entry)
            });
            if !painted {
                paint_file_type_icon(
                    &mut self.file_icons,
                    ui,
                    egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(SIDE)),
                    Some(&entry.name.display),
                    None,
                    false,
                    ui.visuals().text_color(),
                );
            }
        }
        if !grid && let Some(cache) = &mut self.thumbnails {
            // These thumbnails are larger than the tiles in Icons.
            cache.finish_with_limit(SHOW);
        }
        ui.vertical_centered(|ui| {
            ui.weak(counted(
                examples.len() as u64,
                "sample image",
                "sample images",
            ));
        });
        ui.add_space(12.0);
    }

    pub(super) const MAX_SELECTION_SUMMARY: usize = 512;
    fn selection_items<'a>(
        &'a self,
        document: &'a PreparedDocument,
    ) -> impl Iterator<Item = Item<'a>> + 'a {
        let folders = self.selected_folders.iter().filter_map(|path| {
            let index = document.folders.binary_search(path).ok()?;
            Some(Item {
                path,
                kind: "Folder".into(),
                size: document.folder_totals[index].known_size(),
                directory: true,
                picture: None,
            })
        });
        let saved = self.selected_entries.iter().filter_map(|id| {
            let entry = document.entry(*id)?;
            let replacement = document.edits.files().replaced.get(id);
            Some(Item {
                path: &entry.name.display,
                kind: entry_kind(entry),
                size: replacement
                    .map(|input| input.size)
                    .or_else(|| entry.recorded_size()),
                directory: entry.is_directory,
                picture: replacement.is_none().then_some(entry),
            })
        });
        let staged = self.selected_staged.iter().filter_map(|path| {
            let index = document
                .staged
                .binary_search_by(|row| row.name.display.cmp(path))
                .ok()?;
            let entry = &document.staged[index];
            Some(Item {
                path,
                kind: entry_kind(entry),
                size: entry.recorded_size(),
                directory: entry.is_directory,
                picture: None,
            })
        });
        folders.chain(saved).chain(staged)
    }

    pub(super) fn selection_overview(&mut self, ui: &mut egui::Ui, document: &PreparedDocument) {
        let count = self.selection_count();
        centered_heading(ui, &format!("{count} Items"));
        ui.add_space(16.0);
        // Keep the summary and path bar on the same budget. Never infer
        // a common folder or type from just the first few records.
        let mut items =
            self.selection_items(document)
                .take(if count <= Self::MAX_SELECTION_SUMMARY {
                    count
                } else {
                    SHOW
                });
        let Some(first) = items.next() else { return };
        let mut kind = Some(first.kind.clone());
        let mut parent = Some(first.parent().to_owned());
        let mut examples = Vec::with_capacity(SHOW);
        for item in std::iter::once(first).chain(items) {
            kind = kind.filter(|kind| *kind == item.kind);
            parent = parent.filter(|parent| *parent == item.parent());
            if examples.len() < SHOW {
                examples.push((
                    bounded_display(
                        item.path
                            .trim_end_matches('/')
                            .rsplit('/')
                            .next()
                            .unwrap_or_default(),
                    ),
                    item.size,
                    item.directory,
                    item.picture.map(|entry| entry.id),
                ));
            }
        }

        if count <= Self::MAX_SELECTION_SUMMARY
            && let Some(common) = parent.as_ref().filter(|path| !path.is_empty())
        {
            ui.vertical_centered(|ui| {
                ui.add(
                    egui::Label::new(egui::RichText::new(bounded_display(common)).weak())
                        .truncate(),
                );
            });
            ui.add_space(16.0);
        }
        // The icon grid owns the same worker while visible. Use only its
        // cached images there, leaving its pending requests in order.
        let grid = self.applied_view_mode == ViewMode::Icons;
        let queue = !self.source_changed && !grid && examples.iter().any(|item| item.3.is_some());
        if queue {
            if self.thumbnails.is_none() {
                self.thumbnails = thumbnails::Thumbnails::start(ui.ctx());
            }
            if let Some(cache) = &mut self.thumbnails {
                cache.begin(document, SIDE, ui.ctx().pixels_per_point());
            }
        }
        let shown = examples.len();
        for (name, size, directory, entry) in examples {
            ui.horizontal(|ui| {
                if ui.available_width() >= 128.0 {
                    let rect = ui.allocate_space(egui::Vec2::splat(SIDE)).1;
                    let painted = entry
                        .filter(|id| !password_prompt::locked(document, *id))
                        .and_then(|id| document.entry(id))
                        .zip(self.thumbnails.as_mut())
                        .is_some_and(|(entry, cache)| {
                            (!grid || cache.contains(document, entry.id))
                                && cache.paint(ui, rect, document, entry)
                        });
                    if !painted {
                        paint_file_type_icon(
                            &mut self.file_icons,
                            ui,
                            rect,
                            (!directory).then_some(name.as_str()),
                            None,
                            false,
                            ui.visuals().text_color(),
                        );
                    }
                }
                ui.vertical(|ui| {
                    ui.add(egui::Label::new(name).truncate());
                    ui.weak(
                        size.map(format_bytes)
                            .unwrap_or_else(|| "Size unknown".into()),
                    );
                });
            });
            ui.add_space(6.0);
        }
        if queue && let Some(cache) = &mut self.thumbnails {
            cache.finish();
        }
        if count > shown {
            ui.weak(format!("{} more", count - shown));
        }
        ui.add_space(14.0);
        if count <= Self::MAX_SELECTION_SUMMARY {
            let bytes = self.current_selection_summary().and_then(|(_, size)| size);
            let folder = match parent.as_deref() {
                None => "Multiple folders".to_owned(),
                Some("") => "Archive root".to_owned(),
                Some(path) => bounded_display(path),
            };
            macos_inspector_card(
                ui,
                &[
                    ("Kind", kind.unwrap_or_else(|| "Multiple kinds".into())),
                    ("Size", bytes.unwrap_or_else(|| "Unknown".into())),
                    ("In folder", folder),
                ],
            );
            // Preparing a document indexes AppleDouble names off the UI
            // thread. Check the selection, independent of the focused row.
            let snapshot = &document.snapshot;
            if snapshot.apple_double_indexed()
                && snapshot.has_apple_double()
                && (self.selected_entries.iter().any(|&id| {
                    !snapshot.apple_double_describing(id).is_empty()
                        || snapshot.apple_double_member(id).is_some()
                }) || self
                    .selected_folders
                    .iter()
                    .any(|path| !snapshot.apple_double_describing_folder(path).is_empty()))
            {
                ui.add_space(10.0);
                ui.weak("Select one item to see its macOS metadata.");
            }
        }
    }
}
