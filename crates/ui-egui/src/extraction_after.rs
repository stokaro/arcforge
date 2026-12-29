//! One extraction's follow-up choices. Only the resolved local preset
//! can supply a program or an action that moves the original archive.

use super::{
    ArchiveWorkspace, EditionFeature, ExtractionFormAction as Action, ExtractionScope, native_path,
};
use arcforge_core::archive::post_action::{
    PlanSubject, PostActionOperation, PostActionPlan, PostActionStep, SourceAction, describe_plan,
};

#[derive(Clone, Copy, Default)]
pub struct Choices {
    pub reveal: bool,
    pub notify: bool,
    pub programs: Option<bool>,
}

#[derive(Default)]
pub(super) struct After {
    pub applied: Option<Choices>,
    pub draft: Option<Choices>,
}

impl ArchiveWorkspace {
    pub(super) fn offers_after(&self) -> bool {
        self.has(EditionFeature::Automation) && self.post_action_host().is_some()
    }

    /// The scope is a user decision, independent of how many physical
    /// entries happen to match. It also governs which grants we request.
    fn keep_extraction_source(&self) -> bool {
        self.extraction.scope == ExtractionScope::Selected
            || self.extraction.filters.active()
            || self
                .extraction
                .preset
                .as_ref()
                .is_some_and(|preset| preset.used.values.filter.is_some())
            || self.levels.is_nested()
    }

    pub(super) fn extraction_plan(&self) -> PostActionPlan {
        let form = &self.extraction;
        let mut plan = form
            .preset
            .as_ref()
            .map(|preset| preset.plan())
            .unwrap_or_default();
        if self.keep_extraction_source() {
            plan.sources = SourceAction::Keep;
        }
        if !self.edition().variant.runs_programs() {
            plan.programs.clear();
        }
        if let Some(choices) = form.after.applied {
            plan.reveal = choices.reveal;
            plan.notify = choices.notify;
            if choices.programs != Some(true) {
                plan.programs.clear();
            }
        }
        plan
    }

    pub(super) fn after_note(&self) -> Option<String> {
        let form = &self.extraction;
        let editing = form.after.draft.is_some();
        if !editing
            && form.after.applied.is_none()
            && !form
                .preset
                .as_ref()
                .is_some_and(|preset| preset.has_post_actions())
        {
            return None;
        }
        let mut plan = self.extraction_plan();
        // Even after the user opted out, show exactly what re-enabling
        // the program checkbox would allow this preset to run.
        if editing
            && self.edition().variant.runs_programs()
            && let Some(preset) = &form.preset
        {
            plan.programs = preset.plan().programs;
        }
        let mut notes = Vec::new();
        if !plan.programs.is_empty() {
            let subject = PlanSubject {
                operation: PostActionOperation::Extract,
                sources: &[],
            };
            notes.extend(
                describe_plan(&plan, subject)
                    .into_iter()
                    .filter(|line| matches!(line.step, PostActionStep::Program { .. }))
                    .map(|line| line.text),
            );
        }
        if !editing {
            if plan.reveal {
                notes.push("Show results in Finder.".to_owned());
            }
            if plan.notify {
                notes.push("Show a notification.".to_owned());
            }
        }
        match plan.sources {
            SourceAction::Keep if editing || self.keep_extraction_source() => {
                notes.push("The original archive stays in place.".to_owned());
            }
            SourceAction::Keep => {}
            SourceAction::Trash => notes.push("Move the original archive to the Trash only after a complete, verified extraction.".to_owned()),
            SourceAction::Move {folder} => notes.push(format!("Move the original archive to “{}” only after a complete, verified extraction.", native_path::bounded(&folder))),
        }
        (!notes.is_empty()).then(|| notes.join(" "))
    }

    pub(super) fn change_after(&mut self, action: &Action) -> bool {
        if self.extraction.after.draft.is_some() {
            if matches!(action, Action::Cancel) {
                self.extraction.after.draft = None;
                return true;
            }
            if !self.offers_after() {
                return true;
            }
            let after = &mut self.extraction.after;
            let Some(draft) = after.draft.as_mut() else {
                return true;
            };
            match *action {
                Action::RevealAfter(value) => draft.reveal = value,
                Action::NotifyAfter(value) => draft.notify = value,
                Action::ProgramsAfter(value) if draft.programs.is_some() => {
                    draft.programs = Some(value)
                }
                Action::ApplyAfter => after.applied = after.draft.take(),
                _ => {}
            }
            return true;
        }
        if !matches!(action, Action::EditAfter) {
            return false;
        }
        if self.extraction.expanded && !self.extraction.filters.editing() && self.offers_after() {
            let plan = self.extraction_plan();
            self.extraction.after.draft = Some(self.extraction.after.applied.unwrap_or(Choices {
                reveal: plan.reveal,
                notify: plan.notify,
                programs: (!plan.programs.is_empty()).then_some(true),
            }));
        }
        true
    }
}
