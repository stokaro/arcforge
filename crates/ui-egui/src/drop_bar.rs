//! The Drop Bar of a window without an archive (#103). Below the window's
//! own drop area it shows Test and the presets chosen for it in Settings.
//! Files dropped on Test are tested where they are; files dropped on a
//! preset go into a new archive with it, or an archive is extracted with
//! it. A drop anywhere else opens, as before.
//!
//! The system holds the pointer during a drag, so the window layer reports
//! where the drag is as pointer movement (`docs/reference/winit.md`, and
//! the Wayland bridge in the application). A drop whose position the window
//! never got goes to its own drop area: no target is guessed.

use std::path::PathBuf;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::EditionFeature;
use arcforge_core::archive::preset::PresetKind;
use arcforge_core::archive::{ArchiveError, TestOutcome, TestReport, escape_display};
use arcforge_core::jobs::{Claims, JobOutcome};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use super::operations::Operation;
use super::{
    ArchiveFileAction, ArchiveWorkspace, LineIcon, PickerRepaint, PresetChoice, archive_label,
    paint_icon, quiet_color, workspace_selection_color,
};

/// The most archive lines the report of a test names; the rest are
/// counted.
const REPORT_LINES: usize = 50;

/// The size of a target, and the space between two.
const TILE: egui::Vec2 = egui::vec2(104.0, 64.0);
const SPACING: f32 = 8.0;
/// The space above the Drop Bar, under the window's buttons.
pub(super) const GAP: f32 = 16.0;
/// "Or drop on" and the space under it.
const CAPTION: f32 = 22.0;

/// How many targets fit beside each other in `width`.
fn per_row(width: f32, targets: usize) -> usize {
    (((width + SPACING) / (TILE.x + SPACING)).floor() as usize).clamp(1, targets.max(1))
}

/// The height the Drop Bar takes with `targets` in `width`, with the space
/// above it: none without targets.
pub(super) fn height(targets: usize, width: f32) -> f32 {
    if targets == 0 {
        return 0.0;
    }
    let rows = targets.div_ceil(per_row(width, targets));
    GAP + CAPTION + rows as f32 * (TILE.y + SPACING)
}

/// What a target of the Drop Bar does with the files dropped on it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Target {
    /// Test each dropped archive where it is.
    Test,
    /// Use the saved preset with this ID.
    Preset { id: String, kind: PresetKind },
}

/// A target as the last frame drew it.
struct Tile {
    target: Target,
    rect: egui::Rect,
}

#[derive(Default)]
pub(super) struct DropBar {
    tiles: Vec<Tile>,
    /// Where the current file drag was last reported over the window.
    pointer: Option<egui::Pos2>,
    tests: Option<Tests>,
}

/// The tests started by drops, and their report.
struct Tests {
    /// Tests that have not ended.
    waiting: usize,
    lines: Vec<String>,
    intact: usize,
    problems: usize,
    /// Every test has ended: the report is shown, or about to be.
    alert: Option<(NativeAlertFuture, Waker)>,
}

impl DropBar {
    /// The targets the last frame drew, where it drew them.
    #[cfg(test)]
    pub(super) fn drawn(&self) -> Vec<(Target, egui::Rect)> {
        self.tiles
            .iter()
            .map(|tile| (tile.target.clone(), tile.rect))
            .collect()
    }

    /// The target under the drop that just happened, if the window was told
    /// where the drag was. Forgets the position either way.
    fn target_of_drop(&mut self) -> Option<Target> {
        let pointer = self.pointer.take()?;
        self.tiles
            .iter()
            .find(|tile| tile.rect.contains(pointer))
            .map(|tile| tile.target.clone())
    }
}

/// The question of a report of `lines` with `intact` archives intact.
fn report_alert(tests: &Tests) -> (String, String, AlertKind) {
    let total = tests.intact + tests.problems;
    let question = match (total, tests.problems) {
        (1, 0) => "The archive is intact.".to_owned(),
        (1, _) => "The archive did not pass the test.".to_owned(),
        (_, 0) => format!("All {total} archives are intact."),
        (_, problems) => format!("{problems} of {total} archives did not pass the test."),
    };
    let mut detail = tests
        .lines
        .iter()
        .take(REPORT_LINES)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    if tests.lines.len() > REPORT_LINES {
        detail.push_str(&format!(
            "\n…and {} more. Activity lists every test.",
            tests.lines.len() - REPORT_LINES
        ));
    }
    let kind = if tests.problems == 0 {
        AlertKind::Information
    } else {
        AlertKind::Warning
    };
    (question, detail, kind)
}

impl ArchiveWorkspace {
    /// The targets the Drop Bar shows: none without presets in the edition.
    pub(super) fn drop_bar_targets(&self) -> Vec<(Target, String)> {
        if !self.has(EditionFeature::Automation) {
            return Vec::new();
        }
        let mut targets = vec![(Target::Test, "Test".to_owned())];
        for saved in self.stored.drop_bar_presets() {
            let Ok(preset) = &saved.value else {
                continue;
            };
            let kind = preset.kind();
            if kind == PresetKind::Create && !self.has(EditionFeature::Creating) {
                continue;
            }
            targets.push((
                Target::Preset {
                    id: saved.id.clone(),
                    kind,
                },
                escape_display(&saved.name).to_string(),
            ));
        }
        targets
    }

    /// Keep where a file drag is over the window. Call before the frame's
    /// drops are taken.
    pub(super) fn track_drop_bar_pointer(&mut self, context: &egui::Context) {
        let (hovering, dropped, moved, latest) = context.input(|input| {
            (
                !input.raw.hovered_files.is_empty(),
                !input.raw.dropped_files.is_empty(),
                input
                    .raw
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::PointerMoved(_))),
                input.pointer.latest_pos(),
            )
        });
        if !hovering && !dropped {
            self.drop_bar.pointer = None;
        } else if moved {
            self.drop_bar.pointer = latest;
        }
    }

    /// The window has no room for the Drop Bar this frame: a drop goes to
    /// its own area.
    pub(super) fn drop_bar_hidden(&mut self) {
        self.drop_bar.tiles.clear();
    }

    /// The drop is over: no target keeps its position.
    pub(super) fn forget_drop_bar_pointer(&mut self) {
        self.drop_bar.pointer = None;
    }

    /// Whether the drag is over a target of the Drop Bar, rather than the
    /// window's own drop area.
    pub(super) fn drag_over_drop_bar(&self) -> bool {
        self.drop_bar.pointer.is_some_and(|pointer| {
            self.drop_bar
                .tiles
                .iter()
                .any(|tile| tile.rect.contains(pointer))
        })
    }

    /// Draw the targets under the window's drop area, centered. The height
    /// it takes is [`drop_bar_height`].
    pub(super) fn drop_bar(&mut self, ui: &mut egui::Ui, hovering: bool) {
        self.drop_bar.tiles.clear();
        let targets = self.drop_bar_targets();
        if targets.is_empty() {
            return;
        }
        let tile = TILE;
        let spacing = SPACING;
        let per_row = per_row(ui.available_width(), targets.len());
        ui.label(
            egui::RichText::new("Or drop on")
                .font(super::typography::regular(super::METRICS.small))
                .color(quiet_color(ui)),
        );
        ui.add_space(6.0);
        for row in targets.chunks(per_row) {
            let width = row.len() as f32 * tile.x + (row.len() - 1) as f32 * spacing;
            let (line, _) = ui.allocate_exact_size(egui::vec2(width, tile.y), egui::Sense::hover());
            for (index, (target, title)) in row.iter().enumerate() {
                let rect = egui::Rect::from_min_size(
                    line.min + egui::vec2(index as f32 * (tile.x + spacing), 0.0),
                    tile,
                );
                let over = hovering && self.drop_bar.pointer.is_some_and(|p| rect.contains(p));
                self.drop_bar_tile(ui, rect, target, title, over);
                self.drop_bar.tiles.push(Tile {
                    target: target.clone(),
                    rect,
                });
            }
            ui.add_space(spacing);
        }
    }

    fn drop_bar_tile(
        &self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        target: &Target,
        title: &str,
        over: bool,
    ) {
        let color = if over {
            workspace_selection_color(ui)
        } else {
            quiet_color(ui)
        };
        let painter = ui.painter_at(rect.expand(2.0));
        if over {
            painter.rect_filled(rect, 8, color.gamma_multiply(0.12));
        }
        let outline = rect.shrink(0.6);
        let corners = [
            outline.left_top(),
            outline.right_top(),
            outline.right_bottom(),
            outline.left_bottom(),
            outline.left_top(),
        ];
        painter.extend(egui::Shape::dashed_line(
            &corners,
            egui::Stroke::new(1.0, color),
            5.0,
            3.0,
        ));
        let icon = match target {
            Target::Test => LineIcon::Check,
            Target::Preset {
                kind: PresetKind::Create,
                ..
            } => LineIcon::Add,
            Target::Preset {
                kind: PresetKind::Extract,
                ..
            } => LineIcon::Extract,
        };
        let icon_rect = egui::Rect::from_center_size(
            rect.center_top() + egui::vec2(0.0, 20.0),
            egui::vec2(18.0, 18.0),
        );
        paint_icon(&painter, icon_rect, icon, color);
        let text_color = if over {
            color
        } else {
            ui.visuals().text_color()
        };
        let galley = ui.painter().layout(
            title.to_owned(),
            super::typography::regular(super::METRICS.small),
            text_color,
            rect.width() - 10.0,
        );
        let text = galley.rect.size();
        let top = rect.center_top() + egui::vec2(-text.x / 2.0, 36.0);
        painter.galley(top, galley, text_color);
        let hint = match target {
            Target::Test => "Drop archives here to test them where they are.".to_owned(),
            Target::Preset {
                kind: PresetKind::Create,
                ..
            } => {
                format!("Drop files and folders here to put them in a new archive with “{title}”.")
            }
            Target::Preset {
                kind: PresetKind::Extract,
                ..
            } => format!("Drop an archive here to extract it with “{title}”."),
        };
        let id = ui
            .scope_id()
            .with(("drop bar tile", rect.min.x as i32, rect.min.y as i32));
        ui.interact(rect, id, egui::Sense::hover())
            .on_hover_text(hint);
    }

    /// Handle a drop on the Drop Bar. False when the drop is not on one of
    /// its targets, and the window's own drop handling applies.
    pub(super) fn drop_on_drop_bar(
        &mut self,
        sources: &[PathBuf],
        context: &egui::Context,
    ) -> bool {
        if self.document.is_some() || self.current.is_some() {
            self.forget_drop_bar_pointer();
            return false;
        }
        let Some(target) = self.drop_bar.target_of_drop() else {
            return false;
        };
        match target {
            Target::Test => self.test_dropped(sources, context),
            Target::Preset { id, kind } => {
                let Some(index) = self.listed_preset_index(kind, &id) else {
                    self.error = Some("The preset was removed. Choose another one.".into());
                    return true;
                };
                if !self.workspace_idle() {
                    self.status =
                        "Wait for the current task to end, then drop the files again.".into();
                    return true;
                }
                let choice = PresetChoice::Listed(index);
                match kind {
                    PresetKind::Create => {
                        self.request_new_archive(Some(choice), context);
                        if self.new_archive.is_some() {
                            self.creation_sources_picked(Some(sources.to_vec()));
                        }
                    }
                    PresetKind::Extract => match sources {
                        [path] => self.open_for_file_manager(
                            path.clone(),
                            ArchiveFileAction::ExtractWith(choice),
                            context,
                        ),
                        _ => {
                            self.error =
                                Some("Drop one archive at a time on an extraction preset.".into());
                        }
                    },
                }
            }
        }
        true
    }

    /// Queue a test of each dropped file. Each runs as its own operation,
    /// which Activity lists; one report follows the last of them.
    fn test_dropped(&mut self, sources: &[PathBuf], context: &egui::Context) {
        let mut started = 0;
        // A file dropped twice is tested once.
        let mut seen = std::collections::HashSet::new();
        for path in sources.iter().filter(|path| seen.insert(path.as_path())) {
            let label = archive_label(path);
            let operation = Operation::TestFile {
                path: path.clone(),
                label: label.clone(),
            };
            let claims = Claims::default().read(path);
            match self.submit_operation(operation, &format!("Test “{label}”"), claims, context)
            {
                Ok(_) => started += 1,
                Err(reason) => {
                    self.error = Some(reason);
                    break;
                }
            }
        }
        if started == 0 {
            return;
        }
        let tests = self.drop_bar.tests.get_or_insert_with(|| Tests {
            waiting: 0,
            lines: Vec::new(),
            intact: 0,
            problems: 0,
            alert: None,
        });
        tests.waiting += started;
        self.status = if started == 1 {
            format!("Testing “{}”…", archive_label(&sources[0]))
        } else {
            format!("Testing {started} archives…")
        };
    }

    /// A test from the Drop Bar ended.
    pub(super) fn finish_dropped_test(
        &mut self,
        label: &str,
        result: Result<TestReport, ArchiveError>,
    ) -> JobOutcome {
        let (line, intact, outcome) = match &result {
            Ok(report) => (
                super::testing::status_line(report, label),
                report.outcome == TestOutcome::Verified,
                JobOutcome::Completed,
            ),
            Err(ArchiveError::Cancelled) => (
                format!("The test of “{label}” was stopped."),
                false,
                JobOutcome::Canceled,
            ),
            Err(error) => (
                format!(
                    "“{label}” was not tested: {}",
                    super::native_path::archive_error(error)
                ),
                false,
                JobOutcome::Failed,
            ),
        };
        self.status = line.clone();
        if let Some(tests) = &mut self.drop_bar.tests {
            tests.waiting = tests.waiting.saturating_sub(1);
            tests.lines.push(line);
            if intact {
                tests.intact += 1;
            } else {
                tests.problems += 1;
            }
        }
        if let Some(context) = &self.repaint {
            context.request_repaint();
        }
        outcome
    }

    /// Show the report once every test from the Drop Bar has ended.
    pub(super) fn service_drop_test_report<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(tests) = &mut self.drop_bar.tests else {
            return;
        };
        if tests.waiting > 0 {
            return;
        }
        if tests.alert.is_none() {
            let (question, detail, kind) = report_alert(tests);
            let alert = NativeAlert {
                question,
                detail,
                details: None,
                actions: vec![AlertAction {
                    label: "OK".into(),
                    access_key: 'O',
                }],
                loses_data: false,
                destructive: None,
                document_close: false,
                kind,
                dismiss: Dismiss::Cancel,
                appearance: self.appearance,
                close_requested: None,
            };
            let Some(future) = present_alert(&mut self.native_alerts, alert, parent) else {
                // The status line already has the last result.
                self.drop_bar.tests = None;
                return;
            };
            tests.alert = Some((
                future,
                Waker::from(Arc::new(PickerRepaint(context.clone()))),
            ));
        }
        let Some((future, waker)) = &mut tests.alert else {
            return;
        };
        if let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
            if let NativeAlertAnswer::Unavailable(reason) = answer {
                self.error = Some(
                    escape_display(&format!("Could not show the result of the test. {reason}"))
                        .to_string(),
                );
            }
            self.drop_bar.tests = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tests(intact: usize, problems: usize, lines: usize) -> Tests {
        Tests {
            waiting: 0,
            lines: (0..lines).map(|n| format!("line {n}")).collect(),
            intact,
            problems,
            alert: None,
        }
    }

    #[test]
    fn the_report_names_what_did_not_pass() {
        let (question, detail, kind) = report_alert(&tests(1, 0, 1));
        assert_eq!(question, "The archive is intact.");
        assert_eq!(detail, "line 0");
        assert_eq!(kind, AlertKind::Information);

        let (question, _, kind) = report_alert(&tests(2, 1, 3));
        assert_eq!(question, "1 of 3 archives did not pass the test.");
        assert_eq!(kind, AlertKind::Warning);

        let (question, detail, _) = report_alert(&tests(60, 0, 60));
        assert_eq!(question, "All 60 archives are intact.");
        assert!(
            detail.ends_with("…and 10 more. Activity lists every test."),
            "{detail}"
        );
        assert_eq!(detail.lines().count(), REPORT_LINES + 1);
    }
}
