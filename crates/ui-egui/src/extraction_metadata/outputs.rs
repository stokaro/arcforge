//! Read-only pages from one destination check. Never rebuild a path from
//! the displayed selection or from an escaped label.
use super::{AlertAction, ExtractionPreview, OutputAction, escape_display};
use crate::extract_into;
use arcforge_core::archive::{
    AppleDoubleAction, ArchiveSnapshot, ExistingKind, ModifiedTime, PreviewItem, local_zone,
};
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

const PAGE: usize = 128;

pub(super) struct List {
    pub(super) plan: ExtractionPreview,
    pub(super) choose_metadata: bool,
    snapshot: Arc<ArchiveSnapshot>,
    source_line: Option<String>,
    summary: String,
    page: usize,
}

impl List {
    pub(super) fn new(
        plan: ExtractionPreview,
        choose_metadata: bool,
        snapshot: Arc<ArchiveSnapshot>,
        source_line: Option<String>,
    ) -> Self {
        let summary = extract_into::conflict_summary(&plan);
        Self {
            plan,
            choose_metadata,
            snapshot,
            source_line,
            summary,
            page: 0,
        }
    }

    fn pages(&self) -> usize {
        let plan = &self.plan;
        (plan.creations.len() + plan.items.len() + plan.apple_double.len())
            .div_ceil(PAGE)
            .max(1)
    }

    pub(super) fn advance(&mut self) {
        self.page = (self.page + 1) % self.pages();
    }

    pub(super) fn content(
        &self,
        target: &str,
    ) -> (String, String, Option<String>, Vec<AlertAction>) {
        let plan = &self.plan;
        let mut detail = self.summary.clone();
        let primary = if plan.blocked > 0 {
            let _ = write!(detail, " · {} to decide", plan.blocked);
            "Review Conflicts…"
        } else if plan.metadata.is_some() {
            "Review Metadata…"
        } else if self.choose_metadata {
            "Continue…"
        } else {
            "Extract"
        };
        let mut actions = vec![
            AlertAction {
                label: primary.into(),
                access_key: primary.chars().next().unwrap(),
            },
            AlertAction {
                label: "Back".into(),
                access_key: 'B',
            },
        ];
        let pages = self.pages();
        if pages > 1 {
            let _ = write!(detail, "\nPage {} of {pages}", self.page + 1);
            let last = self.page + 1 == pages;
            actions.push(AlertAction {
                label: if last { "First Page" } else { "Next Page" }.into(),
                access_key: if last { 'F' } else { 'N' },
            });
        }
        detail.push_str("\nArcForge checks these paths again before writing.");
        // Keep long names in the scrollable list on every page.
        let mut rows = self.source_line.clone().unwrap_or_default();
        let _ = write!(rows, "Destination\n{target}\n\n");
        for warning in &plan.warnings {
            let _ = writeln!(rows, "{}\n", escape_display(warning));
        }
        // Index only the requested page, even on the last page of a large ZIP.
        for index in self.page * PAGE..(self.page + 1) * PAGE {
            let (action, path, entry) = if let Some(item) = plan.items.get(index) {
                let (action, path) = match &item.action {
                    OutputAction::Merge => ("Merge folder", &item.path),
                    OutputAction::Replace => ("Replace", &item.path),
                    OutputAction::KeepBoth { written } => ("Keep both", written),
                    OutputAction::Skip { .. } => ("Skip", &item.path),
                    OutputAction::Blocked { .. } => ("Decide", &item.path),
                };
                (action, path, item.entry_id)
            } else if let Some(item) = plan.creations.get(index - plan.items.len()) {
                (
                    if item.directory {
                        "Create folder"
                    } else {
                        "Create"
                    },
                    &item.path,
                    item.entry_id,
                )
            } else if let Some(item) = plan
                .apple_double
                .get(index - plan.items.len() - plan.creations.len())
            {
                let (action, path) = match &item.action {
                    AppleDoubleAction::Apply => ("Apply macOS metadata", &item.describes),
                    AppleDoubleAction::Keep { written } => ("Keep metadata file", written),
                    AppleDoubleAction::Skip { .. } => ("Skip macOS metadata", &item.path),
                };
                (action, path, Some(item.entry_id))
            } else {
                break;
            };
            let displayed = if path.is_empty() {
                "Destination folder".into()
            } else {
                escape_display(path)
            };
            let _ = write!(rows, "{action} · {displayed}");
            if let Some(id) = entry {
                let _ = write!(rows, "  (entry {})", id + 1);
                // Flattening can turn different members into the same leaf.
                // Show which physical entry gets each proposed output name.
                if let Some(source) = self.snapshot.entry(id)
                    && source.name.display.trim_end_matches('/') != path
                {
                    let _ = write!(
                        rows,
                        "\n    From archive · {}",
                        escape_display(&source.name.display)
                    );
                }
            }
            rows.push('\n');
            if let Some(item) = plan.items.get(index) {
                self.compare(item, &mut rows);
            }
        }
        (
            "Review Extraction Paths".into(),
            detail,
            Some(rows),
            actions,
        )
    }

    fn compare(&self, item: &PreviewItem, rows: &mut String) {
        let Some(target) = item.observed else { return };
        let kind = match target.kind {
            ExistingKind::File => "File",
            ExistingKind::Directory => "Folder",
            ExistingKind::Link => "Symbolic link",
            ExistingKind::Other => "Special file",
        };
        if matches!(item.action, OutputAction::KeepBoth { .. }) {
            let _ = writeln!(rows, "    Keep original · {}", escape_display(&item.path));
        }
        let _ = write!(rows, "    On disk · {kind}");
        if target.kind == ExistingKind::File {
            let _ = write!(rows, " · {}", crate::format_bytes(target.size));
        }
        if let Some(time) = target.modified
            && let Ok(duration) = time.duration_since(UNIX_EPOCH)
            && let Ok(seconds) = i64::try_from(duration.as_secs())
            && let Some(date) = (ModifiedTime {
                utc_seconds: Some(seconds),
                dos_seconds: None,
            })
            .in_zone(&local_zone())
        {
            let _ = write!(rows, " · {date}");
        }
        rows.push('\n');
        if let Some(entry) = item.entry_id.and_then(|id| self.snapshot.entry(id)) {
            let _ = write!(rows, "    In archive · {}", crate::entry_kind(entry));
            if !entry.is_directory
                && let Some(bytes) = entry.recorded_size()
            {
                let _ = write!(rows, " · {}", crate::format_bytes(bytes));
            }
            let _ = writeln!(
                rows,
                " · {}",
                escape_display(&crate::columns::modified(entry))
            );
        } else if item.directory {
            rows.push_str("    In archive · Parent folder\n");
        }
    }
}
