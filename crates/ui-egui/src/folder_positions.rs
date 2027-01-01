//! macOS command and path navigation within a single archive level.

use std::collections::VecDeque;

use arcforge_core::archive::nesting::HISTORY_STEPS;

use super::{ArchiveWorkspace, RowKey, ViewMode, columns, row_is};

#[derive(Clone)]
pub(super) enum Movement {
    Visit,
    /// Archive Test has already selected records at the destination.
    Reveal,
    Step {
        back: bool,
        context: egui::Context,
    },
}

/// A visit owns one lead, never a copy of the selection or a preview.
/// The same folder can occur several times with different leads.
struct Position {
    lead: Option<RowKey>,
    selected: bool,
    index: Option<usize>,
    mode: ViewMode,
    order: columns::Order,
    large: bool,
    columns: usize,
    offset: f32,
}

#[derive(Default)]
pub(super) struct Positions {
    steps: VecDeque<Option<Position>>,
    table: Option<TableScroll>,
    pub(super) offset: f32,
    pub(super) restore: Option<f32>,
    pub(super) grid: Option<(usize, usize)>,
}

// A taller window can force the last page up. Keep the requested offset
// separate from the one the scroller can actually display in this Space.
struct TableScroll {
    height: f32,
    content: f32,
    requested: f32,
}

impl Positions {
    pub(super) fn reset_table(&mut self) {
        self.table = None;
    }

    pub(super) fn observe_table(&mut self, height: f32, content: f32, offset: f32) {
        let limit = (content - height).max(0.0);
        // A manual scroll away from the limit supersedes the earlier position.
        if let Some(last) = &mut self.table
            && last.content == content
        {
            if offset != last.requested.min(limit) {
                last.requested = offset;
            }
            last.height = height;
        } else {
            self.table = Some(TableScroll {
                height,
                content,
                requested: offset,
            });
        }
        self.offset = offset;
    }
}

impl ArchiveWorkspace {
    pub(super) fn table_offset(&mut self, height: f32, row_height: f32) -> Option<f32> {
        if let Some(offset) = self.positions.restore.take() {
            self.positions.reset_table();
            return Some(offset);
        }
        let last = self.positions.table.as_ref()?;
        if height >= last.height {
            return None;
        }
        let current = self.positions.offset;
        let target = last.requested.min((last.content - height).max(0.0));
        // Clicking a newly exposed row changes the lead without scrolling.
        // Look only in the old viewport. Never chase a selection that the
        // user had already scrolled out of view.
        if let Some(key) = self.keyboard_row_key()
            && let Some(doc) = self.document.as_ref()
            && let Some(index) = self.visible_rows.clone().find(|&index| {
                self.rows
                    .get(index)
                    .is_some_and(|row| row_is(doc, *row, &key))
            })
        {
            let top = index as f32 * row_height;
            let middle = top + row_height * 0.5;
            if (current..current + last.height).contains(&middle)
                && !(target..target + height).contains(&middle)
            {
                return Some(current.max(top + row_height - height).min(top));
            }
        }
        (target != current).then_some(target)
    }

    /// Called only after the filter ticket won, while the old rows and
    /// selection still belong to the folder we are about to leave.
    pub(super) fn record_departure(&mut self, movement: &Movement, folder: &Option<String>) {
        let index = self.history.index();
        let position = (!matches!(movement, Movement::Reveal)
            && self.applied_query.is_empty()
            && !self.applied_show_changes)
            .then(|| {
                let lead = self.keyboard_row_key();
                Position {
                    selected: lead.as_ref().is_some_and(|key| self.row_selected(key)),
                    lead,
                    index: self
                        .document
                        .as_ref()
                        .and_then(|doc| self.keyboard_row_index(doc)),
                    mode: self.applied_view_mode,
                    order: self.applied_list_order,
                    large: self.large_list_icons,
                    columns: self.icon_columns,
                    offset: self.positions.offset,
                }
            });
        let steps = &mut self.positions.steps;
        if steps.len() <= index {
            steps.resize_with(index + 1, || None);
        }
        steps[index] = position;
        match movement {
            Movement::Visit | Movement::Reveal => {
                steps.truncate(index + 1);
                if steps.len() == HISTORY_STEPS {
                    steps.pop_front();
                }
                self.history.visit(folder.clone());
                self.levels.visited();
            }
            Movement::Step { back, .. } => {
                self.history.step(*back);
            }
        }
        // Columns keeps the parent lane visible beside a newly opened
        // folder. Other views start a new visit without a selection.
        let keep_lane = matches!(movement, Movement::Visit)
            && self.applied_view_mode == ViewMode::Columns
            && self.selected_folder == *folder;
        if !matches!(movement, Movement::Reveal) && !keep_lane {
            self.clear_selection();
        }
        self.visible_rows = 0..0;
        self.positions.restore = None;
        self.positions.grid = None;
    }

    /// The new rows are authoritative. A closed branch, deleted record
    /// or hidden item cannot transfer selection to its old row number.
    pub(super) fn restore_visit(&mut self, movement: Movement) {
        if self.applied_view_mode != ViewMode::Columns {
            self.positions.offset = 0.0;
            self.positions.restore = Some(0.0);
        }
        let Movement::Step { context, .. } = movement else {
            return;
        };
        if !self.applied_query.is_empty() || self.applied_show_changes || self.source_changed {
            return;
        }
        let Some(Some(saved)) = self.positions.steps.get(self.history.index()) else {
            return;
        };
        let row = saved.lead.as_ref().and_then(|key| {
            let doc = self.document.as_ref()?;
            self.rows.iter().position(|row| row_is(doc, *row, key))
        });
        if saved.mode == self.applied_view_mode
            && saved.order == self.applied_list_order
            && saved.large == self.large_list_icons
            && saved.index == row
            && saved.mode != ViewMode::Columns
        {
            self.positions.offset = saved.offset;
            self.positions.restore = Some(saved.offset);
            if saved.mode == ViewMode::Icons {
                self.positions.grid = row.map(|index| (saved.columns, index));
            }
        } else {
            self.reveal_keyboard_row = row;
        }
        if let Some(index) = row {
            if saved.selected {
                self.select_row_for_browsing(index, egui::Modifiers::NONE, &context);
            } else {
                self.keyboard_row.clone_from(&saved.lead);
            }
        }
    }
}
