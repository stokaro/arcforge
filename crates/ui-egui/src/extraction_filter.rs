//! A filter changes only this extraction. Evaluate the original selection
//! off the UI thread and keep the exact record IDs the user reviewed.

use std::collections::BTreeSet;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use super::{
    ArchiveError, ArchiveWorkspace, CancellationToken, EntryId, ExtractionFormAction as Action,
    ExtractionScope, ExtractionSelection, PreparedDocument, format_bytes, jobs, native_path,
};
use arcforge_core::archive::{FilterRule, FilterRules, TextRule, TextTest};

#[derive(Clone, Default)]
struct Choice {
    named: Option<(String, FilterRules)>,
    include: String,
    exclude: String,
}

impl Choice {
    fn rules(&self) -> Option<FilterRules> {
        if let Some((_, rules)) = &self.named {
            return Some(rules.clone());
        }
        let pattern = |value: &str| {
            (!value.is_empty()).then(|| {
                FilterRule::Name(TextRule {
                    test: TextTest::Glob,
                    value: value.to_owned(),
                    match_case: false,
                })
            })
        };
        let include = pattern(&self.include);
        let exclude = pattern(&self.exclude);
        (include.is_some() || exclude.is_some())
            .then(|| FilterRules::new(include.unwrap_or(FilterRule::Everything), exclude))
    }
}

struct Editor {
    options: Vec<(String, FilterRules)>,
    choice: Choice,
}

/// The native sheet borrows only labels and values, never filter rules.
pub struct FilterFields {
    pub names: Vec<String>,
    pub selected: usize,
    pub include: String,
    pub exclude: String,
}

#[derive(Default)]
pub(super) struct Filters {
    applied: Option<Choice>,
    editor: Option<Editor>,
    run: Option<Run>,
    due: Option<Instant>,
}

struct Run {
    input: Arc<Input>,
    cancel: CancellationToken,
    reply: mpsc::Receiver<Result<Matches, String>>,
    result: Option<Result<Matches, String>>,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

struct Input {
    document: Arc<PreparedDocument>,
    selected: Option<(BTreeSet<EntryId>, BTreeSet<String>)>,
}

struct Matches {
    only_folders: bool,
    ids: Vec<EntryId>,
    recorded_size: Option<u64>,
    undecided: usize,
    summary: String,
    sample: String,
}

impl Input {
    fn current(&self, workspace: &ArchiveWorkspace) -> bool {
        workspace
            .document
            .as_ref()
            .is_some_and(|doc| Arc::ptr_eq(doc, &self.document))
            && match (&self.selected, workspace.extraction.scope) {
                (None, ExtractionScope::All) => true,
                (Some((ids, folders)), ExtractionScope::Selected) => {
                    ids == &workspace.selected_entries && folders == &workspace.selected_folders
                }
                _ => false,
            }
    }

    fn evaluate(
        &self,
        rules: &FilterRules,
        cancel: &CancellationToken,
    ) -> Result<Matches, ArchiveError> {
        let doc = &self.document;
        let selection = if let Some((ids, folders)) = &self.selected {
            let entries = doc.expand_selection(ids.clone(), folders.clone(), cancel)?;
            ExtractionSelection::ExactEntries(entries.into_iter().collect())
        } else {
            jobs::exact_selection(doc, &ExtractionSelection::All, &BTreeSet::new(), cancel)?
        };
        let count = match &selection {
            ExtractionSelection::All => doc.snapshot.entries.len(),
            ExtractionSelection::ExactEntries(ids) | ExtractionSelection::Entries(ids) => ids.len(),
        };
        let (ids, undecided) = jobs::filter_entries(doc, selection, rules, cancel)?;
        let mut size = Some(0u64);
        let mut only_folders = !ids.is_empty();
        let mut sample = Vec::new();
        for &id in &ids {
            jobs::check_cancel(cancel)?;
            let entry = doc.entry(id).ok_or(ArchiveError::EntryNotFound(id))?;
            if !entry.is_directory {
                only_folders = false;
                size = size.and_then(|total| total.checked_add(entry.recorded_size()?));
            }
            if sample.len() < 3 {
                let name = &entry.name.display;
                let mut part = name.chars().take(44).collect::<String>();
                if part.len() < name.len() {
                    part.push('…');
                }
                sample.push(format!("{part} · Index {id}"));
            }
        }
        let mut summary = format!("{count} in scope, {} to extract", ids.len());
        if let Some(bytes) = size
            && !ids.is_empty()
        {
            summary.push_str(&format!(" ({})", format_bytes(bytes)));
        }
        if undecided != 0 {
            summary.push_str(&format!(". Missing values left {undecided} out"));
        }
        if ids.len() > sample.len() {
            sample.push(format!("and {} more", ids.len() - sample.len()));
        }
        Ok(Matches {
            only_folders,
            ids,
            recorded_size: size,
            undecided,
            summary,
            sample: sample.join("\n"),
        })
    }
}

impl Filters {
    pub fn from_preset(rules: Option<&FilterRules>) -> Self {
        Self {
            applied: rules.map(|rules| Choice {
                named: Some(("Preset filter".into(), rules.clone())),
                ..Choice::default()
            }),
            ..Self::default()
        }
    }

    pub fn active(&self) -> bool {
        self.applied.is_some()
    }
    pub fn editing(&self) -> bool {
        self.editor.is_some()
    }

    pub fn fields(&self) -> Option<FilterFields> {
        let editor = self.editor.as_ref()?;
        let choice = &editor.choice;
        Some(FilterFields {
            names: std::iter::once("Custom".to_owned())
                .chain(editor.options.iter().map(|(name, _)| name.clone()))
                .collect(),
            selected: editor
                .options
                .iter()
                .position(|option| Some(option) == choice.named.as_ref())
                .map_or(0, |at| at + 1),
            include: choice.include.clone(),
            exclude: choice.exclude.clone(),
        })
    }

    fn result(&self, workspace: &ArchiveWorkspace) -> Option<&Result<Matches, String>> {
        self.run
            .as_ref()
            .filter(|run| run.input.current(workspace))?
            .result
            .as_ref()
    }

    pub fn ids(&self, workspace: &ArchiveWorkspace) -> Option<&[EntryId]> {
        self.reviewed(workspace).map(|(ids, _)| ids)
    }

    pub fn only_folders(&self, workspace: &ArchiveWorkspace) -> bool {
        self.result(workspace)
            .is_some_and(|result| result.as_ref().is_ok_and(|found| found.only_folders))
    }

    pub fn recorded_size(&self, workspace: &ArchiveWorkspace) -> Option<u64> {
        self.result(workspace)?.as_ref().ok()?.recorded_size
    }

    pub fn reviewed(&self, workspace: &ArchiveWorkspace) -> Option<(&[EntryId], usize)> {
        let found = self.result(workspace)?.as_ref().ok()?;
        Some((&found.ids, found.undecided))
    }

    pub fn note(&self, workspace: &ArchiveWorkspace) -> Option<String> {
        if !self.editing() && !self.active() {
            return None;
        }
        let Some(result) = self.result(workspace) else {
            if self.editor.as_ref().is_some_and(|editor| {
                editor.choice.named.is_none()
                    && editor.choice.include.is_empty()
                    && editor.choice.exclude.is_empty()
            }) {
                return Some("Choose a saved filter or enter a name pattern such as *.png.".into());
            }
            return Some("Checking the filter…".into());
        };
        Some(match result {
            Err(error) => error.clone(),
            Ok(found) if found.ids.is_empty() => format!("No files match. {}.", found.summary),
            Ok(found) if self.editing() => format!("{}\n{}", found.summary, found.sample),
            Ok(found) => format!("Filtered. {}.", found.summary),
        })
    }

    fn invalidate(&mut self, typing: bool) {
        self.run = None;
        self.due = typing.then(|| Instant::now() + Duration::from_millis(150));
    }
}

impl ArchiveWorkspace {
    pub(super) fn poll_extraction_filter(&mut self, context: &egui::Context) {
        if !self.extraction.open
            || !matches!(self.extraction.state, super::ExtractionState::Editing)
        {
            return;
        }
        if self
            .extraction
            .filters
            .run
            .as_ref()
            .is_some_and(|run| !run.input.current(self))
        {
            self.extraction.filters.invalidate(false);
        }
        let filters = &mut self.extraction.filters;
        if let Some(run) = &mut filters.run {
            if run.result.is_none() {
                run.result = match run.reply.try_recv() {
                    Ok(answer) => Some(answer),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        Some(Err("The filter stopped before it finished.".into()))
                    }
                    Err(mpsc::TryRecvError::Empty) => None,
                };
            }
            return;
        }
        let Some(document) = &self.document else {
            return;
        };
        let Some(choice) = filters
            .editor
            .as_ref()
            .map(|editor| &editor.choice)
            .or(filters.applied.as_ref())
        else {
            return;
        };
        if let Some(left) = filters
            .due
            .and_then(|due| due.checked_duration_since(Instant::now()))
        {
            context.request_repaint_after(left);
            return;
        }
        let Some(rules) = choice.rules() else {
            return;
        };
        let input = Arc::new(Input {
            document: document.clone(),
            selected: (self.extraction.scope == ExtractionScope::Selected)
                .then(|| (self.selected_entries.clone(), self.selected_folders.clone())),
        });
        let (send, reply) = mpsc::channel();
        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        let scope = input.clone();
        let repaint = context.clone();
        let result = std::thread::Builder::new()
            .name("arcforge-extraction-filter".into())
            .spawn(move || {
                let answer = scope
                    .evaluate(&rules, &stop)
                    .map_err(|error| native_path::archive_error(&error));
                if !stop.is_cancelled() && send.send(answer).is_ok() {
                    repaint.request_repaint();
                }
            })
            .err()
            .map(|error| Err(format!("Could not start the filter. {error}")));
        filters.run = Some(Run {
            input,
            cancel,
            reply,
            result,
        });
    }

    pub(super) fn change_extraction_filter(&mut self, action: &Action) -> bool {
        if !self.has(super::EditionFeature::Automation)
            && !matches!(action, Action::Cancel | Action::RemoveFilter)
        {
            return self.extraction.filters.editing() || matches!(action, Action::EditFilter);
        }
        let filters = &mut self.extraction.filters;
        if filters.editing() {
            if matches!(action, Action::ApplyFilter) {
                if !self.source_changed && self.extraction.filters.ids(self).is_some() {
                    let filters = &mut self.extraction.filters;
                    filters.applied = filters.editor.take().map(|editor| editor.choice);
                }
                return true;
            }
            let Some(editor) = filters.editor.as_mut() else {
                return true;
            };
            let mut typing = false;
            match action {
                Action::Cancel => filters.editor = None,
                Action::FilterChoice(0) => editor.choice.named = None,
                Action::FilterChoice(index) => {
                    let Some(named) = editor.options.get(*index - 1) else {
                        return true;
                    };
                    editor.choice.named = Some(named.clone());
                }
                Action::Include(text) if editor.choice.named.is_none() => {
                    editor.choice.include.clone_from(text);
                    typing = true;
                }
                Action::Exclude(text) if editor.choice.named.is_none() => {
                    editor.choice.exclude.clone_from(text);
                    typing = true;
                }
                _ => return true,
            }
            filters.invalidate(typing);
        } else if matches!(action, Action::EditFilter)
            && (self.extraction.expanded || filters.active())
        {
            let choice = filters.applied.clone().unwrap_or_default();
            let mut options = Vec::new();
            for item in self.saved_filters.items() {
                if let Ok(rules) = &item.value {
                    // AppKit drops duplicate popup titles. Keep the two
                    // built-in rows distinct from every saved name.
                    options.push((format!("Saved – {}", item.name), rules.clone()));
                }
            }
            if let Some(named) = &choice.named
                && !options.contains(named)
            {
                options.insert(0, named.clone());
            }
            filters.editor = Some(Editor { options, choice });
        } else if matches!(action, Action::RemoveFilter) && filters.active() {
            *filters = Filters::default();
        } else {
            return false;
        }
        true
    }
}
