//! The window that edits one saved preset (#48).
//!
//! A preset sets only what it names, so every choice starts with "Not set".
//! The options of a choice are complete presets: the one on screen is the
//! option that equals the current preset. The Mac editor keeps a draft
//! until Save. Other hosts save each change.
//! Nothing here opens an archive or runs a program.

use std::path::{Path, PathBuf};

use arcforge_core::BuildVariant;
use arcforge_core::archive::post_action::{
    PostActionPlan, ProgramAction, SourceAction, display_path,
};
use arcforge_core::archive::preset::{
    CreateOutputs, CreatePreset, CreateRequest, DestinationPolicy, ExtractPreset, ExtractRequest,
    PasswordPolicy, Preset, PresetFormat, PresetKind, PresetLevel, PresetProblem, PresetSetting,
    ResolvedValue, UsedPreset, ZipCompression, resolve_create, resolve_extract,
};
use arcforge_core::archive::rar::{
    RAR_RECOVERY_RECORDS, RAR_RECOVERY_VOLUMES, RarRecoveryVolumes, RarVersion,
};
use arcforge_core::archive::sevenz::{SEVENZ_DICTIONARIES, SEVENZ_THREADS, SOLID_BLOCK_BYTES};
use arcforge_core::archive::tar::TarVariant;
use arcforge_core::archive::{
    FilterRules, MAX_SPLIT_ZIP_VOLUME_SIZE, Placement, VOLUME_SIZES, VolumeKind, escape_display,
    password_formats,
};
use arcforge_core::settings::AppleDoublePolicy;
use arcforge_core::settings::saved::Saved;
use arcforge_form::{Control, Form, FormEvent, Page, Row, Table, TableRow};

use super::presets::PresetPath;
use super::settings::{column, press, row, table_button};
use crate::extract_into::{FILE_CHOICES, FOLDER_CHOICES, choice_label};
use crate::new_archive::platform_case;
use crate::preferences::{self, PresetChange};
use crate::{ArchiveWorkspace, display, native_path, relocation};

mod arguments;
#[cfg(target_os = "macos")]
mod macos;

/// The rows' keys. They are not those of Settings: the rows are in another
/// window.
mod key {
    pub const NAME: u16 = 1;
    pub const DEFAULT: u16 = 2;
    pub const DESTINATION: u16 = 3;
    pub const OUTPUTS: u16 = 4;
    pub const PLACEMENT: u16 = 5;
    pub const FILES: u16 = 6;
    pub const FOLDERS: u16 = 7;
    pub const NAME_PATTERN: u16 = 8;
    pub const SAVE_PATTERN: u16 = 9;
    pub const FORMAT: u16 = 10;
    pub const COMPRESSION: u16 = 11;
    pub const LEVEL: u16 = 12;
    pub const ZIP64: u16 = 13;
    pub const TAR_FORMAT: u16 = 14;
    pub const SOLID: u16 = 15;
    pub const VOLUME_SIZE: u16 = 16;
    pub const RECOVERY_RECORD: u16 = 17;
    pub const RECOVERY_VOLUMES: u16 = 18;
    pub const VOLUME_KIND: u16 = 19;
    pub const FILTER: u16 = 20;
    pub const GITIGNORE: u16 = 21;
    pub const FLAT: u16 = 22;
    pub const EMPTY_FOLDERS: u16 = 23;
    pub const METADATA: u16 = 24;
    pub const MAC_METADATA: u16 = 25;
    pub const DOWNLOAD_MARK: u16 = 26;
    pub const DICTIONARY: u16 = 27;
    pub const THREADS: u16 = 28;
    pub const SOLID_BLOCK: u16 = 29;
    pub const PASSWORD: u16 = 30;
    pub const ENCRYPT_NAMES: u16 = 31;
    pub const PROGRAMS: u16 = 40;
    pub const ARGUMENTS: u16 = 41;
    pub const TIME_LIMIT: u16 = 42;
    pub const ALLOW: u16 = 43;
    pub const SOURCES: u16 = 44;
    pub const REVEAL: u16 = 45;
    pub const NOTIFY: u16 = 46;
    pub const DROP_BAR: u16 = 47;
}

/// The buttons of the programs.
mod button {
    pub const ADD: u16 = 1;
    pub const REMOVE: u16 = 2;
    pub const UP: u16 = 3;
    pub const DOWN: u16 = 4;
}

const NOT_SET: &str = "Not set";

/// What saves a changed copy of the actions.
type PlanChange<'a> = dyn Fn(&dyn Fn(&mut PostActionPlan)) -> Act + 'a;

pub(in crate::forms) struct State {
    pub(super) id: String,
    #[cfg(target_os = "macos")]
    draft: Option<macos::Draft>,
    page: usize,
    /// The selected program, by its position.
    program: Option<usize>,
    /// The Windows editor previews every keystroke. Only Save changes the rule.
    pattern_draft: Option<String>,
    /// A text that was refused: its row, what was typed, and why.
    refused: Option<(u16, String, String)>,
}

impl State {
    pub(in crate::forms) fn new(id: String) -> Self {
        Self {
            id,
            #[cfg(target_os = "macos")]
            draft: None,
            page: 0,
            program: None,
            pattern_draft: None,
            refused: None,
        }
    }

    /// At the page Afterward, which is the last one.
    pub(in crate::forms) fn at_afterward(id: String) -> Self {
        Self {
            page: usize::MAX,
            ..Self::new(id)
        }
    }

    fn refused(&self, row: u16) -> Option<(&str, &str)> {
        #[cfg(target_os = "macos")]
        if let Some(draft) = &self.draft
            && row != key::DROP_BAR
        {
            if row == key::ARGUMENTS {
                let (text, reason) = draft.arguments.get(self.program?)?.as_ref()?;
                return Some((text, reason.as_deref()?));
            }
            return draft
                .invalid
                .get(&row)
                .map(|(text, reason)| (text.as_str(), reason.as_str()));
        }
        self.refused
            .as_ref()
            .filter(|(refused, ..)| *refused == row)
            .map(|(_, text, reason)| (text.as_str(), reason.as_str()))
    }

    fn validate_field(&mut self, row: u16, rejected: Option<(String, String)>) {
        #[cfg(target_os = "macos")]
        if let Some(draft) = &mut self.draft {
            if row == key::ARGUMENTS {
                if let Some((_, reason)) = self
                    .program
                    .and_then(|index| draft.arguments.get_mut(index))
                    .and_then(Option::as_mut)
                {
                    *reason = rejected.map(|(_, reason)| reason);
                }
                return;
            }
            if let Some(pair) = rejected {
                draft.invalid.insert(row, pair);
            } else {
                draft.invalid.remove(&row);
            }
            return;
        }
        self.refused = rejected.map(|(text, reason)| (row, text, reason));
    }

    fn live_validation(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.draft.is_some()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }
}

/// What choosing an option does.
enum Act {
    Save(Box<Preset>),
    /// Choose a path in the system's panel first.
    Choose(PresetPath),
    /// Ask for a password and keep it in the credential store.
    Remember,
}

/// A row, and what its options do.
struct Line {
    row: Row,
    acts: Vec<Act>,
}

impl From<Row> for Line {
    fn from(row: Row) -> Self {
        Self {
            row,
            acts: Vec::new(),
        }
    }
}

impl Line {
    fn words(mut self, keywords: &'static [&'static str]) -> Self {
        self.row.keywords = keywords;
        self
    }

    /// One more option at the end of a choice.
    fn and(mut self, label: &str, act: Act) -> Self {
        if let Control::Choice { options, .. } = &mut self.row.control {
            options.push(platform_case(label));
            self.acts.push(act);
        }
        self
    }
}

/// The values of one preset, and how to put a changed copy back into one.
struct Values<'a, K> {
    values: &'a K,
    wrap: fn(K) -> Preset,
    problems: &'a [PresetProblem],
}

impl<K: Clone> Values<'_, K> {
    fn with(&self, change: impl FnOnce(&mut K)) -> Act {
        let mut values = self.values.clone();
        change(&mut values);
        Act::Save(Box::new((self.wrap)(values)))
    }

    /// A choice for one setting: "Not set", then `offered`. A value that is
    /// not among them, from a file or the command line, is one more option.
    fn choice<T: Clone + PartialEq>(
        &self,
        key: u16,
        setting: PresetSetting,
        detail: &str,
        field: fn(&mut K) -> &mut Option<T>,
        offered: Vec<(T, String)>,
        other: impl FnOnce(&T) -> String,
    ) -> Line {
        let current = field(&mut self.values.clone()).clone();
        let mut options = vec![NOT_SET.to_owned()];
        let mut acts = vec![self.with(|values| *field(values) = None)];
        let mut selected = 0;
        for (value, label) in offered {
            if current.as_ref() == Some(&value) {
                selected = options.len();
            }
            options.push(label);
            acts.push(self.with(|values| *field(values) = Some(value)));
        }
        if let Some(current) = current
            && selected == 0
        {
            selected = options.len();
            options.push(other(&current));
            acts.push(self.with(|_| {}));
        }
        Line {
            row: row(
                key,
                setting.label(),
                self.problem(setting).unwrap_or_else(|| detail.to_owned()),
                Control::Choice { options, selected },
            ),
            acts,
        }
    }

    fn on_off(
        &self,
        key: u16,
        setting: PresetSetting,
        detail: &str,
        field: fn(&mut K) -> &mut Option<bool>,
    ) -> Line {
        let offered = vec![(true, "On".to_owned()), (false, "Off".to_owned())];
        self.choice(key, setting, detail, field, offered, |_| String::new())
    }

    /// Why the preset cannot be used because of this setting.
    fn problem(&self, setting: PresetSetting) -> Option<String> {
        self.problems
            .iter()
            .find(|problem| problem.setting == setting)
            .map(|problem| format!("Cannot be used: {}.", problem.reason))
    }

    fn destination(&self, field: fn(&mut K) -> &mut Option<DestinationPolicy>, at: &str) -> Line {
        self.choice(
            key::DESTINATION,
            PresetSetting::Destination,
            "Without a folder here ArcForge asks, as it does without the preset.",
            field,
            vec![
                (DestinationPolicy::Ask, "Ask each time".into()),
                (DestinationPolicy::Beside, at.into()),
            ],
            |policy| match policy {
                DestinationPolicy::Folder(folder) => native_path::bounded(folder),
                DestinationPolicy::Ask | DestinationPolicy::Beside => String::new(),
            },
        )
        .words(&["folder", "save to", "where"])
        .and("Choose Folder…", Act::Choose(PresetPath::Destination))
    }

    fn filter(
        &self,
        field: fn(&mut K) -> &mut Option<FilterRules>,
        saved: &[Saved<FilterRules>],
        detail: &str,
    ) -> Line {
        let offered = saved
            .iter()
            .filter_map(|item| Some((item.value.clone().ok()?, escape_display(&item.name))))
            .collect();
        self.choice(
            key::FILTER,
            PresetSetting::Filter,
            detail,
            field,
            offered,
            |_| "Its own rules".into(),
        )
        .words(&["rules", "exclude", "only", "pattern"])
    }
}

/// The preset's own copy of its plan, and where a changed one goes.
fn with_after(preset: &Preset, plan: PostActionPlan) -> Preset {
    let after = (!plan.is_empty()).then_some(plan);
    let mut preset = preset.clone();
    match &mut preset {
        Preset::Create(values) => values.after = after,
        Preset::Extract(values) => values.after = after,
    }
    preset
}

fn set_password(preset: &mut Preset, policy: PasswordPolicy) {
    match preset {
        Preset::Create(values) => values.password = Some(policy),
        Preset::Extract(values) => values.password = Some(policy),
    }
}

/// What the format has no use for goes when the format changes, so a preset
/// does not become one that cannot be used.
fn set_format(values: &mut CreatePreset, format: Option<PresetFormat>) {
    values.format = format;
    let format = format.unwrap_or_default();
    let takes = |setting| format.takes(setting);
    if !takes(PresetSetting::Compression) {
        values.compression = None;
    }
    if !takes(PresetSetting::Zip64) {
        values.zip64 = None;
    }
    if !takes(PresetSetting::TarFormat) {
        values.tar_format = None;
    }
    if !takes(PresetSetting::Solid) {
        values.solid = None;
    }
    if !takes(PresetSetting::DictionarySize) {
        values.dictionary_size = None;
    }
    if !takes(PresetSetting::Threads) {
        values.threads = None;
    }
    if !takes(PresetSetting::SolidBlockSize) {
        values.solid_block_size = None;
    }
    if !takes(PresetSetting::VolumeSize) {
        values.volume_size = None;
    }
    if !takes(PresetSetting::VolumeKind) {
        values.volume_kind = None;
    }
    if !takes(PresetSetting::RecoveryRecord) {
        values.recovery_record = None;
    }
    if !takes(PresetSetting::RecoveryVolumes) {
        values.recovery_volumes = None;
    }
    if !takes(PresetSetting::Password) {
        values.password = None;
    }
    if !takes(PresetSetting::EncryptNames) {
        values.encrypt_names = None;
    }
    if values.outputs == Some(CreateOutputs::Each) && !format.writes_each() {
        values.outputs = None;
    }
    // The same number means another effort in another format.
    values.level = None;
}

/// The problems of the settings themselves. The folder and the credential
/// store are looked at when the preset is used.
fn problems(preset: &Preset, settings: &arcforge_core::settings::Settings) -> Vec<PresetProblem> {
    match preset {
        Preset::Create(values) => resolve_create(
            &CreateRequest {
                preset: Some(UsedPreset {
                    name: "",
                    values,
                    programs_approved: true,
                }),
                ..CreateRequest::default()
            },
            settings,
        )
        .static_problems()
        .to_vec(),
        Preset::Extract(values) => resolve_extract(
            &ExtractRequest {
                explicit: ExtractPreset::default(),
                path: None,
                password_given: false,
                preset: Some(UsedPreset {
                    name: "",
                    values,
                    programs_approved: true,
                }),
                archive: Path::new(""),
            },
            settings,
        )
        .static_problems()
        .to_vec(),
    }
}

/// How long a program may run.
const TIME_LIMITS: [(u32, &str); 5] = [
    (60, "1 minute"),
    (10 * 60, "10 minutes"),
    (60 * 60, "1 hour"),
    (24 * 60 * 60, "1 day"),
    (7 * 24 * 60 * 60, "7 days"),
];

struct Section {
    title: &'static str,
    symbol: &'static str,
    lines: Vec<Line>,
}

impl ArchiveWorkspace {
    /// The preset of the open window. It is gone when the command line
    /// removed it, and the window closes.
    fn edited_preset(&self) -> Option<&Saved<Preset>> {
        let state = self.forms.preset.as_ref()?;
        #[cfg(target_os = "macos")]
        if let Some(draft) = &state.draft {
            return Some(&draft.edit.item);
        }
        self.presets.get(&state.id)
    }

    pub(in crate::forms) fn preset_form(&mut self) -> Option<Form> {
        let state = self.forms.preset.as_ref()?;
        let Some((item, sections)) = self
            .edited_preset()
            .and_then(|item| Some((item, self.preset_sections(state, item)?)))
        else {
            self.forms.preset = None;
            return None;
        };
        Some(Form {
            title: format!("Preset “{}”", escape_display(&item.name)),
            #[cfg(target_os = "macos")]
            editor: self.preset_editor(state),
            subtitle: escape_display(&item.name),
            page: state.page.min(sections.len() - 1),
            pages: sections
                .into_iter()
                .map(|section| Page {
                    title: platform_case(section.title),
                    symbol: section.symbol,
                    rows: section.lines.into_iter().map(|line| line.row).collect(),
                    ..Page::default()
                })
                .collect(),
            search_hint: if cfg!(windows) {
                "Find a setting".into()
            } else {
                "Search".into()
            },
            accept: None,
            ..Form::default()
        })
    }

    fn preset_sections(&self, state: &State, item: &Saved<Preset>) -> Option<Vec<Section>> {
        let preset = item.value.as_ref().ok()?;
        let problems = problems(preset, &self.stored);
        let mut general = self.preset_name_lines(state, item, preset.kind());
        let mut sections = match preset {
            Preset::Create(values) => {
                let values = Values {
                    values,
                    wrap: Preset::Create,
                    problems: &problems,
                };
                general.extend(creation_lines(
                    &values,
                    state,
                    self.windows_workspace.then_some(&self.stored),
                ));
                vec![
                    Section {
                        title: "Format",
                        symbol: "doc.zipper",
                        lines: format_lines(&values),
                    },
                    Section {
                        title: "Files",
                        symbol: "doc.on.doc",
                        lines: self.creation_file_lines(&values),
                    },
                    Section {
                        title: "Password",
                        symbol: "key",
                        lines: self.password_lines(&values, |values| &mut values.password, true),
                    },
                ]
            }
            Preset::Extract(values) => {
                let values = Values {
                    values,
                    wrap: Preset::Extract,
                    problems: &problems,
                };
                general.extend(extraction_lines(&values));
                vec![
                    Section {
                        title: "Files",
                        symbol: "doc.on.doc",
                        lines: self.extraction_file_lines(&values),
                    },
                    Section {
                        title: "Password",
                        symbol: "key",
                        lines: self.password_lines(&values, |values| &mut values.password, false),
                    },
                ]
            }
        };
        sections.insert(
            0,
            Section {
                title: "General",
                symbol: "gearshape",
                lines: general,
            },
        );
        let problem = problems
            .iter()
            .find(|problem| problem.setting == PresetSetting::After)
            .map(|problem| format!("Cannot be used: {}.", problem.reason));
        sections.push(Section {
            title: "Afterward",
            symbol: "checklist",
            lines: self.after_lines(state, item, preset, problem),
        });
        Some(sections)
    }

    fn preset_name_lines(
        &self,
        state: &State,
        item: &Saved<Preset>,
        kind: PresetKind,
    ) -> Vec<Line> {
        let default = self.stored.default_preset_id(kind) == Some(item.id.as_str());
        let in_drop_bar = self.stored.in_drop_bar(&item.id);
        #[cfg(target_os = "macos")]
        let (default, in_drop_bar) = state
            .draft
            .as_ref()
            .map_or((default, in_drop_bar), |draft| {
                (
                    draft.edit.default.unwrap_or(default),
                    draft.edit.drop_bar.unwrap_or(in_drop_bar),
                )
            });
        let drop_bar_detail = state.refused(key::DROP_BAR).map_or_else(
            || match kind {
                PresetKind::Create => {
                    "Files and folders dropped on it in a window without an archive go into a new archive with this preset."
                }
                PresetKind::Extract => {
                    "An archive dropped on it in a window without an archive opens and is extracted with this preset."
                }
            },
            |(_, reason)| reason,
        );
        let refused = state.refused(key::NAME);
        let name = refused.map_or(&*item.name, |(text, _)| text);
        #[cfg(target_os = "macos")]
        let name = state
            .draft
            .as_ref()
            .and_then(|draft| draft.name.as_deref())
            .unwrap_or(name);
        let (label, detail) = match kind {
            PresetKind::Create => (
                "Start new archives with this preset",
                format!(
                    "{} proposes these settings. You can still change each of them there.",
                    platform_case("New Archive")
                ),
            ),
            PresetKind::Extract => (
                "Start extractions with this preset",
                "Extract proposes these settings. You can still change each of them there.".into(),
            ),
        };
        vec![
            row(
                key::NAME,
                "Name",
                refused.map_or("", |(_, reason)| reason),
                Control::Text {
                    value: name.to_owned(),
                    hint: String::new(),
                    live: state.live_validation(),
                },
            )
            .into(),
            row(key::DEFAULT, label, detail, Control::Toggle(default)).into(),
            row(
                key::DROP_BAR,
                "Show in the Drop Bar",
                drop_bar_detail,
                Control::Toggle(in_drop_bar),
            )
            .into(),
        ]
    }

    fn creation_file_lines(&self, values: &Values<'_, CreatePreset>) -> Vec<Line> {
        vec![
            values.filter(
                |values| &mut values.filter,
                self.saved_filters.items(),
                "Which of the chosen files and folders go into the archive. The preset keeps its own copy of the rules.",
            ),
            values
                .on_off(
                    key::GITIGNORE,
                    PresetSetting::Gitignore,
                    "Leaves out .git and what the .gitignore files name.",
                    |values| &mut values.gitignore,
                )
                .words(&["git", "ignore", "source code"]),
        ]
    }

    fn extraction_file_lines(&self, values: &Values<'_, ExtractPreset>) -> Vec<Line> {
        let metadata = |policy: &AppleDoublePolicy| preferences::mac_metadata_policy_name(*policy);
        vec![
            values.filter(
                |values| &mut values.filter,
                self.saved_filters.items(),
                "Which entries are extracted. The preset keeps its own copy of the rules.",
            ),
            values.on_off(
                key::FLAT,
                PresetSetting::Flat,
                "Puts every file directly into the destination.",
                |values| &mut values.flat,
            ),
            values.on_off(
                key::EMPTY_FOLDERS,
                PresetSetting::SkipEmptyFolders,
                "Makes no folder that would stay empty.",
                |values| &mut values.skip_empty_folders,
            ),
            values.on_off(
                key::METADATA,
                PresetSetting::PreserveMetadata,
                "By default, the system limits the permissions restored from the archive. Turn this on to restore exact permissions and report any metadata the disk cannot store.",
                |values| &mut values.preserve_metadata,
            ),
            values
                .choice(
                    key::MAC_METADATA,
                    PresetSetting::AppleDouble,
                    "What happens to the ._ files that a Mac adds to an archive.",
                    |values| &mut values.apple_double,
                    AppleDoublePolicy::AVAILABLE
                        .iter()
                        .map(|policy| (*policy, metadata(policy)))
                        .collect(),
                    metadata,
                )
                .words(&["AppleDouble", "__MACOSX", "resource fork"]),
            values
                .on_off(
                    key::DOWNLOAD_MARK,
                    PresetSetting::LeaveOutDownloadMark,
                    "Files then open without the system’s warning. Use it only for archives you trust.",
                    |values| &mut values.leave_out_download_mark,
                )
                .words(&["quarantine", "mark of the web"]),
        ]
    }

    fn password_lines<K: Clone>(
        &self,
        values: &Values<'_, K>,
        field: fn(&mut K) -> &mut Option<PasswordPolicy>,
        create: bool,
    ) -> Vec<Line> {
        let store = self.credential_store();
        let current = field(&mut values.values.clone()).clone();
        let format = match (values.wrap)(values.values.clone()) {
            Preset::Create(values) => Some(values.format.unwrap_or_default()),
            Preset::Extract(_) => None,
        };
        let takes = format.is_none_or(|format| format.takes(PresetSetting::Password));
        let detail = match (takes, store) {
            (false, _) => format!(
                "ArcForge encrypts only {} archives. Choose one of them on the Format page first.",
                password_formats()
            ),
            (true, Some(store)) => format!(
                "The password itself is never in the preset. A remembered one is in {}.",
                store.name()
            ),
            (true, None) => "The password itself is never in the preset.".into(),
        };
        let mut line = values
            .choice(
                key::PASSWORD,
                PresetSetting::Password,
                &detail,
                field,
                vec![
                    (PasswordPolicy::None, "No password".into()),
                    (
                        PasswordPolicy::Ask,
                        if create {
                            "Ask each time"
                        } else {
                            "Ask when the archive needs one"
                        }
                        .into(),
                    ),
                ],
                |_| "The remembered password".into(),
            )
            .words(&["encrypt", "keychain", "credential", "secret"]);
        if store.is_some() && !self.settings_read_only() {
            let remembered = matches!(current, Some(PasswordPolicy::Stored(_)));
            line = line.and(
                if remembered {
                    "Remember Another One…"
                } else {
                    "Remember a Password…"
                },
                Act::Remember,
            );
        }
        // A preset from a file may have one that its format cannot use, and
        // that must stay possible to take out.
        line.row.enabled = takes || current.is_some_and(|policy| policy != PasswordPolicy::None);
        let mut lines = vec![line];
        if let Preset::Create(create) = (values.wrap)(values.values.clone()) {
            let create = Values {
                values: &create,
                wrap: Preset::Create,
                problems: values.problems,
            };
            let hides = format.is_some_and(|format| format.takes(PresetSetting::EncryptNames));
            let mut names = create.on_off(
                key::ENCRYPT_NAMES,
                PresetSetting::EncryptNames,
                if takes && !hides {
                    "ZIP cannot hide file names. Choose 7z or RAR on the Format page to encrypt names."
                } else {
                    "Without the password nobody can list the files."
                },
                |values| &mut values.encrypt_names,
            );
            names.row.enabled = hides || create.values.encrypt_names == Some(true);
            lines.push(names);
        }
        lines
    }

    fn after_lines(
        &self,
        state: &State,
        item: &Saved<Preset>,
        preset: &Preset,
        problem: Option<String>,
    ) -> Vec<Line> {
        let plan = preset.after().cloned().unwrap_or_default();
        let save = |change: &dyn Fn(&mut PostActionPlan)| {
            let mut plan = plan.clone();
            change(&mut plan);
            Act::Save(Box::new(with_after(preset, plan)))
        };
        let mut lines: Vec<Line> = Vec::new();
        // What stands in the way is shown with the programs, or with the
        // files where there are none.
        let mut problem = problem;
        if BuildVariant::CURRENT.runs_programs() {
            lines.extend(self.program_lines(state, item, &plan, &save, problem.take()));
        } else if !plan.programs.is_empty() {
            // From another edition, and the preset cannot be used with them.
            lines.push(
                row(
                    key::PROGRAMS,
                    "Programs to run",
                    problem.take().unwrap_or_else(|| {
                        "This edition of ArcForge does not run programs.".into()
                    }),
                    press("Remove Programs"),
                )
                .into(),
            );
        }

        let (label, detail) = match preset.kind() {
            PresetKind::Create => (
                "Source files",
                "Only files that are in the archive unchanged are moved, after the archive was written and checked.",
            ),
            PresetKind::Extract => (
                "Extracted archive",
                "It is moved only when everything was extracted without a problem.",
            ),
        };
        let mut sources = vec![
            (SourceAction::Keep, "Stay where they are".to_owned()),
            (
                SourceAction::Trash,
                platform_case(relocation::MOVE_TO_TRASH),
            ),
        ];
        if preset.kind() == PresetKind::Extract {
            sources[0].1 = "Stays where it is".into();
        }
        if let SourceAction::Move { folder } = &plan.sources {
            sources.push((
                plan.sources.clone(),
                format!("Move to {}", native_path::bounded(folder)),
            ));
        }
        lines.push(
            Line {
                row: row(
                    key::SOURCES,
                    label,
                    problem.as_deref().unwrap_or(detail),
                    Control::Choice {
                        selected: sources
                            .iter()
                            .position(|(action, _)| *action == plan.sources)
                            .unwrap_or(0),
                        options: sources.iter().map(|(_, label)| label.clone()).collect(),
                    },
                ),
                acts: sources
                    .iter()
                    .map(|(action, _)| save(&|plan| plan.sources = action.clone()))
                    .collect(),
            }
            .words(&["delete", "trash", "recycle", "move", "originals"])
            .and("Move to a Folder…", Act::Choose(PresetPath::Sources)),
        );
        lines.push(
            row(
                key::REVEAL,
                if cfg!(target_os = "macos") {
                    "Show the result in Finder"
                } else if cfg!(windows) {
                    "Show the result in File Explorer"
                } else {
                    "Show the result in the file manager"
                },
                "Opens its folder with the result selected.",
                Control::Toggle(plan.reveal),
            )
            .into(),
        );
        lines.push(
            row(
                key::NOTIFY,
                "Show a notification",
                "A system notification when everything is finished.",
                Control::Toggle(plan.notify),
            )
            .into(),
        );
        lines
    }

    fn program_lines(
        &self,
        state: &State,
        item: &Saved<Preset>,
        plan: &PostActionPlan,
        save: &PlanChange,
        problem: Option<String>,
    ) -> Vec<Line> {
        let selected = state.program.filter(|index| *index < plan.programs.len());
        let program = selected.map(|index| &plan.programs[index]);
        let refused = state.refused(key::ARGUMENTS);
        let mut lines: Vec<Line> = Vec::new();
        let approved = self.stored.preset_programs_approved(item);
        #[cfg(target_os = "macos")]
        let approved = state.draft.as_ref().map_or(approved, |draft| {
            draft.edit.approval.unwrap_or(approved) || plan.programs.is_empty()
        });
        if !approved {
            let allow = row(
                key::ALLOW,
                "Programs from another computer",
                "ArcForge does not run them until you allow them. Look at each path and its arguments first.",
                press("Allow These Programs"),
            );
            #[cfg(target_os = "macos")]
            let allow = Row {
                enabled: state
                    .draft
                    .as_ref()
                    .is_none_or(|draft| draft.argument_error().is_none()),
                ..allow
            };
            lines.push(allow.into());
        }
        lines.push(
            Line::from(row(
                key::PROGRAMS,
                "Programs to run",
                problem.unwrap_or_else(|| {
                    "They run one after another once the result is complete. After one fails, the next do not run.".into()
                }),
                Control::Table(Table {
                    columns: vec![column("Program", 45), column("Arguments", 55)],
                    rows: (0..)
                        .zip(&plan.programs)
                        .map(|(key, program)| TableRow {
                            key,
                            cells: vec![
                                program_name(&program.program),
                                display_path(Path::new(&arguments::text(&program.arguments))),
                            ],
                            detail: native_path::bounded(&program.program),
                            enabled: true,
                            ..TableRow::default()
                        })
                        .collect(),
                    selected,
                    buttons: vec![
                        table_button(button::ADD, "Add…", true),
                        table_button(button::REMOVE, "Remove", selected.is_some()),
                        table_button(button::UP, "Move Up", selected.is_some_and(|at| at > 0)),
                        table_button(
                            button::DOWN,
                            "Move Down",
                            selected.is_some_and(|at| at + 1 < plan.programs.len()),
                        ),
                    ],
                    empty: "No program runs.".into(),
                    ..Table::default()
                }),
            ))
            .words(&["script", "command", "run", "virus", "upload"]),
        );
        let typed = refused.map(|(text, _)| text);
        #[cfg(target_os = "macos")]
        let typed = state
            .draft
            .as_ref()
            .and_then(|draft| Some(draft.arguments.get(selected?)?.as_ref()?.0.as_str()))
            .or(typed);
        let mut arguments = row(
            key::ARGUMENTS,
            "Arguments",
            refused.map_or(
                "Separate them with spaces and put one with a space in quotation marks. ArcForge replaces {archive}, {result} and {operation}.",
                |(_, reason)| reason,
            ),
            Control::Text {
                value: match (typed, program) {
                    (Some(text), _) => text.to_owned(),
                    (None, Some(program)) => arguments::text(&program.arguments),
                    (None, None) => String::new(),
                },
                hint: "{archive}".into(),
                live: state.live_validation(),
            },
        );
        arguments.enabled = program.is_some();
        lines.push(arguments.into());

        let limit = program.map_or(
            arcforge_core::archive::post_action::DEFAULT_TIME_LIMIT_SECONDS,
            |program| program.time_limit_seconds,
        );
        let mut limits: Vec<(u32, String)> = TIME_LIMITS
            .iter()
            .map(|(seconds, label)| (*seconds, (*label).to_owned()))
            .collect();
        if !limits.iter().any(|(seconds, _)| *seconds == limit) {
            limits.push((limit, format!("{limit} seconds")));
        }
        let mut line = Line {
            row: row(
                key::TIME_LIMIT,
                "Time limit",
                "The program and everything it started end after this time.",
                Control::Choice {
                    selected: limits
                        .iter()
                        .position(|(seconds, _)| *seconds == limit)
                        .unwrap_or(0),
                    options: limits.iter().map(|(_, label)| label.clone()).collect(),
                },
            ),
            acts: limits
                .iter()
                .map(|(seconds, _)| {
                    save(&|plan| {
                        if let Some(program) =
                            selected.and_then(|index| plan.programs.get_mut(index))
                        {
                            program.time_limit_seconds = *seconds;
                        }
                    })
                })
                .collect(),
        };
        line.row.enabled = program.is_some();
        lines.push(line);
        lines
    }

    /// Save a changed preset. Its programs stay approved when they were:
    /// the user changed them here. Those of an imported preset do not become
    /// approved by a change.
    pub(super) fn keep_preset(&mut self, item: Saved<Preset>, context: &egui::Context) {
        #[cfg(target_os = "macos")]
        if self.appkit_forms() {
            if let Some(state) = &mut self.forms.preset {
                state.stage(item);
            }
            return;
        }
        self.keep_preset_and_password(item, None, context);
    }

    fn keep_preset_and_password(
        &mut self,
        item: Saved<Preset>,
        fresh_password: Option<arcforge_core::archive::credentials::CredentialId>,
        context: &egui::Context,
    ) {
        let old = self.presets.get(&item.id).cloned();
        let approved = old
            .as_ref()
            .is_none_or(|old| self.stored.preset_programs_approved(old));
        self.change_presets(
            PresetChange::Put {
                preset: Box::new(item),
                after: None,
                approved,
                fresh_password,
            },
            context,
        );
    }

    fn change_preset(&mut self, change: impl FnOnce(&mut Preset), context: &egui::Context) {
        let Some(mut item) = self.edited_preset().cloned() else {
            return;
        };
        let Ok(preset) = &mut item.value else {
            return;
        };
        let before = preset.clone();
        change(preset);
        if *preset != before {
            self.keep_preset(item, context);
        }
    }

    fn change_plan(&mut self, change: impl FnOnce(&mut PostActionPlan), context: &egui::Context) {
        self.change_preset(
            |preset| {
                let mut plan = preset.after().cloned().unwrap_or_default();
                change(&mut plan);
                *preset = with_after(preset, plan);
            },
            context,
        );
    }

    pub(in crate::forms) fn apply_preset_event(
        &mut self,
        event: FormEvent,
        context: &egui::Context,
    ) {
        let Some(state) = &mut self.forms.preset else {
            return;
        };
        match event {
            #[cfg(target_os = "macos")]
            FormEvent::Finish => self.save_preset_draft(context),
            FormEvent::Page(page) => state.page = page,
            FormEvent::Choose { row, option } => self.choose_in_preset(row, option, context),
            FormEvent::Toggle { row, on } => match row {
                key::DEFAULT => {
                    #[cfg(target_os = "macos")]
                    if let Some(draft) = &mut state.draft {
                        draft.edit.default = Some(on);
                        return;
                    }
                    let Some((id, kind)) = self
                        .edited_preset()
                        .and_then(|item| Some((item.id.clone(), item.value.as_ref().ok()?.kind())))
                    else {
                        return;
                    };
                    self.change_presets(PresetChange::Default(kind, on.then_some(id)), context);
                }
                key::DROP_BAR => {
                    let Some(id) = self.edited_preset().map(|item| item.id.clone()) else {
                        return;
                    };
                    if on
                        && !self.stored.in_drop_bar(&id)
                        && self.stored.drop_bar_presets().len()
                            >= arcforge_core::settings::DROP_BAR_LIMIT
                    {
                        if let Some(state) = &mut self.forms.preset {
                            state.refused = Some((
                                key::DROP_BAR,
                                String::new(),
                                arcforge_core::settings::saved::SavedError::DropBarFull.to_string(),
                            ));
                        }
                        return;
                    }
                    if let Some(state) = &mut self.forms.preset {
                        state.refused = None;
                        #[cfg(target_os = "macos")]
                        if let Some(draft) = &mut state.draft {
                            draft.edit.drop_bar = Some(on);
                            return;
                        }
                    }
                    self.change_presets(PresetChange::DropBar(id, on), context);
                }
                key::REVEAL => self.change_plan(|plan| plan.reveal = on, context),
                key::NOTIFY => self.change_plan(|plan| plan.notify = on, context),
                _ => {}
            },
            FormEvent::Edit { row, text } => match row {
                key::NAME => self.rename_preset(text, context),
                key::NAME_PATTERN if self.windows_workspace => state.pattern_draft = Some(text),
                key::NAME_PATTERN => self.edit_name_pattern(text, context),
                key::ARGUMENTS => self.edit_arguments(text, context),
                _ => {}
            },
            FormEvent::Press {
                row: key::SAVE_PATTERN,
            } => {
                if let Some(text) = state.pattern_draft.take() {
                    self.edit_name_pattern(text, context);
                    if self
                        .forms
                        .preset
                        .as_ref()
                        .is_some_and(|state| state.refused(key::NAME_PATTERN).is_none())
                    {
                        self.forms.close(super::FormWindow::Preset);
                    }
                }
            }
            FormEvent::Press { row: key::PROGRAMS } => {
                #[cfg(target_os = "macos")]
                if let Some(draft) = &mut state.draft {
                    draft.arguments.clear();
                    state.program = None;
                }
                self.change_plan(|plan| plan.programs.clear(), context);
            }
            FormEvent::Press { row: key::ALLOW } => {
                #[cfg(target_os = "macos")]
                if let Some(draft) = &mut state.draft {
                    if draft.argument_error().is_none() {
                        draft.edit.approval = Some(BuildVariant::CURRENT.runs_programs());
                    }
                    return;
                }
                if let Some(item) = self.edited_preset().cloned() {
                    self.change_presets(
                        PresetChange::Put {
                            preset: Box::new(item),
                            after: None,
                            approved: true,
                            fresh_password: None,
                        },
                        context,
                    );
                }
            }
            FormEvent::Select {
                row: key::PROGRAMS,
                item,
            } => state.select_program(item),
            FormEvent::TableButton {
                row: key::PROGRAMS,
                button,
                item,
            } => {
                state.select_program(item);
                self.press_program(button, context);
            }
            _ => {}
        }
    }

    fn choose_in_preset(&mut self, row: u16, option: usize, context: &egui::Context) {
        let act = self.forms.preset.as_ref().and_then(|state| {
            let item = self.edited_preset()?;
            self.preset_sections(state, item)?
                .into_iter()
                .flat_map(|section| section.lines)
                .find(|line| line.row.key == row && line.row.enabled)?
                .acts
                .into_iter()
                .nth(option)
        });
        match act {
            Some(Act::Save(preset)) => self.change_preset(
                |current| {
                    *current = match (*preset, row) {
                        (Preset::Create(mut values), key::FORMAT) => {
                            let format = values.format;
                            set_format(&mut values, format);
                            Preset::Create(values)
                        }
                        (Preset::Create(mut values), key::LEVEL)
                            if values.format == Some(PresetFormat::SevenZip)
                                && values.level == Some(PresetLevel::Number(0)) =>
                        {
                            values.dictionary_size = None;
                            values.threads = None;
                            Preset::Create(values)
                        }
                        (Preset::Create(mut values), key::SOLID) if values.solid != Some(true) => {
                            values.solid_block_size = None;
                            Preset::Create(values)
                        }
                        (Preset::Create(mut values), key::COMPRESSION)
                            if values.compression == Some(ZipCompression::Stored) =>
                        {
                            values.level = None;
                            Preset::Create(values)
                        }
                        (preset, _) => preset,
                    };
                },
                context,
            ),
            Some(Act::Choose(path)) => self.choose_preset_path(path),
            Some(Act::Remember) => self.ask_preset_password(),
            None => {}
        }
    }

    fn rename_preset(&mut self, text: String, context: &egui::Context) {
        let Some(item) = self.edited_preset().cloned() else {
            return;
        };
        let mut list = self.presets.clone();
        #[cfg(target_os = "macos")]
        if self.appkit_forms() && list.put(item.clone(), None).is_err() {
            return;
        }
        let renamed = list.rename(&item.id, &text);
        if let Some(state) = &mut self.forms.preset {
            #[cfg(target_os = "macos")]
            if let Some(draft) = &mut state.draft {
                draft.name = Some(text.clone());
            }
            state.validate_field(
                key::NAME,
                renamed.err().map(|error| (text, error.to_string())),
            );
        }
        if renamed.is_ok()
            && let Some(renamed) = list.get(&item.id)
            && renamed.name != item.name
        {
            self.keep_preset(renamed.clone(), context);
        }
    }

    fn edit_name_pattern(&mut self, text: String, context: &egui::Context) {
        let Some(state) = &mut self.forms.preset else {
            return;
        };
        let pattern = (!text.is_empty())
            .then(|| arcforge_core::archive::preset::NamePattern::parse(&text))
            .transpose();
        match pattern {
            Ok(pattern) => {
                state.validate_field(key::NAME_PATTERN, None);
                self.change_preset(
                    |preset| {
                        if let Preset::Create(options) = preset {
                            options.name_pattern = pattern;
                        }
                    },
                    context,
                );
            }
            Err(reason) => {
                state.validate_field(
                    key::NAME_PATTERN,
                    Some((text, format!("Name pattern: {reason}."))),
                );
            }
        }
    }

    fn edit_arguments(&mut self, text: String, context: &egui::Context) {
        let Some(state) = &mut self.forms.preset else {
            return;
        };
        let Some(index) = state.program else {
            return;
        };
        #[cfg(target_os = "macos")]
        if let Some(draft) = &mut state.draft
            && let Some(field) = draft.arguments.get_mut(index)
        {
            *field = Some((text.clone(), None));
        }
        match arguments::parse(&text) {
            Ok(arguments) => {
                state.validate_field(key::ARGUMENTS, None);
                self.change_plan(
                    |plan| {
                        if let Some(program) = plan.programs.get_mut(index) {
                            program.arguments = arguments;
                        }
                    },
                    context,
                );
            }
            Err(reason) => state.validate_field(key::ARGUMENTS, Some((text, reason))),
        }
    }

    fn press_program(&mut self, pressed: u16, context: &egui::Context) {
        if pressed == button::ADD {
            return self.choose_preset_path(PresetPath::Program);
        }
        let Some(index) = self.forms.preset.as_ref().and_then(|state| state.program) else {
            return;
        };
        let mut selected = Some(index);
        self.change_plan(
            |plan| {
                let count = plan.programs.len();
                match pressed {
                    button::REMOVE if index < count => {
                        plan.programs.remove(index);
                        selected = (count > 1).then(|| index.min(count - 2));
                    }
                    button::UP if (1..count).contains(&index) => {
                        plan.programs.swap(index, index - 1);
                        selected = Some(index - 1);
                    }
                    button::DOWN if index + 1 < count => {
                        plan.programs.swap(index, index + 1);
                        selected = Some(index + 1);
                    }
                    _ => {}
                }
            },
            context,
        );
        if let Some(state) = &mut self.forms.preset {
            #[cfg(target_os = "macos")]
            if let Some(draft) = &mut state.draft
                && index < draft.arguments.len()
            {
                if pressed == button::REMOVE {
                    draft.arguments.remove(index);
                } else if let Some(to) = selected {
                    draft.arguments.swap(index, to);
                }
            }
            state.program = selected;
        }
    }

    /// A path from the system's panel, for the preset `id`.
    pub(super) fn preset_path_chosen(
        &mut self,
        id: &str,
        purpose: PresetPath,
        path: PathBuf,
        context: &egui::Context,
    ) {
        let selected = self.presets.get(id);
        #[cfg(target_os = "macos")]
        let selected = if self.appkit_forms() {
            self.edited_preset().filter(|item| item.id == id)
        } else {
            selected
        };
        let Some(mut item) = selected.cloned() else {
            return;
        };
        let Ok(preset) = &mut item.value else {
            return;
        };
        let mut plan = preset.after().cloned().unwrap_or_default();
        match purpose {
            PresetPath::Destination => {
                let policy = Some(DestinationPolicy::Folder(path));
                match preset {
                    Preset::Create(values) => values.destination = policy,
                    Preset::Extract(values) => values.destination = policy,
                }
            }
            PresetPath::Sources => {
                plan.sources = SourceAction::Move { folder: path };
                *preset = with_after(preset, plan);
            }
            PresetPath::Program => {
                plan.programs.push(ProgramAction::new(path));
                let last = plan.programs.len() - 1;
                *preset = with_after(preset, plan);
                if let Some(state) = &mut self.forms.preset_state() {
                    state.program = Some(last);
                    #[cfg(target_os = "macos")]
                    if let Some(draft) = &mut state.draft {
                        draft.arguments.push(None);
                    }
                    state.validate_field(key::ARGUMENTS, None);
                }
            }
            PresetPath::Import | PresetPath::Export => return,
        }
        self.keep_preset(item, context);
    }

    /// The password the user typed is in the store under `password`. A
    /// preset that is gone by now has no use for it.
    pub(super) fn preset_password_kept(
        &mut self,
        id: &str,
        password: arcforge_core::archive::credentials::CredentialId,
        context: &egui::Context,
    ) {
        if self.settings_read_only() {
            return self.forget_preset_password(password);
        }
        let mut item = self.presets.get(id).cloned();
        match item.as_mut().map(|item| &mut item.value) {
            Some(Ok(preset)) => set_password(preset, PasswordPolicy::Stored(password.clone())),
            _ => return self.forget_preset_password(password),
        }
        if let Some(item) = item {
            self.keep_preset_and_password(item, Some(password), context);
        }
    }
}

impl State {
    fn select_program(&mut self, item: Option<u32>) {
        let item = item.and_then(|item| usize::try_from(item).ok());
        if self.program != item {
            self.program = item;
            #[cfg(target_os = "macos")]
            if self.draft.is_some() {
                return;
            }
            self.validate_field(key::ARGUMENTS, None);
        }
    }
}

/// A program by its file name, or by its path where that is none.
fn program_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || native_path::bounded(path),
        |name| native_path::bounded(Path::new(name)),
    )
}

fn name_example(
    values: &CreatePreset,
    text: &str,
    settings: &arcforge_core::settings::Settings,
) -> Result<String, String> {
    let mut preset = values.clone();
    preset.name_pattern = (!text.is_empty())
        .then(|| arcforge_core::archive::preset::NamePattern::parse(text))
        .transpose()
        .map_err(|error| format!("Name pattern: {error}."))?;
    let result = resolve_create(
        &CreateRequest {
            explicit: CreatePreset {
                outputs: Some(CreateOutputs::One),
                ..Default::default()
            },
            preset: Some(UsedPreset {
                name: "",
                values: &preset,
                programs_approved: false,
            }),
            inputs: &[PathBuf::from("Field notes")],
            ..Default::default()
        },
        settings,
    );
    if let Some(problem) = result
        .static_problems()
        .iter()
        .find(|problem| problem.setting == PresetSetting::NamePattern)
    {
        return Err(format!("Name pattern: {}.", problem.reason));
    }
    Ok(match result.suggested_name {
        Some(name) => format!(
            "Example: {}. Use {{name}} once. ArcForge adds the extension.",
            escape_display(&name)
        ),
        None => "Use {name} once. ArcForge adds the extension. Leave blank for the usual name."
            .to_owned(),
    })
}

fn creation_lines(
    values: &Values<'_, CreatePreset>,
    state: &State,
    settings: Option<&arcforge_core::settings::Settings>,
) -> Vec<Line> {
    let refused = state.refused(key::NAME_PATTERN);
    let hint = "Use {name} once. ArcForge adds the extension. Leave blank for the usual name.";
    #[cfg(target_os = "macos")]
    let example = state.draft.as_ref().and_then(|_| {
        let format = values.values.format.unwrap_or(PresetFormat::Zip);
        Some(
            match values
                .values
                .name_pattern
                .as_ref()?
                .example_filename(&format.extension())
            {
                Ok(leaf) => format!("For example, Photos becomes {leaf}."),
                Err(reason) => format!("For Photos, {reason}."),
            },
        )
    });
    #[cfg(target_os = "macos")]
    let hint = example.as_deref().unwrap_or(hint);
    let value = values
        .values
        .name_pattern
        .as_ref()
        .map_or("", |pattern| pattern.as_str());
    let text = state
        .pattern_draft
        .as_deref()
        .unwrap_or_else(|| refused.map_or(value, |(text, _)| text));
    let example = settings.map(|settings| name_example(values.values, text, settings));
    let can_save = text != value && example.as_ref().is_some_and(Result::is_ok);
    let detail = match example {
        Some(Ok(detail) | Err(detail)) => detail,
        None => refused.map_or(hint, |(_, reason)| reason).to_owned(),
    };
    let mut lines = vec![
        values.destination(
            |values| &mut values.destination,
            "Beside the first chosen item",
        ),
        values.choice(
            key::OUTPUTS,
            PresetSetting::Outputs,
            "One for each is for ZIP and for single compressed files.",
            |values| &mut values.outputs,
            vec![
                (CreateOutputs::One, "One archive with everything".into()),
                (CreateOutputs::Each, "One archive for each item".into()),
            ],
            |_| String::new(),
        ),
        row(
            key::NAME_PATTERN,
            "Name pattern",
            detail,
            Control::Text {
                value: text.to_owned(),
                hint: "Weekly-{name}".into(),
                live: settings.is_some() || state.live_validation(),
            },
        )
        .into(),
    ];
    if settings.is_some() {
        let mut save = row(
            key::SAVE_PATTERN,
            "Output name",
            "Closing without saving discards the pattern. Other options take effect immediately.",
            press("Save Pattern"),
        );
        save.enabled = can_save;
        lines.push(save.into());
    }
    lines
}

fn extraction_lines(values: &Values<'_, ExtractPreset>) -> Vec<Line> {
    vec![
        values.destination(|values| &mut values.destination, "Beside the archive"),
        values.choice(
            key::PLACEMENT,
            PresetSetting::Placement,
            "A new folder gets the archive’s name.",
            |values| &mut values.placement,
            vec![
                (Placement::NewDirectory, "A new folder there".into()),
                (
                    Placement::ExistingDirectory,
                    "Directly the destination".into(),
                ),
            ],
            |_| String::new(),
        ),
        values
            .choice(
                key::FILES,
                PresetSetting::ExistingFiles,
                "For files that are in the destination already.",
                |values| &mut values.existing_files,
                FILE_CHOICES
                    .map(|choice| (choice, choice_label(choice).to_owned()))
                    .to_vec(),
                |choice| choice_label(*choice).into(),
            )
            .words(&["conflict", "overwrite", "replace"]),
        values
            .choice(
                key::FOLDERS,
                PresetSetting::ExistingFolders,
                "For folders that are in the destination already.",
                |values| &mut values.existing_folders,
                FOLDER_CHOICES
                    .map(|choice| (choice, choice_label(choice).to_owned()))
                    .to_vec(),
                |choice| choice_label(*choice).into(),
            )
            .words(&["conflict", "merge"]),
    ]
}

/// Binary choices must stay exact even with decimal display units. Keep any
/// byte count from an imported profile unrounded.
pub(crate) fn binary_size(bytes: u64) -> String {
    if bytes.is_multiple_of(1 << 20) {
        format!("{} MiB", bytes >> 20)
    } else if bytes.is_multiple_of(1 << 10) {
        format!("{} KiB", bytes >> 10)
    } else {
        format!("{bytes} B")
    }
}

/// The Sets column has no labels of its own. Distinguish the three
/// numerical limits even when the preset omits one or two of them.
pub(super) fn summary_label(preset: &Preset, value: ResolvedValue) -> Option<String> {
    use PresetSetting as S;
    let Preset::Create(options) = preset else {
        return Some(value.text);
    };
    if options.format != Some(PresetFormat::SevenZip) {
        return Some(value.text);
    }
    Some(match value.setting {
        S::Solid if options.solid == Some(true) && options.solid_block_size.is_some() => {
            return None;
        }
        S::Solid if options.solid == Some(true) => "Solid".into(),
        S::Solid => "Non-solid".into(),
        S::DictionarySize => format!("{} dictionary", binary_size(options.dictionary_size?)),
        S::Threads => crate::counted(u64::from(options.threads?), "thread", "threads"),
        S::SolidBlockSize => format!("{} blocks", binary_size(options.solid_block_size?)),
        _ => value.text,
    })
}

fn volume_names(kind: VolumeKind) -> &'static str {
    match kind {
        VolumeKind::Native => "Split ZIP (.z01, .zip)",
        VolumeKind::Numbered => "Numbered (.zip.001)",
    }
}

fn seven_zip_lines(values: &Values<'_, CreatePreset>) -> [Line; 3] {
    use PresetSetting as S;
    let chosen = values.values;
    let lzma = chosen.level != Some(PresetLevel::Number(0));
    let grouped = chosen.solid == Some(true);
    let mut dictionary = values
        .choice(
            key::DICTIONARY,
            S::DictionarySize,
            if lzma {
                "The level sets the default LZMA2 dictionary. Small blocks use less memory."
            } else {
                "Store has no dictionary. Choose a level from 1 through 9 for LZMA2."
            },
            |values| &mut values.dictionary_size,
            (SEVENZ_DICTIONARIES.start().ilog2()..=SEVENZ_DICTIONARIES.end().ilog2())
                .map(|bits| (1 << bits, binary_size(1 << bits)))
                .collect(),
            |bytes| binary_size(*bytes),
        )
        .words(&["7z", "LZMA2", "memory"]);
    let mut threads = values.choice(
        key::THREADS,
        S::Threads,
        if lzma { "One per stream by default. More threads use more memory and can make archives larger." } else { "Store has no compression threads. Choose a level from 1 through 9 for LZMA2." },
        |values| &mut values.threads,
        SEVENZ_THREADS.map(|count| (count, count.to_string())).collect(),
        u8::to_string,
    ).words(&["7z", "LZMA2", "workers"]);
    let mut block = values.choice(
        key::SOLID_BLOCK,
        S::SolidBlockSize,
        if grouped { "Group whole files up to this limit. A larger file gets its own block. The archive stays in one volume." } else { "Turn on Solid to group files. ArcForge writes one 7z volume." },
        |values| &mut values.solid_block_size,
        (20..=SOLID_BLOCK_BYTES.ilog2()).map(|bits| (1 << bits, binary_size(1 << bits))).collect(),
        |bytes| binary_size(*bytes),
    ).words(&["7z", "groups", "volume"]);
    // A conflicting value imported from a file must still be removable.
    dictionary.row.enabled = lzma || chosen.dictionary_size.is_some();
    threads.row.enabled = lzma || chosen.threads.is_some();
    block.row.enabled = grouped || chosen.solid_block_size.is_some();
    [dictionary, threads, block]
}

fn format_lines(values: &Values<'_, CreatePreset>) -> Vec<Line> {
    use PresetSetting as S;
    let chosen = values.values;
    let format = chosen.format.unwrap_or_default();
    let mut lines = vec![
        values
            .choice(
                key::FORMAT,
                S::Format,
                "Without a choice here new archives are ZIP.",
                |values| &mut values.format,
                PresetFormat::writable()
                    .into_iter()
                    .map(|format| (format, format.label()))
                    .collect(),
                |format| format.label(),
            )
            .words(&["type", "zip", "rar", "7z", "tar"]),
    ];
    // An option of another format comes from a file, and is shown so that it
    // can be taken out.
    let shown = |setting: S, set: bool| format.takes(setting) || set;
    if shown(S::Compression, chosen.compression.is_some()) {
        lines.push(values.choice(
            key::COMPRESSION,
            S::Compression,
            "Deflate uses a 32 KiB window and one thread per file. Files can compress in parallel. Store skips compression. ZIP uses one volume.",
            |values| &mut values.compression,
            vec![
                (ZipCompression::Deflate, "Deflate".into()),
                (ZipCompression::Stored, "Store".into()),
            ],
            |_| String::new(),
        ));
    }
    if shown(S::Level, chosen.level.is_some()) {
        let mut levels: Vec<_> = format
            .levels()
            .into_iter()
            .flatten()
            .map(PresetLevel::Number)
            .collect();
        if format == PresetFormat::Rar(RarVersion::Rar5) {
            levels.push(PresetLevel::Smallest);
        }
        let stored =
            format == PresetFormat::Zip && chosen.compression == Some(ZipCompression::Stored);
        let mut level = values
                .choice(
                    key::LEVEL,
                    S::Level,
                    &match format.default_level() {
                        Some(level) => format!(
                            "A higher level packs smaller and takes longer. Without a choice here it is {}.",
                            format.level_label(level)
                        ),
                        None => String::new(),
                    },
                    |values| &mut values.level,
                    levels
                        .into_iter()
                        .map(|level| (level, format.level_label(level)))
                        .collect(),
                    |level| format.level_label(*level),
                )
                .words(&["compression", "smaller", "faster"]);
        if stored && chosen.level.is_none() {
            level.row.enabled = false;
            level.row.detail = "Store skips compression. Choose Deflate to select a level.".into();
        }
        lines.push(level);
    }
    if shown(S::Zip64, chosen.zip64.is_some()) {
        lines.push(
            values
                .on_off(
                    key::ZIP64,
                    S::Zip64,
                    "For files and archives over 4 GB. Some old programs cannot open them.",
                    |values| &mut values.zip64,
                )
                .words(&["large", "4 GB"]),
        );
    }
    if shown(S::TarFormat, chosen.tar_format.is_some()) {
        lines.push(values.choice(
            key::TAR_FORMAT,
            S::TarFormat,
            "PAX keeps long names and large files. USTAR and GNU are for programs that need them.",
            |values| &mut values.tar_format,
            TarVariant::ALL
                .map(|variant| (variant, variant.name().to_owned()))
                .to_vec(),
            |variant| variant.name().into(),
        ));
    }
    if shown(S::Solid, chosen.solid.is_some()) {
        lines.push(values.on_off(
            key::SOLID,
            S::Solid,
            "Packs similar files smaller. Extracting one file then reads those before it.",
            |values| &mut values.solid,
        ));
    }
    if format == PresetFormat::SevenZip
        || chosen.dictionary_size.is_some()
        || chosen.threads.is_some()
        || chosen.solid_block_size.is_some()
    {
        lines.extend(seven_zip_lines(values));
    }
    if shown(S::VolumeSize, chosen.volume_size.is_some()) {
        let native =
            format == PresetFormat::Zip && chosen.volume_kind != Some(VolumeKind::Numbered);
        lines.push(
            values
                .choice(
                    key::VOLUME_SIZE,
                    S::VolumeSize,
                    "Splits the archive into files of at most this size.",
                    |values| &mut values.volume_size,
                    VOLUME_SIZES
                        .iter()
                        .filter(|(size, _)| !native || *size <= MAX_SPLIT_ZIP_VOLUME_SIZE)
                        .map(|(size, label)| (*size, (*label).to_owned()))
                        .collect(),
                    |size| display::format_bytes(*size),
                )
                .words(&["split", "parts", "multi-volume"]),
        );
    }
    if shown(S::VolumeKind, chosen.volume_kind.is_some()) {
        lines.push(
            values
                .choice(
                    key::VOLUME_KIND,
                    S::VolumeKind,
                    "A split ZIP is the format's own. Numbered files are the ZIP cut into pieces, as 7-Zip does.",
                    |values| &mut values.volume_kind,
                    VolumeKind::ALL
                        .map(|kind| (kind, volume_names(kind).to_owned()))
                        .to_vec(),
                    |kind| volume_names(*kind).to_owned(),
                )
                .words(&["split", "parts"]),
        );
    }
    if shown(S::RecoveryRecord, chosen.recovery_record.is_some()) {
        lines.push(
            values
                .choice(
                    key::RECOVERY_RECORD,
                    S::RecoveryRecord,
                    "Damage up to about this share of the archive can be repaired.",
                    |values| &mut values.recovery_record,
                    RAR_RECOVERY_RECORDS
                        .map(|percent| (percent, format!("{percent}%")))
                        .to_vec(),
                    |percent| format!("{percent}%"),
                )
                .words(&["repair", "damage"]),
        );
    }
    if shown(S::RecoveryVolumes, chosen.recovery_volumes.is_some()) {
        lines.push(
            values
                .choice(
                    key::RECOVERY_VOLUMES,
                    S::RecoveryVolumes,
                    "Replace lost volumes of a set. They need a volume size.",
                    |values| &mut values.recovery_volumes,
                    RAR_RECOVERY_VOLUMES
                        .map(|percent| {
                            (
                                RarRecoveryVolumes::Percent(percent),
                                format!("{percent}% of the volumes"),
                            )
                        })
                        .to_vec(),
                    |volumes| match volumes {
                        RarRecoveryVolumes::Percent(percent) => {
                            format!("{percent}% of the volumes")
                        }
                        RarRecoveryVolumes::Count(1) => "1 volume".into(),
                        RarRecoveryVolumes::Count(count) => format!("{count} volumes"),
                    },
                )
                .words(&["repair", "missing"]),
        );
    }
    lines
}
