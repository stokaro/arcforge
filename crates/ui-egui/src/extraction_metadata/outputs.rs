//! Read-only pages from one destination check. Never rebuild a path from
//! the displayed selection or from an escaped label.
use super::{AlertAction, ExtractionPreview, OutputAction, escape_display};
use crate::extract_into;
use arcforge_core::archive::AppleDoubleAction;
use std::fmt::Write as _;

const PAGE: usize = 128;

pub(super) struct List {
    pub(super) plan: ExtractionPreview,
    pub(super) choose_metadata: bool,
    summary: String,
    page: usize,
}

impl List {
    pub(super) fn new(plan: ExtractionPreview, choose_metadata: bool) -> Self {
        let summary = extract_into::conflict_summary(&plan);
        Self {
            plan,
            choose_metadata,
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
        let mut rows = format!("Destination\n{target}\n\n");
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
            let path = if path.is_empty() {
                "Destination folder".into()
            } else {
                escape_display(path)
            };
            let _ = write!(rows, "{action} · {path}");
            if let Some(id) = entry {
                let _ = write!(rows, "  (entry {})", id + 1);
            }
            rows.push('\n');
        }
        (
            "Review Extraction Paths".into(),
            detail,
            Some(rows),
            actions,
        )
    }
}
