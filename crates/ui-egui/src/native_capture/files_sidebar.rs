//! Scene 79: the Files sidebar lists RAR archives and compressed single
//! files next to ZIP archives. The capture folder, which holds the RAR
//! fixtures, the XZ stream of scene 69 and the ZIP fixtures, is pinned and
//! expanded with the Files row menu's own actions. The list then scrolls so
//! those rows are in view, as a user would scroll it.

use std::ops::Range;
use std::path::Path;

use super::super::filesystem::PlaceStatus;
use super::super::{FavoritesRow, FavoritesRowKind, FilesAction};
use super::new_archive::CREATED_STREAM;
use super::rar::{LOCKED_FIXTURE, RAR_FIXTURE};
use super::rar_edit::{RAR_REVIEW_TARGET, RAR_SAVED_COPY};
use super::{ArchiveWorkspace, ReadyFilesSidebar, ReadyScene};

/// The rows the scene brings into view: the XZ stream and every RAR in the
/// capture folder. The nearest ZIP row joins them.
const SHOWN_ROWS: [&str; 5] = [
    CREATED_STREAM,
    RAR_REVIEW_TARGET,
    RAR_SAVED_COPY,
    RAR_FIXTURE,
    LOCKED_FIXTURE,
];

impl ArchiveWorkspace {
    /// Pin and expand the folder that holds `saved_copy`, wait for its
    /// listing, and scroll its RAR, XZ and ZIP rows into view.
    pub(crate) fn prepare_files_sidebar_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        let place = saved_copy
            .parent()
            .ok_or("the capture folder has no path")?
            .to_path_buf();
        if self.filesystem.is_none() {
            return Err("Files is not available".into());
        }
        if !self.filesystem_favorites_ready() || !self.capture_idle() {
            return Ok(None);
        }
        if !self.show_sidebar || !self.favorites_query.is_empty() {
            return Err("the Files sidebar must be shown without a search".into());
        }
        if !self
            .favorite_places
            .iter()
            .any(|pinned| pinned.path == place)
        {
            if self.capture_files_pin_requested {
                return Err(format!(
                    "Files did not pin the capture folder: {}",
                    self.filesystem_error
                        .as_deref()
                        .unwrap_or("no reason given")
                ));
            }
            self.capture_files_pin_requested = true;
            // Pin Folder to Sidebar and Expand Folder from the row menu.
            self.run_files_action(FilesAction::AddLocation(place.clone()), context);
            self.run_files_action(
                FilesAction::ToggleFolder {
                    path: place,
                    expand: true,
                },
                context,
            );
            return Ok(None);
        }
        if !self.expanded_places.contains(&place) {
            return Err("the pinned capture folder did not expand".into());
        }
        let browser = self.filesystem.as_ref().ok_or("Files is not available")?;
        let status = browser
            .roots()
            .iter()
            .find(|root| root.path == place)
            .map(|root| root.status.clone())
            .ok_or("the pinned capture folder is not a place in Files")?;
        match status {
            PlaceStatus::Checking => return Ok(None),
            PlaceStatus::Available => {}
            other => {
                return Err(format!(
                    "the pinned capture folder is unavailable: {}",
                    other.detail().unwrap_or_default()
                ));
            }
        }
        // The folder is expanded and its scan has finished, so a missing
        // listing is a failure, not a wait.
        let listing = browser
            .listing(&place)
            .ok_or("Files has no listing for the pinned capture folder")?;
        let listing_complete = !listing.truncated && !listing.more && listing.error.is_none();
        if !listing_complete {
            return Err(format!(
                "Files did not finish listing the capture folder: {}",
                listing
                    .error
                    .as_deref()
                    .unwrap_or("the listing was cut short")
            ));
        }
        let archive_count = listing.supported_archive_count();

        let rows = &self.favorites_rows;
        let start = rows
            .iter()
            .position(|row| {
                row.depth == 0
                    && row.path == place
                    && matches!(row.kind, FavoritesRowKind::Directory { .. })
            })
            .ok_or("Files has no row for the pinned capture folder")?;
        let end = rows[start + 1..]
            .iter()
            .position(|row| row.depth == 0)
            .map_or(rows.len(), |offset| start + 1 + offset);
        let children = start + 1..end;
        let archive = |index: usize| matches!(rows[index].kind, FavoritesRowKind::Archive);
        let mut wanted = Vec::new();
        for name in SHOWN_ROWS {
            wanted.push(
                children
                    .clone()
                    .find(|&index| archive(index) && rows[index].label == name)
                    .ok_or_else(|| format!("Files does not list {name} in the capture folder"))?,
            );
        }
        let first = wanted.iter().copied().min().unwrap_or(start);
        let last = wanted.iter().copied().max().unwrap_or(start);
        // The ZIP row nearest to the others, so that one view holds them all.
        let zip = children
            .clone()
            .filter(|&index| {
                archive(index) && rows[index].label.to_ascii_lowercase().ends_with(".zip")
            })
            .min_by_key(|&index| {
                if index < first {
                    first - index
                } else {
                    index.saturating_sub(last)
                }
            })
            .ok_or("Files lists no ZIP archive in the capture folder")?;
        wanted.push(zip);

        let Some(viewport) = self.capture_favorites_viewport else {
            return Ok(None);
        };
        // A row is in view when its full height is inside the list. A long
        // name may make it wider than the list; the name is then cut short.
        let drawn = &self.capture_favorites_rows;
        let in_view = |row: &FavoritesRow| {
            drawn.iter().any(|(path, rect)| {
                *path == row.path
                    && rect.top() >= viewport.top() - 0.5
                    && rect.bottom() <= viewport.bottom() + 0.5
                    && rect.left() < viewport.right()
                    && rect.right() > viewport.left()
            })
        };
        if !wanted.iter().all(|&index| in_view(&rows[index])) {
            let offset = files_scroll_offset(
                start,
                first.min(zip)..last.max(zip) + 1,
                rows.len(),
                viewport.height(),
                drawn
                    .first()
                    .ok_or("Files has no visible row to measure")?
                    .1
                    .height(),
            )?;
            if self
                .capture_files_scroll
                .is_some_and(|requested| (requested - offset).abs() < 0.5)
            {
                return Err(format!(
                    "Files did not show its RAR, XZ and ZIP rows after scrolling to {offset} points"
                ));
            }
            self.capture_files_scroll = Some(offset);
            self.capture_favorites_offset = Some(offset);
            context.request_repaint();
            return Ok(None);
        }

        let label = |row: &FavoritesRow| match row.kind {
            FavoritesRowKind::Directory { .. } => format!("{}/", row.label),
            _ => row.label.clone(),
        };
        let listed = children
            .clone()
            .filter(|&index| !matches!(rows[index].kind, FavoritesRowKind::LoadMore));
        let document = self.document.as_ref();
        Ok(Some(ReadyScene::FilesSidebar(ReadyFilesSidebar {
            place_label: rows[start].label.clone(),
            place_pinned: self
                .favorite_places
                .iter()
                .any(|pinned| pinned.path == place),
            place_expanded: self.expanded_places.contains(&place),
            place_selected: self
                .files_selected_index()
                .is_some_and(|index| rows[index].path == place),
            place_status: rows[start].status.clone(),
            place_row_visible: in_view(&rows[start]),
            rows: listed.clone().map(|index| label(&rows[index])).collect(),
            visible_rows: listed
                .filter(|&index| in_view(&rows[index]))
                .map(|index| label(&rows[index]))
                .collect(),
            archive_count,
            listing_complete,
            archive_name: document
                .map(|document| super::super::archive_label(document.snapshot.path())),
            snapshot_id: document.map(|document| document.snapshot.id.clone()),
            dirty: document.is_some_and(|document| document.edits.is_dirty()),
            files_error: self.filesystem_error.clone(),
            status: self.status.clone(),
            error: self.error.clone(),
        })))
    }
}

/// The Files scroll position that shows the `wanted` rows: with the pinned
/// folder's row at the top when they fit below it, otherwise centered, and
/// within the list's scroll range. Every row is one sidebar row tall.
fn files_scroll_offset(
    place: usize,
    wanted: Range<usize>,
    rows: usize,
    visible: f32,
    height: f32,
) -> Result<f32, String> {
    let top = wanted.start as f32 * height;
    let bottom = wanted.end as f32 * height;
    if bottom - top > visible - 1.0 {
        return Err(format!(
            "the Files list is {visible} points tall, too short to show {} rows at once",
            wanted.len()
        ));
    }
    let offset = if bottom - place as f32 * height <= visible - height / 2.0 {
        place as f32 * height
    } else {
        top - (visible - (bottom - top)) / 2.0
    };
    Ok(offset.clamp(0.0, (rows as f32 * height - visible).max(0.0)))
}

#[cfg(test)]
mod tests {
    use super::files_scroll_offset;
    use crate::METRICS;

    #[test]
    fn the_files_scroll_keeps_the_pinned_folder_on_top_when_its_rows_fit() {
        let row = METRICS.sidebar_row;
        // Twenty rows in view; the folder at row 40 and the wanted rows 45
        // to 52 fit below it.
        let offset = files_scroll_offset(40, 45..53, 100, 20.0 * row, row).unwrap();
        assert_eq!(offset, 40.0 * row);
        // At the end of the list the position stops at the last full view.
        let offset = files_scroll_offset(90, 92..99, 100, 20.0 * row, row).unwrap();
        assert_eq!(offset, 80.0 * row);
        // Nothing to scroll when everything fits.
        assert_eq!(
            files_scroll_offset(3, 5..9, 12, 20.0 * row, row).unwrap(),
            0.0
        );
    }

    #[test]
    fn the_files_scroll_uses_the_rendered_row_height() {
        // Fourteen adjacent items fit with Explorer-density rows and need
        // more vertical room at the preferred size for a short pinned list.
        let offset = files_scroll_offset(0, 3..17, 40, 420., 28.).unwrap();
        assert_eq!(offset, 70.);
        assert!(files_scroll_offset(0, 3..17, 40, 420., 33.).is_err());
    }

    #[test]
    fn the_files_scroll_centers_rows_that_do_not_fit_below_the_folder() {
        let row = METRICS.sidebar_row;
        // Ten rows in view: rows 46 to 53 do not fit below row 40, so they
        // are centered, one row of margin above and below.
        let offset = files_scroll_offset(40, 46..54, 100, 10.0 * row, row).unwrap();
        assert_eq!(offset, 45.0 * row);
        // More wanted rows than the view holds is a failure.
        assert!(files_scroll_offset(40, 46..57, 100, 10.0 * row, row).is_err());
    }
}
