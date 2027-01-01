//! The saved presets (#48), which of them is the default, and which
//! programs of theirs the user approved.

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use super::saved::{Saved, SavedError, SavedList, SavedValue};
use super::{
    LAST_NEW_ARCHIVE, LEAVE_OUT_DOWNLOAD_MARK, Settings, ZIP_WRITE_PROFILE, ZipWriteProfile,
};
use crate::archive::credentials::CredentialId;
use crate::archive::preset::{
    CreatePreset, ExtractPreset, PasswordPolicy, Preset, PresetError, PresetFile, PresetKind,
};

/// An object with the ID of the default preset of each kind.
pub(super) const DEFAULT_PRESETS: &str = "default_presets";
/// An object with the digest of the approved programs for a preset's ID.
/// The digest, not a yes: a preset that gets other programs, in an editor or
/// by a change of the file, is not approved any more.
pub(super) const APPROVED_PROGRAMS: &str = "approved_preset_programs";
/// An object whose keys are the IDs of the presets in the Drop Bar (#103).
pub(super) const DROP_BAR_PRESETS: &str = "drop_bar_presets";
/// The most presets the Drop Bar shows. More would not fit beside each
/// other in a window at its smallest width.
pub const DROP_BAR_LIMIT: usize = 6;

impl SavedValue for Preset {
    const KEY: &'static str = "presets";

    fn read(value: &Value) -> Result<Self, String> {
        Self::from_value(value).map_err(|error| error.to_string())
    }

    fn write(&self) -> Value {
        self.to_value()
    }
}

/// What an import does with a preset whose name is in use.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NameInUse {
    /// Give it the first free name: "Release 2".
    #[default]
    Number,
    /// Import nothing.
    Refuse,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportedPreset {
    pub id: String,
    /// The name in the file.
    pub original: String,
    /// The name it has now.
    pub name: String,
}

/// What identifies a preset's programs, or `None` when it runs none.
fn programs_digest(preset: &Preset) -> Option<String> {
    let programs = &preset.after()?.programs;
    if programs.is_empty() {
        return None;
    }
    let json = serde_json::to_vec(programs).expect("programs have only text, numbers and paths");
    Some(super::hex_encode(&Sha256::digest(json)))
}

impl Settings {
    pub fn presets(&self) -> SavedList<Preset> {
        self.saved()
    }

    /// Save the presets. What belongs to one that is gone goes too: its
    /// approval and its place as a default.
    pub fn set_presets(&mut self, presets: &SavedList<Preset>) {
        self.set_saved(presets);
        for key in [DEFAULT_PRESETS, APPROVED_PROGRAMS, DROP_BAR_PRESETS] {
            let keep = |key_: &String, value: &Value| {
                let id = if key == DEFAULT_PRESETS {
                    value.as_str()
                } else {
                    Some(key_.as_str())
                };
                id.is_some_and(|id| presets.get(id).is_some())
            };
            self.change_object(key, |object| object.retain(|key, value| keep(key, value)));
        }
    }

    /// The ID of the default preset of a kind. The preset itself may be
    /// gone or of a newer version: see [`Self::default_preset`].
    pub fn default_preset_id(&self, kind: PresetKind) -> Option<&str> {
        self.values.get(DEFAULT_PRESETS)?.get(kind.name())?.as_str()
    }

    /// The default preset of a kind, when there is one this version can
    /// use. It is a proposal for the desktop: the command line uses a preset
    /// only when it is named.
    pub fn default_preset(&self, kind: PresetKind) -> Option<Saved<Preset>> {
        let id = self.default_preset_id(kind)?;
        self.presets()
            .get(id)
            .filter(|saved| {
                saved
                    .value
                    .as_ref()
                    .is_ok_and(|preset| preset.kind() == kind)
            })
            .cloned()
    }

    /// Make the preset with `id` the default of its kind.
    pub fn set_default_preset(&mut self, id: &str) -> Result<PresetKind, SavedError> {
        let kind = self
            .presets()
            .get(id)
            .and_then(|saved| saved.value.as_ref().ok().map(Preset::kind))
            .ok_or(SavedError::NotFound)?;
        self.change_object(DEFAULT_PRESETS, |defaults| {
            defaults.insert(kind.name().into(), id.into());
        });
        Ok(kind)
    }

    pub fn clear_default_preset(&mut self, kind: PresetKind) {
        self.change_object(DEFAULT_PRESETS, |defaults| {
            defaults.remove(kind.name());
        });
    }

    /// The presets in the Drop Bar, in the order of the list, that this
    /// version can use. At most [`DROP_BAR_LIMIT`].
    pub fn drop_bar_presets(&self) -> Vec<Saved<Preset>> {
        let Some(chosen) = self.values.get(DROP_BAR_PRESETS).and_then(Value::as_object) else {
            return Vec::new();
        };
        self.presets()
            .items()
            .iter()
            .filter(|saved| chosen.contains_key(&saved.id) && saved.value.is_ok())
            .take(DROP_BAR_LIMIT)
            .cloned()
            .collect()
    }

    /// Whether the preset with `id` is in the Drop Bar.
    pub fn in_drop_bar(&self, id: &str) -> bool {
        self.values
            .get(DROP_BAR_PRESETS)
            .and_then(|chosen| chosen.get(id))
            .is_some()
    }

    /// Show the preset with `id` in the Drop Bar, or take it out. A full
    /// Drop Bar takes no more.
    pub fn set_in_drop_bar(&mut self, id: &str, on: bool) -> Result<(), SavedError> {
        if !on {
            self.change_object(DROP_BAR_PRESETS, |chosen| {
                chosen.remove(id);
            });
            return Ok(());
        }
        if self
            .presets()
            .get(id)
            .is_none_or(|saved| saved.value.is_err())
        {
            return Err(SavedError::NotFound);
        }
        if !self.in_drop_bar(id) && self.drop_bar_presets().len() >= DROP_BAR_LIMIT {
            return Err(SavedError::DropBarFull);
        }
        self.change_object(DROP_BAR_PRESETS, |chosen| {
            chosen.insert(id.into(), Value::Bool(true));
        });
        Ok(())
    }

    /// Whether the user approved the programs the preset has now. A preset
    /// without programs needs no approval.
    pub fn preset_programs_approved(&self, saved: &Saved<Preset>) -> bool {
        let Ok(preset) = &saved.value else {
            return false;
        };
        let Some(digest) = programs_digest(preset) else {
            return true;
        };
        self.values
            .get(APPROVED_PROGRAMS)
            .and_then(|approved| approved.get(&saved.id))
            .and_then(Value::as_str)
            == Some(&digest)
    }

    /// Remember that the user approved the programs the preset has now:
    /// they typed them, or were shown them and agreed.
    pub fn approve_preset_programs(&mut self, id: &str) {
        let digest = self
            .presets()
            .get(id)
            .and_then(|saved| saved.value.as_ref().ok().and_then(programs_digest));
        self.change_object(APPROVED_PROGRAMS, |approved| {
            match digest {
                Some(digest) => approved.insert(id.into(), digest.into()),
                None => approved.remove(id),
            };
        });
    }

    /// Editing the program list on Mac requires a fresh local decision,
    /// even if a later edit restores the earlier arguments.
    #[cfg(target_os = "macos")]
    pub fn revoke_preset_programs(&mut self, id: &str) {
        self.change_object(APPROVED_PROGRAMS, |approved| {
            approved.remove(id);
        });
    }

    /// Copy a preset under a free name, after the original. The copy of
    /// approved programs is approved.
    pub fn duplicate_preset(&mut self, id: &str) -> Result<String, SavedError> {
        let mut presets = self.presets();
        let approved = presets
            .get(id)
            .is_some_and(|saved| self.preset_programs_approved(saved));
        let copy = presets.duplicate(id)?;
        self.set_presets(&presets);
        if approved {
            self.approve_preset_programs(&copy);
        }
        Ok(copy)
    }

    /// Remove a preset. The result is the password of its that no other
    /// preset uses, for the caller to delete from the credential store.
    pub fn remove_preset(&mut self, id: &str) -> Result<Option<CredentialId>, SavedError> {
        let mut presets = self.presets();
        let stored = |saved: &Saved<Preset>| match saved.value.as_ref().ok()?.password()? {
            PasswordPolicy::Stored(id) => Some(id.clone()),
            PasswordPolicy::None | PasswordPolicy::Ask => None,
        };
        let credential = presets.get(id).ok_or(SavedError::NotFound).map(stored)?;
        presets.remove(id);
        self.set_presets(&presets);
        // A preset this version cannot read may use it too.
        Ok(credential.filter(|credential| {
            presets.items().iter().all(|saved| match &saved.value {
                Ok(_) => stored(saved).as_ref() != Some(credential),
                Err(_) => saved
                    .stored_value()
                    .is_none_or(|value| !value.to_string().contains(credential.as_str())),
            })
        }))
    }

    /// Add every preset of `file`, or none. Each gets a new ID, and no
    /// program of one is approved.
    pub fn import_presets(
        &mut self,
        file: &PresetFile,
        in_use: NameInUse,
    ) -> Result<Vec<ImportedPreset>, PresetError> {
        let mut presets = self.presets();
        let mut imported = Vec::with_capacity(file.presets.len());
        for (index, named) in file.presets.iter().enumerate() {
            let refused = |error: SavedError| PresetError::InFile {
                position: index + 1,
                name: named.name.clone(),
                reason: error.to_string(),
            };
            let id = match presets.add(&named.name, named.preset.clone()) {
                Err(SavedError::NameTaken) if in_use == NameInUse::Number => {
                    let name = presets.free_name(&named.name);
                    presets.add(&name, named.preset.clone())
                }
                other => other,
            }
            .map_err(refused)?;
            let name = presets
                .get(&id)
                .map(|saved| saved.name.clone())
                .unwrap_or_default();
            imported.push(ImportedPreset {
                id,
                original: named.name.clone(),
                name,
            });
        }
        self.set_presets(&presets);
        Ok(imported)
    }

    /// The choices for an extraction the user made in the settings; what
    /// they did not choose is `None`.
    pub fn extraction_choices(&self) -> ExtractPreset {
        ExtractPreset {
            apple_double: self.saved_apple_double(),
            leave_out_download_mark: self
                .values
                .get(LEAVE_OUT_DOWNLOAD_MARK)
                .and_then(Value::as_bool),
            ..ExtractPreset::default()
        }
    }

    /// What New Archive starts with: the choices of the last one, in a
    /// preset's terms. Choices of a newer version count as none.
    pub fn last_new_archive(&self) -> Option<CreatePreset> {
        match Preset::from_value(self.values.get(LAST_NEW_ARCHIVE)?) {
            Ok(Preset::Create(choices)) => Some(choices),
            _ => None,
        }
    }

    /// Remember the choices of a new archive. Where a password comes from
    /// is never among them.
    pub fn set_last_new_archive(&mut self, choices: CreatePreset) {
        let choices = Preset::Create(CreatePreset {
            password: None,
            encrypt_names: None,
            ..choices
        });
        self.values
            .insert(LAST_NEW_ARCHIVE.into(), choices.to_value());
    }

    /// The ZIP write profile the user chose, or `None`.
    pub fn saved_zip_write_profile(&self) -> Option<ZipWriteProfile> {
        self.values
            .contains_key(ZIP_WRITE_PROFILE)
            .then(|| self.zip_write_profile())
    }

    /// Change the object under `key`, which is removed when it gets empty.
    fn change_object(&mut self, key: &str, change: impl FnOnce(&mut Map<String, Value>)) {
        let mut object = match self.values.remove(key) {
            Some(Value::Object(object)) => object,
            _ => Map::new(),
        };
        change(&mut object);
        if !object.is_empty() {
            self.values.insert(key.into(), Value::Object(object));
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::archive::post_action::{PostActionPlan, ProgramAction};
    use crate::archive::preset::{NamedPreset, PresetFormat};

    fn settings(values: Value) -> Settings {
        let Value::Object(values) = values else {
            panic!("settings are an object");
        };
        Settings { values }
    }

    #[test]
    fn the_choices_of_the_last_new_archive_come_back_without_a_password() {
        let mut settings = Settings::default();
        assert_eq!(settings.last_new_archive(), None);
        let choices = CreatePreset {
            format: Some(PresetFormat::SevenZip),
            destination: Some(crate::archive::preset::DestinationPolicy::Folder(
                std::env::temp_dir(),
            )),
            ..CreatePreset::default()
        };
        settings.set_last_new_archive(CreatePreset {
            password: Some(crate::archive::preset::PasswordPolicy::Ask),
            encrypt_names: Some(true),
            ..choices.clone()
        });
        assert_eq!(settings.last_new_archive(), Some(choices));

        // A newer version may write a format that this one does not know.
        settings.values[LAST_NEW_ARCHIVE] = json!({"kind": "create", "format": "future"});
        assert_eq!(settings.last_new_archive(), None);
        settings.reset_owned();
        assert!(!settings.values.contains_key(LAST_NEW_ARCHIVE));
    }

    fn runs(program: &str) -> Preset {
        Preset::Create(CreatePreset {
            after: Some(PostActionPlan {
                programs: vec![ProgramAction::new(program)],
                ..PostActionPlan::default()
            }),
            ..CreatePreset::default()
        })
    }

    fn add(settings: &mut Settings, name: &str, preset: Preset) -> String {
        let mut presets = settings.presets();
        let id = presets.add(name, preset).unwrap();
        settings.set_presets(&presets);
        id
    }

    fn approved(settings: &Settings, id: &str) -> bool {
        settings.preset_programs_approved(settings.presets().get(id).unwrap())
    }

    #[test]
    fn the_drop_bar_keeps_usable_presets_in_list_order_and_forgets_removed_ones() {
        let mut settings = settings(json!({}));
        let ids: Vec<_> = (1..=DROP_BAR_LIMIT + 1)
            .map(|n| {
                add(
                    &mut settings,
                    &format!("P{n}"),
                    Preset::Create(CreatePreset::default()),
                )
            })
            .collect();
        assert!(settings.drop_bar_presets().is_empty());
        // Chosen in reverse order, shown in the order of the list.
        for id in ids[..DROP_BAR_LIMIT].iter().rev() {
            settings.set_in_drop_bar(id, true).unwrap();
        }
        let names: Vec<_> = settings
            .drop_bar_presets()
            .into_iter()
            .map(|saved| saved.name)
            .collect();
        assert_eq!(names, ["P1", "P2", "P3", "P4", "P5", "P6"]);
        // Full: one more is refused, and one already there is no change.
        assert_eq!(
            settings.set_in_drop_bar(&ids[DROP_BAR_LIMIT], true),
            Err(SavedError::DropBarFull)
        );
        assert_eq!(settings.set_in_drop_bar(&ids[0], true), Ok(()));
        assert_eq!(
            settings.set_in_drop_bar("gone", true),
            Err(SavedError::NotFound)
        );

        settings.set_in_drop_bar(&ids[1], false).unwrap();
        assert!(!settings.in_drop_bar(&ids[1]));
        settings.remove_preset(&ids[0]).unwrap();
        assert!(!settings.in_drop_bar(&ids[0]));
        assert_eq!(settings.drop_bar_presets().len(), DROP_BAR_LIMIT - 2);
        assert_eq!(settings.set_in_drop_bar(&ids[DROP_BAR_LIMIT], true), Ok(()));

        // A preset this version cannot read is not shown, and stays chosen.
        let mut newer = super::tests::settings(json!({
            "presets": [{"id": "n", "name": "Newer", "value": {"version": 5, "kind": "create"}}],
            "drop_bar_presets": {"n": true},
        }));
        assert!(newer.drop_bar_presets().is_empty());
        assert!(newer.in_drop_bar("n"));
        newer.reset_owned();
        assert!(!newer.in_drop_bar("n"));
    }

    /// A newer ArcForge wrote these; this one shows why it cannot use them
    /// and changes nothing in them.
    #[test]
    fn a_newer_preset_survives_every_change_and_the_export() {
        let newer = json!({"version": 5, "kind": "create", "swarm": {"nodes": 3}});
        let damaged = json!({"version": 1, "kind": "create", "password": "letmein"});
        let mut settings = settings(json!({
            "presets": [
                {"id": "a", "name": "Newer", "value": newer},
                {"id": "b", "name": "Damaged", "value": damaged},
                {"id": "c", "name": "Shared", "value": {"version": 1, "kind": "create"}, "team": 4},
            ],
        }));
        let presets = settings.presets();
        let [newer_item, damaged_item, shared_item] = presets.items() else {
            panic!("three presets");
        };
        assert!(
            newer_item
                .value
                .as_ref()
                .unwrap_err()
                .contains("newer ArcForge")
        );
        assert!(!damaged_item.value.as_ref().unwrap_err().contains("letmein"));
        let text = PresetFile::export(&[newer_item]).unwrap();
        let exported: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(exported["presets"][0]["preset"], newer);
        for (item, reason) in [
            (damaged_item, "never holds a password"),
            (shared_item, "team"),
        ] {
            let error = PresetFile::export(&[item]).unwrap_err().to_string();
            assert!(error.contains(reason), "{error}");
            assert!(!error.contains("letmein"), "{error}");
        }

        let mut renamed = presets.clone();
        renamed.rename("a", "Later").unwrap();
        settings.set_presets(&renamed);
        assert_eq!(settings.values["presets"][0]["value"], newer);
        assert_eq!(settings.values["presets"][1]["value"], damaged);
        assert_eq!(settings.values["presets"][2]["team"], 4);
        assert_eq!(
            settings.set_default_preset("a"),
            Err(SavedError::NotFound),
            "its kind is not known"
        );
    }

    #[test]
    fn an_approval_is_for_the_programs_the_user_saw() {
        let mut settings = Settings::default();
        let id = add(&mut settings, "Release", runs("/opt/upload"));
        assert!(!approved(&settings, &id));
        settings.approve_preset_programs(&id);
        assert!(approved(&settings, &id));

        // Another setting changes nothing, another program does.
        let mut presets = settings.presets();
        let Preset::Create(mut preset) = runs("/opt/upload") else {
            unreachable!();
        };
        preset.format = Some(PresetFormat::SevenZip);
        presets.replace(&id, Preset::Create(preset)).unwrap();
        settings.set_presets(&presets);
        assert!(approved(&settings, &id));
        presets.replace(&id, runs("/opt/other")).unwrap();
        settings.set_presets(&presets);
        assert!(!approved(&settings, &id));

        // No programs, no question.
        let plain = add(
            &mut settings,
            "Plain",
            Preset::Create(CreatePreset::default()),
        );
        assert!(approved(&settings, &plain));
    }

    #[test]
    fn an_import_approves_nothing_and_keeps_every_name_apart() {
        let mut settings = Settings::default();
        let first = add(&mut settings, "Release", runs("/opt/upload"));
        settings.approve_preset_programs(&first);
        let file = PresetFile {
            presets: ["Release", "release", "New"]
                .map(|name| NamedPreset {
                    name: name.into(),
                    preset: runs("/opt/upload"),
                })
                .to_vec(),
        };
        let before = settings.clone();
        let error = settings
            .import_presets(&file, NameInUse::Refuse)
            .unwrap_err()
            .to_string();
        assert!(error.contains("Release"), "{error}");
        assert_eq!(settings, before);

        let imported = settings.import_presets(&file, NameInUse::Number).unwrap();
        let names: Vec<_> = imported.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, ["Release 2", "release 3", "New"]);
        for item in &imported {
            assert!(!approved(&settings, &item.id), "{item:?}");
        }
        assert!(approved(&settings, &first));
    }

    /// A name with a line break or two spaces is the one it is saved as.
    #[test]
    fn an_import_numbers_a_name_that_is_in_use_with_other_spaces() {
        let mut settings = Settings::default();
        let plain = || Preset::Create(CreatePreset::default());
        add(&mut settings, "Weekly report", plain());
        let file = PresetFile {
            presets: ["Weekly  report", " Weekly\nreport "]
                .map(|name| NamedPreset {
                    name: name.into(),
                    preset: plain(),
                })
                .to_vec(),
        };
        let imported = settings.import_presets(&file, NameInUse::Number).unwrap();
        let names: Vec<_> = imported.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, ["Weekly report 2", "Weekly report 3"]);
    }

    #[test]
    fn an_import_that_does_not_fit_changes_nothing() {
        let mut settings = Settings::default();
        for number in 0..99 {
            add(
                &mut settings,
                &format!("Preset {number}"),
                Preset::Create(CreatePreset::default()),
            );
        }
        let file = PresetFile {
            presets: ["One", "Two"]
                .map(|name| NamedPreset {
                    name: name.into(),
                    preset: Preset::Create(CreatePreset::default()),
                })
                .to_vec(),
        };
        let before = settings.clone();
        settings
            .import_presets(&file, NameInUse::Number)
            .unwrap_err();
        assert_eq!(settings, before);
    }

    #[test]
    fn a_default_goes_with_its_preset() {
        let mut settings = Settings::default();
        let create = add(
            &mut settings,
            "Create",
            Preset::Create(CreatePreset::default()),
        );
        let extract = add(
            &mut settings,
            "Extract",
            Preset::Extract(ExtractPreset::default()),
        );
        assert_eq!(settings.default_preset(PresetKind::Create), None);
        assert_eq!(settings.set_default_preset(&create), Ok(PresetKind::Create));
        assert_eq!(
            settings.set_default_preset(&extract),
            Ok(PresetKind::Extract)
        );
        let name = |settings: &Settings, kind| settings.default_preset(kind).map(|item| item.name);
        assert_eq!(
            name(&settings, PresetKind::Create).as_deref(),
            Some("Create")
        );
        settings.remove_preset(&create).unwrap();
        assert_eq!(name(&settings, PresetKind::Create), None);
        assert_eq!(
            name(&settings, PresetKind::Extract).as_deref(),
            Some("Extract")
        );
        settings.clear_default_preset(PresetKind::Extract);
        assert_eq!(name(&settings, PresetKind::Extract), None);
        assert!(!settings.values.contains_key(DEFAULT_PRESETS));
    }

    #[test]
    fn a_copy_keeps_the_approval_and_the_last_preset_gives_back_the_password() {
        let credential = CredentialId::new().unwrap();
        let Preset::Create(mut preset) = runs("/opt/upload") else {
            unreachable!();
        };
        preset.password = Some(PasswordPolicy::Stored(credential.clone()));
        let mut settings = Settings::default();
        let id = add(&mut settings, "Release", Preset::Create(preset));
        settings.approve_preset_programs(&id);
        let copy = settings.duplicate_preset(&id).unwrap();
        assert!(approved(&settings, &copy));
        assert_eq!(settings.remove_preset(&id), Ok(None));
        assert_eq!(settings.remove_preset(&copy), Ok(Some(credential)));
        assert_eq!(settings.remove_preset(&copy), Err(SavedError::NotFound));
        assert!(!settings.values.contains_key(APPROVED_PROGRAMS));
    }

    #[test]
    fn a_reset_takes_the_presets_and_what_belongs_to_them() {
        let mut settings = settings(json!({"from_a_newer_version": true}));
        let id = add(&mut settings, "Release", runs("/opt/upload"));
        settings.approve_preset_programs(&id);
        settings.set_default_preset(&id).unwrap();
        settings.reset_owned();
        assert_eq!(
            Value::Object(settings.values),
            json!({"from_a_newer_version": true})
        );
    }

    /// The free edition shows no presets, so its reset does not take them
    /// from the full one, which reads the same file.
    #[test]
    fn a_reset_in_the_free_edition_keeps_the_presets() {
        let mut settings = settings(json!({}));
        let id = add(&mut settings, "Release", runs("/opt/upload"));
        settings.approve_preset_programs(&id);
        settings.set_default_preset(&id).unwrap();
        let presets = settings.values.clone();
        settings.set_list_every_volume(true);
        settings.reset_owned_in(crate::BuildVariant::Free.into());
        assert_eq!(settings.values, presets);
    }
}
