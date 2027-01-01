//! A modeless editor owns its unsaved choices. Closing drops the draft,
//! including any password that has not yet been sent to Keychain.

use arcforge_core::archive::ArchivePassword;
use arcforge_core::archive::credentials::CredentialId;
use arcforge_form::Editor;

use super::{ArchiveWorkspace, PasswordPolicy, Preset, Saved, State, set_password};
use crate::forms::{FormWindow, presets};
use crate::preferences::PresetEdit;

pub(super) struct Draft {
    pub(super) edit: Box<PresetEdit>,
    pub(super) invalid: std::collections::BTreeMap<u16, (String, String)>,
    pub(super) name: Option<String>,
    // Keep unnormalized text, including a trailing separator between
    // arguments. Selecting another program must not erase a syntax error.
    pub(super) arguments: Vec<Option<(String, Option<String>)>>,
    password: Option<ArchivePassword>,
}

impl Draft {
    pub(super) fn argument_error(&self) -> Option<&str> {
        self.arguments
            .iter()
            .flatten()
            .find_map(|(_, reason)| reason.as_deref())
    }
}

impl State {
    pub(in crate::forms) fn begin(
        &mut self,
        original: Option<&Saved<Preset>>,
        item: Saved<Preset>,
    ) {
        self.draft = Some(Draft {
            invalid: Default::default(),
            name: None,
            arguments: vec![
                None;
                item.value
                    .as_ref()
                    .ok()
                    .and_then(Preset::after)
                    .map_or(0, |plan| plan.programs.len())
            ],
            edit: Box::new(PresetEdit {
                original: original.cloned(),
                item,
                default: None,
                drop_bar: None,
                approval: None,
                fresh_password: None,
            }),
            password: None,
        });
    }

    pub(super) fn stage(&mut self, item: Saved<Preset>) {
        fn programs(item: &Saved<Preset>) -> &[super::ProgramAction] {
            item.value
                .as_ref()
                .ok()
                .and_then(Preset::after)
                .map(|plan| plan.programs.as_slice())
                .unwrap_or_default()
        }
        let Some(draft) = &mut self.draft else { return };
        let edit = &mut draft.edit;
        if item.id != edit.item.id {
            return;
        }
        if programs(&item) != programs(&edit.item) {
            edit.approval = Some(false);
        }
        if !matches!(item.value.as_ref().ok().and_then(Preset::password), Some(PasswordPolicy::Stored(id)) if Some(id) == edit.fresh_password.as_ref())
        {
            draft.password = None;
            edit.fresh_password = None;
        }
        edit.item = item;
    }
}

impl ArchiveWorkspace {
    pub(super) fn preset_editor(&self, state: &State) -> Option<Editor> {
        let draft = state.draft.as_ref()?;
        let edit = &draft.edit;
        let problem = if self.settings_read_only() {
            Some("These settings are read-only.")
        } else if let Some((_, reason)) = draft.invalid.values().next() {
            Some(reason.as_str())
        } else if let Some(reason) = draft.argument_error() {
            Some(reason)
        } else if self.presets.get(&state.id) != edit.original.as_ref() {
            Some("This preset changed elsewhere. Cancel and reopen it to see the saved version.")
        } else if self
            .presets
            .named(&edit.item.name)
            .is_some_and(|other| other.id != state.id)
        {
            Some("A preset with this name already exists.")
        } else {
            None
        };
        Some(Editor {
            status: problem
                .unwrap_or("Changes apply when you save this preset.")
                .into(),
            can_save: problem.is_none(),
        })
    }

    pub(in crate::forms) fn draft_password(&mut self, id: &str, password: ArchivePassword) {
        let Some(draft) = self
            .forms
            .preset
            .as_mut()
            .filter(|state| state.id == id)
            .and_then(|state| state.draft.as_mut())
        else {
            return;
        };
        let Ok(value) = &mut draft.edit.item.value else {
            return;
        };
        match CredentialId::new() {
            Ok(id) => {
                set_password(value, PasswordPolicy::Stored(id.clone()));
                draft.edit.fresh_password = Some(id);
                draft.password = Some(password);
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    pub(super) fn save_preset_draft(&mut self, context: &egui::Context) {
        if !self
            .forms
            .preset
            .as_ref()
            .and_then(|state| self.preset_editor(state))
            .is_some_and(|editor| editor.can_save)
        {
            return;
        }
        let Some(draft) = self
            .forms
            .preset
            .as_ref()
            .and_then(|state| state.draft.as_ref())
        else {
            return;
        };
        let selected = presets::key(&draft.edit.item);
        if !self.queue_preset_edit(
            draft.edit.clone(),
            draft.password.as_ref().map(ArchivePassword::share),
            context,
        ) {
            return;
        }
        self.forms.close(FormWindow::Preset);
        if let Some(settings) = self.forms.settings.as_mut() {
            settings.presets.select(Some(selected));
        }
    }
}
