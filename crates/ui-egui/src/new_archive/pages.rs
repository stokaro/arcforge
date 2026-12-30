//! The pages of New Archive, each with one question, and what the user does
//! on them. See docs/decisions/new-archive-assistant.md.

use std::path::Path;
use std::sync::Arc;

use arcforge_core::EditionFeature;
use arcforge_core::archive::post_action::{PostActionPlan, SourceAction};
use arcforge_core::archive::preset::{PasswordPolicy, Preset, PresetKind};
use arcforge_core::archive::rar::{
    RAR_CREATE_POLICY, RAR_RECOVERY_RECORDS, RAR_RECOVERY_VOLUMES, RarRecoveryVolumes, RarVersion,
};
use arcforge_core::archive::sevenz::{
    SEVENZ_CREATE_POLICY, SEVENZ_DICTIONARIES, SEVENZ_THREADS, SOLID_BLOCK_BYTES,
};
use arcforge_core::archive::stream::{STREAM_CREATE_POLICY, StreamFormat};
use arcforge_core::archive::tar::TarVariant;
use arcforge_core::archive::wim::WIM_CREATE_POLICY;
use arcforge_core::archive::{
    BatchOutput, CreateFormat, InputExtras, VolumeKind, ZipSizeMode, escape_display,
    volume_size_label,
};
use arcforge_core::settings::ZipWriteProfile;
use arcforge_form::{
    Assistant, Brief, Control, Form, FormEvent, NewPassword, Page, PasswordEntry, RadioOption, Row,
    Search, Secret, Suggestion, Table, TableRow,
};

use super::contents::{self, View as Files, counted};
use super::kinds::{ArchiveKind, Purpose};
use super::parts::{self, Missing, WayOut};
use super::place::check_name;
use super::room::Room;
use super::{Draft, Late, NewArchive, Stage, Typed, platform_case};
use crate::forms::rows::{binary_size, column, press, row, table_button};
use crate::password_prompt::{CONFIRM, FIELD, new_password_aids};
use crate::preferences::{PresetChange, write_profile_summary};
use crate::recovery::{rebuild_menu_path, repair_menu_path};
use crate::{ArchiveWorkspace, NativePickerPurpose, native_path, relocation};

#[cfg(target_os = "macos")]
mod macos_preset;

/// The steps, in the order of the list at the side.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Step {
    #[default]
    Files,
    Purpose,
    Compression,
    Protection,
    Parts,
    Save,
}

impl Step {
    pub(crate) const ALL: [Self; 6] = [
        Self::Files,
        Self::Purpose,
        Self::Compression,
        Self::Protection,
        Self::Parts,
        Self::Save,
    ];

    const fn title(self) -> &'static str {
        match self {
            Self::Files => "Files",
            Self::Purpose => "Purpose",
            Self::Compression => "Compression",
            Self::Protection => "Protection",
            Self::Parts => "Parts",
            Self::Save => "Save",
        }
    }

    const fn question(self) -> &'static str {
        match self {
            Self::Files => "What goes into the archive?",
            Self::Purpose => "What is the archive for?",
            Self::Compression => "Fast or small?",
            Self::Protection => "Does it need a password?",
            Self::Parts => "One file, or several parts?",
            Self::Save => "Where does it go?",
        }
    }

    /// An SF Symbols name.
    const fn symbol(self) -> &'static str {
        match self {
            Self::Files => "doc.on.doc",
            Self::Purpose => "questionmark.circle",
            Self::Compression => "gauge.with.dots.needle.33percent",
            Self::Protection => "lock",
            Self::Parts => "square.split.2x1",
            Self::Save => "folder",
        }
    }
}

/// Where the user is in the window, and what is only on screen.
#[derive(Clone, Debug, Default)]
pub(super) struct View {
    pub step: Step,
    pub steps: bool,
    show_files: bool,
    hide_on_enable: bool,
    pub list: Files,
    /// What the user typed over a long list.
    pub search: String,
    pub selected: Option<u32>,
    leave_out: bool,
    advanced: bool,
    /// The size of a part as the user typed it, and why it is none.
    pub own_size: Option<(String, Option<String>)>,
    /// The name of the preset that Save as Preset makes, while it is asked.
    preset_name: Option<String>,
    #[cfg(target_os = "macos")]
    include_folder: bool,
    /// What became of it.
    preset_saved: Option<String>,
}

/// The rows' keys.
pub(crate) mod key {
    pub const SHOW_FILES: u16 = 90;
    pub const ELSEWHERE: u16 = 91;
    pub const FEWER: u16 = 92;
    pub const PROBLEM: u16 = 1;
    pub const FILES: u16 = 2;
    pub const EMPTY: u16 = 3;
    pub const LEFT_OUT: u16 = 4;
    pub const LINKS: u16 = 5;
    pub const LIMITS_REFUSED: u16 = 6;
    pub const LEAVE_OUT: u16 = 7;
    pub const FILTER: u16 = 8;
    pub const GITIGNORE: u16 = 9;
    pub const PURPOSE: u16 = 10;
    pub const KINDS: u16 = 11;
    pub const STREAM: u16 = 12;
    pub const ONE_FILE: u16 = 13;
    pub const UNUSED: u16 = 14;
    pub const PRESET: u16 = 15;
    pub const LEVEL: u16 = 20;
    pub const NO_LEVEL: u16 = 21;
    pub const ADVANCED: u16 = 22;
    pub const ZIP64: u16 = 23;
    pub const LIMITS: u16 = 24;
    pub const RAR: u16 = 25;
    pub const SOLID: u16 = 26;
    pub const BLOCK: u16 = 27;
    pub const DICTIONARY: u16 = 28;
    pub const THREADS: u16 = 29;
    pub const PROCESSOR: u16 = 30;
    pub const TAR: u16 = 31;
    pub const KEEPS: u16 = 32;
    pub const RAR_WARNING: u16 = 33;
    pub const PLAN: u16 = 34;
    pub const PROTECT: u16 = 40;
    pub const NO_PASSWORD: u16 = 41;
    pub const PASSWORD: u16 = 42;
    pub const REMEMBER: u16 = 43;
    pub const STORED: u16 = 44;
    pub const PARTS: u16 = 50;
    pub const PART_SIZE: u16 = 51;
    pub const OWN_SIZE: u16 = 52;
    pub const NO_PARTS: u16 = 53;
    pub const RECOVERY: u16 = 54;
    pub const NO_RECOVERY: u16 = 55;
    pub const SPARE: u16 = 56;
    pub const NO_SPARE: u16 = 57;
    pub const CUT: u16 = 58;
    pub const NAME: u16 = 60;
    pub const FOLDER: u16 = 61;
    pub const EACH: u16 = 62;
    pub const NOT_EACH: u16 = 63;
    pub const SOURCES: u16 = 64;
    pub const REVEAL: u16 = 65;
    pub const NOTIFY: u16 = 66;
    pub const PROGRAMS: u16 = 67;
    pub const SUMMARY: u16 = 68;
    pub const SAVE_PRESET: u16 = 69;
    pub const PRESET_NAME: u16 = 70;
    pub const ROOM: u16 = 71;
    pub const NO_FOLDER: u16 = 72;
    pub const NO_PATTERN: u16 = 73;
    #[cfg(target_os = "macos")]
    pub const INCLUDE_FOLDER: u16 = 74;
    #[cfg(target_os = "macos")]
    pub const CONFIRM_PRESET: u16 = 75;
    #[cfg(target_os = "macos")]
    pub const CANCEL_PRESET: u16 = 76;
}

/// The buttons under the list of files.
pub(crate) mod button {
    pub const FILES: u16 = 1;
    pub const FOLDERS: u16 = 2;
    pub const REMOVE: u16 = 3;
}

fn note(key: u16, warning: bool, text: impl Into<String>, way_out: Option<String>) -> Row {
    row(
        key,
        &text.into(),
        "",
        Control::Note {
            warning,
            button: way_out.map(|title| platform_case(&title)),
        },
    )
}

fn missing(key: u16, missing: Missing) -> Row {
    note(key, false, missing.why, Some(missing.instead.title()))
}

fn radio(title: &str, detail: impl Into<String>, enabled: bool) -> RadioOption {
    RadioOption {
        title: title.into(),
        detail: detail.into(),
        enabled,
    }
}

fn heading(title: &str) -> Row {
    Row::heading(&platform_case(title))
}

/// A choice between values, with one more option for a value that is none of
/// them.
fn choice<T: PartialEq>(
    options: Vec<(T, String)>,
    current: &T,
    other: impl Fn(&T) -> String,
) -> Control {
    let selected = options.iter().position(|(value, _)| value == current);
    let mut titles: Vec<_> = options.into_iter().map(|(_, title)| title).collect();
    let selected = selected.unwrap_or_else(|| {
        titles.push(other(current));
        titles.len() - 1
    });
    Control::Choice {
        options: titles,
        selected,
    }
}

fn dictionaries() -> Vec<Option<u64>> {
    let powers = SEVENZ_DICTIONARIES.start().ilog2()..=SEVENZ_DICTIONARIES.end().ilog2();
    std::iter::once(None)
        .chain(powers.map(|bits| Some(1 << bits)))
        .collect()
}

fn blocks() -> Vec<Option<u64>> {
    std::iter::once(None)
        .chain((20..=SOLID_BLOCK_BYTES.ilog2()).map(|bits| Some(1 << bits)))
        .collect()
}

fn threads() -> Vec<Option<u8>> {
    std::iter::once(None)
        .chain(SEVENZ_THREADS.map(Some))
        .collect()
}

const RECOVERY: [Option<u8>; 4] = [
    None,
    Some(RAR_RECOVERY_RECORDS[0]),
    Some(RAR_RECOVERY_RECORDS[1]),
    Some(RAR_RECOVERY_RECORDS[2]),
];
const SPARES: [Option<RarRecoveryVolumes>; 4] = [
    None,
    Some(RarRecoveryVolumes::Percent(RAR_RECOVERY_VOLUMES[0])),
    Some(RarRecoveryVolumes::Percent(RAR_RECOVERY_VOLUMES[1])),
    Some(RarRecoveryVolumes::Percent(RAR_RECOVERY_VOLUMES[2])),
];

/// What the format keeps of a file besides its contents.
fn keeps(format: CreateFormat) -> &'static str {
    match format {
        CreateFormat::Zip => BatchOutput::Zip.metadata_policy().summary,
        CreateFormat::Stream(_) => STREAM_CREATE_POLICY.summary,
        CreateFormat::Rar(_) => RAR_CREATE_POLICY.summary,
        CreateFormat::SevenZip(_) => SEVENZ_CREATE_POLICY.summary,
        CreateFormat::Wim(_) => WIM_CREATE_POLICY.summary,
        CreateFormat::Tar(tar) => tar.variant.create_policy().summary,
        #[cfg(not(arcforge_variant = "unpacker-free"))]
        CreateFormat::Cab => arcforge_core::archive::cab::CAB_CREATE_POLICY.summary,
        #[cfg(arcforge_variant = "unpacker-free")]
        CreateFormat::Cab => "",
    }
}

impl NewArchive {
    /// The words under the name of a step.
    fn state(&self, step: Step) -> String {
        let draft = &self.draft;
        match step {
            Step::Files if self.sources.is_empty() => if self.empty {
                "Empty archive"
            } else {
                "Nothing yet"
            }
            .into(),
            Step::Files if self.needs_plan() => "Reading…".into(),
            Step::Files if self.refused.is_some() => "Cannot be packed".into(),
            Step::Files => self.contents.summary(),
            Step::Purpose if draft.kind == ArchiveKind::Rar => draft.rar.name().into(),
            Step::Purpose => match draft.kind {
                ArchiveKind::Tar(Some(stream)) => format!("TAR, {}", stream.name()),
                kind => kind.name(),
            },
            Step::Compression => draft.level_name(),
            Step::Protection => if !draft.protected() {
                "No password"
            } else if self.password_obstacle().is_some() {
                "Password missing"
            } else if draft.hide_names {
                "Password, names hidden"
            } else {
                "Password"
            }
            .into(),
            Step::Parts if draft.part_size().is_some() && self.size_is_wrong() => {
                "Size not possible".into()
            }
            Step::Parts => match draft.part_size() {
                Some(size) => format!("Parts of {}", size_name(draft, size)),
                None => "One file".into(),
            },
            Step::Save => self
                .folder()
                .map_or_else(|| "Choose a folder".into(), |folder| folder_name(&folder)),
        }
    }

    /// The line beside the buttons.
    fn footer(&self) -> String {
        match self.stage {
            // The attached Mac alert now asks about the checked names.
            Stage::Taken if cfg!(target_os = "macos") => return String::new(),
            Stage::Checking | Stage::Taken | Stage::Checked | Stage::Starting => {
                return "Checking the new archive…".into();
            }
            _ => {}
        }
        if let Some(obstacle) = self.obstacle() {
            return obstacle.text;
        }
        if self.create_when_ready {
            return "Reading the files. The archive is made after that.".into();
        }
        if self.needs_plan() {
            return "Reading the files…".into();
        }
        if self.contents.problems != 0 {
            let left = counted(self.contents.problems as u64, "item", "items");
            return format!("{left} cannot be packed.");
        }
        if self.pattern_problem().is_some() {
            return "The archive has its usual name, not the one of the preset.".into();
        }
        String::new()
    }

    fn assistant(&self) -> Assistant {
        let forward = if cfg!(target_os = "macos") {
            "Continue"
        } else {
            "Next"
        };
        let problems = self.contents.problems != 0 && !self.needs_plan();
        Assistant {
            status: self.footer(),
            back: "Back".into(),
            forward: forward.into(),
            finish: if problems { "Create Anyway" } else { "Create" }.into(),
            can_finish: !self.locked() && self.obstacle().is_none(),
            locked: self.locked(),
            #[cfg(target_os = "macos")]
            question: None,
            enter: self
                .view
                .preset_name
                .is_some()
                .then_some((key::PRESET_NAME, key::SAVE_PRESET)),
            brief: Some(Brief {
                shown: !self.view.steps,
                focus: key::NAME,
                notice: String::new(),
                more: platform_case("More Options"),
                fewer: platform_case("Fewer Options"),
            }),
        }
    }

    /// Why the last attempt failed, on the page that can solve it.
    fn problem_row(&self, step: Step) -> Option<Row> {
        let problem = self.problem.as_ref().filter(|it| it.step == step)?;
        Some(note(key::PROBLEM, true, problem.text.clone(), None))
    }

    fn short_notice(&self) -> Option<(Step, String)> {
        let elsewhere = self.elsewhere();
        if let Some(problem) = self.problem.as_ref().cloned().or_else(|| self.obstacle())
            && (matches!(problem.step, Step::Compression | Step::Parts) || self.problem.is_some())
        {
            let text = match elsewhere {
                Some(extra) => format!("{} {}", problem.text, extra.text),
                None => problem.text,
            };
            return Some((problem.step, text));
        }
        elsewhere.map(|it| (it.step, it.text))
    }

    fn short_rows(&self, workspace: &ArchiveWorkspace, assistant: &mut Assistant) -> Vec<Row> {
        let mut rows = self.files_rows(workspace);
        self.add_presets(workspace, &mut rows);
        rows.extend(self.save_rows(workspace).into_iter().filter(|row| {
            matches!(
                row.key,
                key::NAME | key::NO_PATTERN | key::NO_FOLDER | key::FOLDER
            )
        }));
        let edition = self.edition();
        let purpose = self.draft.purpose;
        let detail = if purpose == Purpose::Own {
            self.state(Step::Purpose)
        } else {
            purpose.line(edition).into()
        };
        rows.push(row(
            key::PURPOSE,
            Step::Purpose.question(),
            detail,
            Control::Choice {
                options: Purpose::offered(edition)
                    .map(|p| p.title().to_owned())
                    .collect(),
                selected: Purpose::offered(edition)
                    .position(|p| p == purpose)
                    .unwrap_or_default(),
            },
        ));
        let protected = self.draft.protected();
        if self.has(EditionFeature::ProtectedArchives)
            && (self.draft.kind.has_password() || protected)
        {
            rows.push(row(
                key::PROTECT,
                "Password",
                "",
                Control::Toggle(protected),
            ));
            if protected {
                rows.extend(self.protection_rows(workspace).into_iter().filter(
                    |row| match row.key {
                        key::STORED | key::PASSWORD => true,
                        key::NO_PASSWORD if cfg!(target_os = "macos") => {
                            matches!(row.control, Control::Note { warning: true, .. })
                        }
                        key::NO_PASSWORD => self.password_obstacle().is_some(),
                        _ => false,
                    },
                ));
            }
        }
        if let Some((_, text)) = self.short_notice() {
            if let Some(brief) = &mut assistant.brief {
                brief.notice.clone_from(&text);
            }
            rows.push(note(
                key::ELSEWHERE,
                self.obstacle().is_some() || self.problem.is_some(),
                text,
                Some("Show".into()),
            ));
        }
        rows
    }

    fn files_table(&self) -> Row {
        let list = self.view.list;
        let found = self.found_files.as_ref().and_then(|it| it.answer());
        // While nothing is found yet, the window looks in the first rows.
        let rows = found.map_or_else(
            || self.contents.rows(list, &self.sources),
            |found| found.rows.clone(),
        );
        let more = match found {
            Some(found) => found.shortened(),
            None => self.contents.shortened(list),
        };
        let search = self.contents.is_long(list).then(|| Search {
            hint: "Find a file".into(),
            text: self.view.search.clone(),
        });
        let selected = self
            .view
            .selected
            .and_then(|key| rows.iter().position(|row| row.key == key))
            // The text under the list is never empty.
            .or((!rows.is_empty()).then_some(0));
        let third = if list == Files::LeftOut {
            "Why"
        } else {
            "Kind"
        };
        let filters = Files::ALL
            .iter()
            .map(|view| {
                let title = match view {
                    Files::Chosen => "Chosen",
                    Files::All => "All Contents",
                    Files::LeftOut => "Left Out",
                };
                let count = self.contents.count(*view);
                match view {
                    Files::LeftOut if count != 0 => {
                        format!("{} ({count})", platform_case(title))
                    }
                    _ => platform_case(title),
                }
            })
            .collect();
        let widths = if list == Files::LeftOut {
            [40, 15, 45]
        } else {
            [52, 18, 30]
        };
        let mut table = row(
            key::FILES,
            "Files",
            more.unwrap_or_default(),
            Control::Table(Table {
                columns: vec![
                    column("Name", widths[0]),
                    column("Size", widths[1]),
                    column(third, widths[2]),
                ],
                shows_detail: selected.is_some(),
                search,
                rows,
                selected,
                filters,
                filter: Files::ALL
                    .iter()
                    .position(|view| *view == list)
                    .unwrap_or(0),
                buttons: vec![
                    table_button(button::FILES, "Add Files…", true),
                    table_button(button::FOLDERS, "Add Folders…", true),
                    table_button(
                        button::REMOVE,
                        "Remove",
                        list == Files::Chosen && selected.is_some(),
                    ),
                ],
                empty: match list {
                    Files::Chosen => "Add files or folders, or drop them here.",
                    Files::All => "Nothing is packed yet.",
                    Files::LeftOut => "Nothing is left out.",
                }
                .into(),
                short: true,
                delete: Some(button::REMOVE),
                ..Table::default()
            }),
        );
        table.enabled = true;
        table
    }

    fn files_rows(&self, workspace: &ArchiveWorkspace) -> Vec<Row> {
        let mut rows = Vec::new();
        // Until there is a source or an explicit empty archive, the file
        // controls must stay visible. A disclosure would have no effect.
        let required = self.sources.is_empty() && !self.empty;
        let show = self.view.show_files || required;
        if !self.view.steps && !required {
            rows.push(row(
                key::SHOW_FILES,
                &self.state(Step::Files),
                "",
                Control::Disclosure(show),
            ));
        }
        if self.view.steps || show {
            rows.push(self.files_table());
        }
        if let Some(text) = self.no_empty_archive().filter(|_| self.empty) {
            rows.push(note(key::EMPTY, true, text, None));
        }
        if self.sources.is_empty() && !self.empty {
            rows.push(note(
                key::EMPTY,
                false,
                "You can also start with an empty archive and add files later.",
                Some("Start Empty".into()),
            ));
        }
        if !self.needs_plan() {
            if let Some((text, true)) = &self.refused {
                rows.push(note(
                    key::LIMITS_REFUSED,
                    true,
                    text.clone(),
                    Some("Remove Limits".into()),
                ));
            }
            if self.contents.problems != 0 {
                let left = counted(self.contents.problems as u64, "item", "items");
                rows.push(note(
                    key::LEFT_OUT,
                    true,
                    format!("{left} cannot be packed. The rest can."),
                    (self.view.list != Files::LeftOut).then(|| "Show Them".into()),
                ));
            }
            if self.draft.format().stores_links()
                && let Some(text) = self.contents.link_note()
            {
                rows.push(note(key::LINKS, true, text, None));
            }
        }
        if self.view.steps && self.has(EditionFeature::Automation) {
            rows.push(row(
                key::LEAVE_OUT,
                "Leave files out",
                "",
                Control::Disclosure(self.view.leave_out),
            ));
            if self.view.leave_out {
                let saved = workspace.saved_filter_values();
                let mut options = vec![(None, "None".to_owned())];
                options.extend(saved.into_iter().map(|(name, rules)| (Some(rules), name)));
                rows.push(row(
                    key::FILTER,
                    "Filter",
                    "Which of the files go in. Filters are made in Settings.",
                    choice(options, &self.draft.filter, |_| {
                        "The rules of the preset".into()
                    }),
                ));
                rows.push(row(
                    key::GITIGNORE,
                    "Leave out what Git ignores",
                    "Leaves out .git and what the .gitignore files name.",
                    Control::Toggle(self.draft.gitignore),
                ));
            }
        }
        rows
    }

    fn purpose_rows(&self, workspace: &ArchiveWorkspace) -> Vec<Row> {
        let edition = self.edition();
        let draft = &self.draft;
        let mut rows = vec![row(
            key::PURPOSE,
            Step::Purpose.question(),
            "",
            Control::Radio {
                options: Purpose::offered(edition)
                    .map(|purpose| radio(purpose.title(), purpose.line(edition), true))
                    .collect(),
                selected: Purpose::offered(edition).position(|it| it == draft.purpose),
            },
        )];
        // Without Zstandard there is one way to compress it.
        let several = edition.has(EditionFeature::RarSevenZipCabAndWimWriting);
        if draft.purpose == Purpose::Linux && several {
            rows.push(row(
                key::STREAM,
                "Compressed with",
                "Zstandard is faster and smaller. Systems from before 2019 need gzip.",
                Control::Choice {
                    options: vec!["Zstandard".into(), "gzip".into()],
                    selected: usize::from(draft.kind == ArchiveKind::Tar(Some(StreamFormat::Gzip))),
                },
            ));
        }
        if draft.purpose == Purpose::Own {
            rows.push(self.kinds_table());
        }
        if draft.kind.is_stream()
            && !draft.each()
            && !self.needs_plan()
            && !self.sources.is_empty()
            && self.single_file().is_none()
            && let ArchiveKind::Stream(stream) = draft.kind
        {
            rows.push(note(
                key::ONE_FILE,
                true,
                format!("{} packs one file. A TAR holds several.", stream.name()),
                Some(format!("Use {}", ArchiveKind::Tar(Some(stream)).name())),
            ));
        }
        if let Some(text) = unused_sentence(draft) {
            rows.push(note(key::UNUSED, false, text, None));
        }
        self.add_presets(workspace, &mut rows);
        rows
    }

    fn add_presets(&self, workspace: &ArchiveWorkspace, rows: &mut Vec<Row>) {
        let presets = workspace.creation_preset_names();
        if !presets.is_empty() {
            let options = std::iter::once((None, "None".to_owned()))
                .chain(presets.into_iter().map(|name| (Some(name.clone()), name)))
                .collect();
            let used = self.preset.as_ref().map(|used| escape_display(&used.name));
            rows.push(row(
                key::PRESET,
                "Preset",
                "Fills in all pages. You can still change everything.",
                choice(options, &used, |name| name.clone().unwrap_or_default()),
            ));
        }
    }

    fn kinds_table(&self) -> Row {
        let several =
            !self.needs_plan() && !self.sources.is_empty() && self.single_file().is_none();
        let kinds = self.kinds();
        row(
            key::KINDS,
            "Formats",
            "",
            Control::Table(Table {
                columns: vec![column("Format", 34), column("Good for", 66)],
                selected: kinds.iter().position(|kind| *kind == self.draft.kind),
                rows: (0..)
                    .zip(&kinds)
                    .map(|(key, kind)| {
                        let can = !(several && kind.is_stream()) || self.draft.each();
                        TableRow {
                            key,
                            cells: vec![
                                kind.title(),
                                if can {
                                    kind.line()
                                } else {
                                    "Only for a single file."
                                }
                                .into(),
                            ],
                            enabled: can,
                            ..TableRow::default()
                        }
                    })
                    .collect(),
                ..Table::default()
            }),
        )
    }

    fn compression_rows(&self) -> Vec<Row> {
        let draft = &self.draft;
        let mut rows = Vec::new();
        if let Some(levels) = draft.kind.levels(draft.rar) {
            let all = levels.all();
            let level = draft.level().unwrap_or(levels.usual);
            let detail = if levels.store && level == 0 {
                "The files stay as they are. This is the fastest, and right for photos, videos and other archives."
            } else if level == levels.usual {
                "Good for most files."
            } else if level < levels.usual {
                "Takes less time. The archive gets larger."
            } else if draft.kind == ArchiveKind::Rar && level == levels.last {
                "A little smaller than Best, and takes several times as long."
            } else {
                "Takes more time. The archive gets smaller."
            };
            rows.push(row(
                key::LEVEL,
                "Compression",
                detail,
                Control::Scale {
                    stops: all
                        .iter()
                        .map(|level| draft.kind.level_name(*level, draft.rar))
                        .collect(),
                    selected: all.iter().position(|it| *it == level).unwrap_or(0),
                    ends: ["Faster".into(), "Smaller".into()],
                },
            ));
        } else {
            let (text, instead) = match draft.kind {
                ArchiveKind::Tar(_) => (
                    "A plain TAR is not compressed.".to_owned(),
                    ArchiveKind::Tar(Some(StreamFormat::Zstd)),
                ),
                kind => (
                    format!(
                        "{} keeps the files as they are. ZIP compresses them.",
                        kind.name()
                    ),
                    ArchiveKind::Zip,
                ),
            };
            let way = Some(format!("Use {}", instead.name()));
            rows.push(note(key::NO_LEVEL, false, text, way));
        }
        if let CreateFormat::Rar(rar) = draft.format()
            && rar.warning().is_some()
        {
            rows.push(note(
                key::RAR_WARNING,
                true,
                "Some programs, such as tar on Windows, cannot open a solid RAR 4.",
                Some("Use RAR 5".into()),
            ));
        }
        rows.push(row(
            key::ADVANCED,
            "Advanced",
            "",
            Control::Disclosure(self.view.advanced),
        ));
        if self.view.advanced {
            rows.extend(self.advanced_rows());
        }
        rows
    }

    fn advanced_rows(&self) -> Vec<Row> {
        let draft = &self.draft;
        let mut rows = Vec::new();
        match draft.kind {
            ArchiveKind::Zip => {
                rows.push(row(
                    key::ZIP64,
                    "ZIP64",
                    "For files and archives over 4 GB. Some old programs cannot open them.",
                    Control::Choice {
                        options: vec!["When it is needed".into(), "Never".into()],
                        selected: usize::from(draft.size_mode == ZipSizeMode::Classic),
                    },
                ));
                rows.push(row(
                    key::LIMITS,
                    "ZIP write limits",
                    "How large the files of a ZIP may be. This counts for every ZIP that ArcForge writes.",
                    choice(
                        ZipWriteProfile::ALL
                            .map(|profile| (profile, write_profile_summary(profile)))
                            .to_vec(),
                        &self.write_profile,
                        |_| String::new(),
                    ),
                ));
            }
            ArchiveKind::Rar => {
                rows.push(row(
                    key::RAR,
                    "Version",
                    "RAR 5 packs better and checks files with a stronger checksum. RAR 4 is for old programs.",
                    choice(
                        RarVersion::ALL.map(|it| (it, it.name().to_owned())).to_vec(),
                        &draft.rar,
                        |_| String::new(),
                    ),
                ));
                rows.push(self.solid_row());
            }
            ArchiveKind::SevenZip | ArchiveKind::SevenZipSfx => {
                rows.push(self.solid_row());
                let compresses = draft.level() != Some(0);
                let size = |bytes: &Option<u64>| {
                    bytes.map_or_else(|| "Automatic".to_owned(), binary_size)
                };
                let mut block = row(
                    key::BLOCK,
                    "Solid block size",
                    "Files are packed together up to this size.",
                    choice(
                        blocks().into_iter().map(|it| (it, size(&it))).collect(),
                        &draft.solid_block,
                        size,
                    ),
                );
                block.enabled = draft.solid();
                rows.push(block);
                let mut dictionary = row(
                    key::DICTIONARY,
                    "Dictionary limit",
                    "A larger one packs smaller and needs more memory. The level sets it otherwise.",
                    choice(
                        dictionaries().into_iter().map(|it| (it, size(&it))).collect(),
                        &draft.dictionary,
                        size,
                    ),
                );
                dictionary.enabled = compresses;
                rows.push(dictionary);
                let count = |count: &Option<u8>| {
                    count.map_or_else(|| "Automatic".to_owned(), |count| count.to_string())
                };
                let mut workers = row(
                    key::THREADS,
                    "Compression threads",
                    "More threads are faster, use more memory and can make the archive larger.",
                    choice(
                        threads().into_iter().map(|it| (it, count(&it))).collect(),
                        &draft.threads,
                        count,
                    ),
                );
                workers.enabled = compresses;
                rows.push(workers);
                let tuned = draft.dictionary.is_some()
                    || draft.threads.is_some()
                    || draft.solid_block.is_some();
                if tuned && let Some(plan) = draft.options().compression_plan() {
                    rows.push(note(key::PLAN, false, plan.description(), None));
                }
                if draft.kind == ArchiveKind::SevenZipSfx && self.offers_x64() {
                    rows.push(row(
                        key::PROCESSOR,
                        "Runs on",
                        "Arm64 is for Windows on Arm. x64 is for PCs with Intel or AMD, and Windows 11 on Arm runs it too.",
                        Control::Choice {
                            options: vec!["Arm64".into(), "x64".into()],
                            selected: usize::from(draft.x64),
                        },
                    ));
                }
            }
            ArchiveKind::Tar(_) => rows.push(row(
                key::TAR,
                "TAR format",
                "PAX keeps long names and large files. GNU and USTAR are for programs that need them.",
                choice(
                    TarVariant::ALL.map(|it| (it, it.name().to_owned())).to_vec(),
                    &draft.tar,
                    |_| String::new(),
                ),
            )),
            ArchiveKind::Cab | ArchiveKind::Wim | ArchiveKind::Stream(_) => {}
        }
        rows.push(row(
            key::KEEPS,
            &format!("What {} keeps", draft.kind.name()),
            keeps(draft.format()),
            Control::Note {
                warning: false,
                button: None,
            },
        ));
        rows
    }

    fn solid_row(&self) -> Row {
        row(
            key::SOLID,
            "Solid",
            "Packs similar files smaller. Taking out one file then reads those before it.",
            Control::Toggle(self.draft.solid()),
        )
    }

    fn protection_rows(&self, workspace: &ArchiveWorkspace) -> Vec<Row> {
        let draft = &self.draft;
        let kind = draft.kind;
        let (password, names) = (kind.has_password(), kind.hides_names());
        let mut rows = vec![row(
            key::PROTECT,
            Step::Protection.question(),
            "",
            Control::Radio {
                options: vec![
                    radio(
                        "No password",
                        "Anyone who has the archive can open it.",
                        true,
                    ),
                    radio(
                        "A password for the files",
                        "The names of the files stay readable.",
                        password,
                    ),
                    radio(
                        "A password for the files and their names",
                        "Without the password nobody sees what is inside.",
                        names,
                    ),
                ],
                selected: Some(match (draft.protected(), draft.hide_names) {
                    (false, _) => 0,
                    (true, false) => 1,
                    (true, true) => 2,
                }),
            },
        )];
        // The reason stands here also before anyone asked for a password.
        if !password {
            let formats = arcforge_core::archive::password_formats();
            let (text, instead) = if kind == ArchiveKind::SevenZipSfx {
                (
                    "A self-extracting archive has no password: the program in it does not decrypt. A 7z has one.".to_owned(),
                    ArchiveKind::SevenZip,
                )
            } else {
                (
                    format!("{} has no password. {formats} have one.", kind.name()),
                    if draft.hide_names {
                        ArchiveKind::SevenZip
                    } else {
                        ArchiveKind::Zip
                    },
                )
            };
            rows.push(note(
                key::NO_PASSWORD,
                draft.protected(),
                text,
                Some(format!("Use {}", instead.name())),
            ));
        } else if !names {
            rows.push(note(
                key::NO_PASSWORD,
                draft.protected() && draft.hide_names,
                format!("{} cannot hide names. 7z and RAR can.", kind.name()),
                Some("Use 7z".into()),
            ));
        } else if draft.protected()
            && let CreateFormat::Rar(rar) = draft.format()
            && let Some(text) = rar.encryption_problem(true)
        {
            rows.push(note(key::NO_PASSWORD, true, text, Some("Use RAR 5".into())));
        }
        if !draft.protected() || !password {
            return rows;
        }
        if self.stored.is_some() && matches!(self.typed, Typed::Nothing) {
            let name = self.preset.as_ref().map(|used| escape_display(&used.name));
            rows.push(note(
                key::STORED,
                false,
                format!(
                    "The archive gets the password of the preset “{}”.",
                    name.unwrap_or_default()
                ),
                Some("Use Another One".into()),
            ));
            return rows;
        }
        let aids = new_password_aids();
        let set = matches!(self.typed, Typed::Password { .. });
        rows.push(row(
            key::PASSWORD,
            "Password",
            "A forgotten password cannot be recovered.",
            Control::NewPassword(NewPassword {
                field: FIELD.into(),
                repeat: CONFIRM.into(),
                reveal: aids.reveal_label.into(),
                suggest: aids.suggest_label.into(),
                matching: aids.matching.into(),
                differing: aids.differing.into(),
                button: platform_case(if set {
                    "Change Password…"
                } else {
                    "Set Password…"
                }),
                entered: self.entered(),
                suggestion: Suggestion::new(move || {
                    let mut text = aids.suggest.make()?;
                    Some(Secret::new(std::mem::take(&mut *text)))
                }),
            }),
        ));
        // A remembered password belongs to one archive.
        if let Some(store) = workspace.credential_store().filter(|_| !draft.each()) {
            rows.push(row(
                key::REMEMBER,
                store.remember_label(),
                "Opens this archive on this computer without asking.",
                Control::Toggle(self.remember_password),
            ));
        }
        rows
    }

    fn parts_rows(&self) -> Vec<Row> {
        let draft = &self.draft;
        let split = parts::split(draft);
        let mut rows = vec![row(
            key::PARTS,
            Step::Parts.question(),
            "",
            Control::Radio {
                options: vec![
                    radio("One file", "The easiest to copy and to open.", true),
                    radio(
                        "Several parts",
                        "For mail, or for a disk that does not take the whole archive.",
                        split.is_ok(),
                    ),
                ],
                selected: Some(usize::from(draft.part_size().is_some())),
            },
        )];
        if let Err(reason) = split {
            rows.push(missing(key::NO_PARTS, reason));
        }
        if let Some(size) = draft.part_size() {
            let own = self.view.own_size.as_ref();
            let mut options: Vec<_> = parts::sizes(draft)
                .into_iter()
                .map(|(size, title)| (Some(size), title))
                .collect();
            options.push((None, "Another size".into()));
            let known = options.iter().any(|(it, _)| *it == Some(size)) && own.is_none();
            // Beside the text that it is about, and nowhere else.
            let problem = own
                .and_then(|(_, reason)| reason.clone())
                .or_else(|| self.parts_problem());
            rows.push(row(
                key::PART_SIZE,
                "Size of a part",
                if known || problem.is_none() {
                    self.parts_sentence()
                } else {
                    String::new()
                },
                choice(options, &known.then_some(size), |_| String::new()),
            ));
            if !known {
                let text = own.map_or_else(|| size_name(draft, size), |(text, _)| text.clone());
                rows.push(row(
                    key::OWN_SIZE,
                    "Another size",
                    problem.unwrap_or_else(|| "A number and MB or GB.".into()),
                    Control::Text {
                        value: text,
                        hint: "250 MB".into(),
                        live: false,
                    },
                ));
            }
        }
        if draft.part_size().is_some() && parts::ways(draft).len() > 1 {
            let cut = draft.cut().unwrap_or(VolumeKind::Native);
            let options = parts::ways(draft)
                .iter()
                .map(|way| (*way, self.cut_title(*way)))
                .collect();
            rows.push(row(
                key::CUT,
                "Kind of parts",
                match cut {
                    VolumeKind::Native => "The parts that the ZIP format has. WinZip and 7-Zip open them.",
                    VolumeKind::Numbered => "One ZIP cut into pieces. 7-Zip opens them, and joining them gives the ZIP again.",
                },
                choice(options, &cut, |_| String::new()),
            ));
        }
        rows.push(heading("If the Archive Gets Damaged"));
        let recovery = parts::recovery(draft);
        match recovery {
            Err(reason) => rows.push(missing(key::NO_RECOVERY, reason)),
            Ok(()) => rows.push(row(
                key::RECOVERY,
                "Recovery data",
                format!(
                    "Repairs damage of up to about this share, with {}. The archive gets that much larger.",
                    repair_menu_path()
                ),
                choice(
                    RECOVERY
                        .map(|share| {
                            let title = |share| format!("{share}%");
                            (share, share.map_or_else(|| "None".to_owned(), title))
                        })
                        .to_vec(),
                    &draft.recovery(),
                    |share| format!("{}%", share.unwrap_or_default()),
                ),
            )),
        }
        match parts::spare(draft) {
            // One reason is enough when nothing of this is possible.
            Err(_) if recovery.is_err() || draft.part_size().is_none() => {}
            Err(reason) => rows.push(missing(key::NO_SPARE, reason)),
            Ok(()) => rows.push(row(
                key::SPARE,
                "Spare parts",
                format!(
                    "Each one replaces a part that is lost, with {}. They lie beside the others and end in .rev.",
                    rebuild_menu_path()
                ),
                choice(
                    SPARES
                        .map(|share| (share, spare_name(share.as_ref())))
                        .to_vec(),
                    &draft.spare(),
                    |share| spare_name(share.as_ref()),
                ),
            )),
        }
        rows
    }

    /// How many parts there will be, and their names, or why there cannot be
    /// so many.
    fn parts_sentence(&self) -> String {
        if let Some(problem) = self.parts_problem() {
            return problem;
        }
        let options = self.draft.options();
        let estimate = match &self.inputs {
            Some(super::CreationPlan::Combined(inputs)) if !self.needs_plan() => {
                options.volume_estimate(inputs)
            }
            Some(super::CreationPlan::Separate(batch)) if !self.needs_plan() => {
                let fits = |inputs| {
                    let estimate = options.volume_estimate(inputs);
                    estimate.is_none_or(|estimate| estimate.volumes == 1)
                };
                return if batch.archives().iter().all(|it| fits(&it.inputs)) {
                    "Each archive fits into one part."
                } else {
                    "An archive that is larger gets several parts. All of them are needed to open it."
                }
                .into();
            }
            _ => None,
        };
        let Some(estimate) = estimate else {
            return String::new();
        };
        if estimate.volumes == 1 {
            #[cfg(target_os = "macos")]
            if matches!(options.format, CreateFormat::Zip)
                && let Some(path) = options.volume_name(Path::new(&self.name()), 1, 1)
            {
                let opening = native_path::bounded(&path);
                return format!("All files fit into one part. Open “{opening}”.");
            }
            return "All files fit into one part.".into();
        }
        let name = self.name();
        let part = |index| {
            let path = options.volume_name(Path::new(&name), index, estimate.volumes)?;
            Some(native_path::bounded(&path))
        };
        let names = match (part(1), part(2), part(estimate.volumes)) {
            (Some(first), Some(second), Some(last)) if estimate.volumes > 2 => {
                format!(": {first}, {second} … {last}")
            }
            (Some(first), Some(second), _) => format!(": {first} and {second}"),
            _ => String::new(),
        };
        #[cfg(target_os = "macos")]
        if matches!(options.format, CreateFormat::Zip)
            && let Some(volumes) = options.volumes()
        {
            let index = match volumes.kind {
                VolumeKind::Native => estimate.volumes,
                VolumeKind::Numbered => 1,
            };
            if let Some(opening) = part(index) {
                return format!(
                    "{}{names}. Open “{opening}”. Keep all parts together.",
                    estimate.label()
                );
            }
        }
        format!(
            "{}{names}. All of them are needed to open the archive.",
            estimate.label()
        )
    }

    fn cut_title(&self, way: VolumeKind) -> String {
        match way {
            VolumeKind::Native => "Split ZIP (.z01, .z02, .zip)".into(),
            VolumeKind::Numbered => "Numbered files (.zip.001)".into(),
        }
    }

    fn save_rows(&self, workspace: &ArchiveWorkspace) -> Vec<Row> {
        let draft = &self.draft;
        let mut rows = Vec::new();
        if draft.each() {
            rows.push(note(
                key::NAME,
                false,
                match &draft.name_pattern {
                    Some(pattern) if self.refused_pattern().is_none() => format!(
                        "Each archive is named after its item, as “{}”.",
                        escape_display(pattern.as_str())
                    ),
                    _ => "Each archive is named after its item.".into(),
                },
                None,
            ));
        } else {
            let problem = check_name(&self.name(), self.in_parts()).err();
            rows.push(row(
                key::NAME,
                "Name",
                problem.unwrap_or_default(),
                Control::Text {
                    value: self.name(),
                    hint: self.name(),
                    live: false,
                },
            ));
        }
        if let (Some(reason), Some(pattern)) = (self.pattern_problem(), &draft.name_pattern) {
            let pattern = escape_display(pattern.as_str());
            let text = format!(
                "The preset names archives “{pattern}”, and that gives no name for these files: {reason}. The usual name is used."
            );
            rows.push(note(key::NO_PATTERN, true, text, None));
        }
        if let Some(folder) = self.missing_folder() {
            rows.push(note(key::NO_FOLDER, true, folder_is_gone(folder), None));
        }
        rows.push(row(
            key::FOLDER,
            "Folder",
            self.folder()
                .map_or_else(String::new, |folder| native_path::bounded(&folder)),
            Control::Choice {
                selected: self
                    .folders()
                    .iter()
                    .position(|folder| Some(folder) == self.folder().as_ref())
                    .unwrap_or(usize::MAX),
                options: self
                    .folders()
                    .iter()
                    .map(|folder| folder_name(folder))
                    .chain([platform_case("Choose Folder…")])
                    .collect(),
            },
        ));
        // After Create the same reason is at the top of the page.
        let failed = self
            .problem
            .as_ref()
            .is_some_and(|it| it.step == Step::Save);
        if let Some(Some(reason)) = self.room.as_ref().and_then(Room::answer)
            && !failed
        {
            rows.push(note(key::ROOM, true, contents::sentence(reason), None));
        }
        if self.sources.len() > 1 || draft.each {
            let can = draft.kind.writes_each();
            let mut each = row(
                key::EACH,
                "One archive for each item",
                if draft.kind.is_stream() {
                    "Folders are left out: each file holds one file."
                } else {
                    ""
                },
                Control::Toggle(draft.each()),
            );
            each.enabled = can;
            rows.push(each);
            if !can {
                rows.push(note(
                    key::NOT_EACH,
                    false,
                    format!(
                        "{} holds all items together. A ZIP can be made for each.",
                        draft.kind.name()
                    ),
                    Some("Use ZIP".into()),
                ));
            }
        }
        if self.has(EditionFeature::Automation) && workspace.post_action_host().is_some() {
            rows.push(heading("Afterward"));
            rows.extend(self.after_rows());
        }
        rows.push(heading("Summary"));
        rows.push(note(key::SUMMARY, false, self.summary_text(), None));
        if self.has(EditionFeature::Automation) {
            if let Some(name) = &self.view.preset_name {
                rows.push(row(
                    key::PRESET_NAME,
                    "Preset name",
                    "The password is not saved. The preset asks for one.",
                    Control::Text {
                        value: name.clone(),
                        hint: String::new(),
                        live: true,
                    },
                ));
            }
            let naming = self.view.preset_name.is_some();
            rows.push(row(
                key::SAVE_PRESET,
                self.view
                    .preset_saved
                    .as_deref()
                    .unwrap_or("Keep these choices for other archives"),
                "",
                press(if naming {
                    "Save Preset"
                } else {
                    "Save as Preset…"
                }),
            ));
        }
        rows
    }

    pub(super) fn after_rows(&self) -> Vec<Row> {
        let after = &self.draft.after;
        let mut sources = vec![
            (SourceAction::Keep, "Leave them where they are".to_owned()),
            (
                SourceAction::Trash,
                platform_case(relocation::MOVE_TO_TRASH),
            ),
        ];
        if let Some(SourceAction::Move { folder }) = self.move_target() {
            let title = format!("Move to {}", folder_name(&folder));
            sources.push((SourceAction::Move { folder }, title));
        }
        let mut rows = vec![
            row(
                key::SOURCES,
                "The packed files",
                "They move only after the archive was written and checked.",
                choice(sources, &after.sources, |_| String::new()),
            ),
            row(
                key::REVEAL,
                if cfg!(target_os = "macos") {
                    "Show the archive in Finder"
                } else if cfg!(windows) {
                    "Show the archive in File Explorer"
                } else {
                    "Show the archive in the file manager"
                },
                "",
                Control::Toggle(after.reveal),
            ),
            row(
                key::NOTIFY,
                "Show a notification",
                "",
                Control::Toggle(after.notify),
            ),
        ];
        let programs = self
            .preset
            .as_ref()
            .and_then(|used| used.values.after.as_ref())
            .map_or(0, |plan| plan.programs.len());
        if programs != 0 {
            rows.push(row(
                key::PROGRAMS,
                &format!(
                    "Run {} of the preset",
                    counted(programs as u64, "program", "programs")
                ),
                "",
                Control::Toggle(!after.programs.is_empty()),
            ));
        }
        rows
    }

    /// The folders to choose from: the one on screen, the one of the files,
    /// and the last one.
    fn folders(&self) -> Vec<std::path::PathBuf> {
        let mut folders = Vec::new();
        for folder in [
            self.beside_files(),
            self.last_folder.clone(),
            self.draft.folder.clone(),
        ]
        .into_iter()
        .flatten()
        .filter(|folder| self.missing_folder() != Some(folder))
        {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        folders
    }

    /// All pages in sentences.
    fn summary_text(&self) -> String {
        let draft = &self.draft;
        let mut text = String::new();
        let folder = self.folder().map(|folder| folder_name(&folder));
        let into = folder.map_or_else(String::new, |folder| format!(" in {folder}"));
        let what = if self.sources.is_empty() {
            "An empty archive".to_owned()
        } else if self.needs_plan() {
            counted(self.sources.len() as u64, "item", "items")
        } else {
            self.contents.summary()
        };
        text.push_str(&if draft.each() {
            let kind = if draft.kind.is_stream() {
                format!("{} file", draft.kind.name())
            } else {
                "ZIP".into()
            };
            format!("{what}. Each item becomes a {kind}{into}.")
        } else {
            format!("{what}, in “{}”{into}.", escape_display(&self.name()))
        });
        match (draft.level(), draft.level_name().as_str()) {
            (None, _) => text.push_str(" Not compressed."),
            (Some(_), "No compression") => text.push_str(" No compression."),
            (Some(_), "Normal") => text.push_str(" Normal compression."),
            (Some(_), name) => text.push_str(&format!(" Compression: {name}.")),
        }
        text.push_str(match (draft.protected(), draft.hide_names) {
            _ if !self.has(EditionFeature::ProtectedArchives) => "",
            (false, _) => " No password.",
            _ if self.password_obstacle().is_some() => " The password is still missing.",
            (true, false) => " Protected with a password.",
            (true, true) => " Protected with a password, names hidden.",
        });
        let part_size = draft.part_size();
        #[cfg(target_os = "macos")]
        let part_size = part_size.filter(|_| !matches!(self.view.own_size, Some((_, Some(_)))));
        if let Some(size) = part_size {
            text.push_str(&format!(" In parts of {}.", size_name(draft, size)));
            #[cfg(target_os = "macos")]
            if draft.kind == ArchiveKind::Zip && !draft.each() && !self.needs_plan() {
                let parts = self.parts_sentence();
                if !parts.is_empty() {
                    text.push(' ');
                    text.push_str(&parts);
                }
            }
        }
        if let Some(share) = draft.recovery() {
            text.push_str(&format!(" {share}% recovery data."));
        }
        if let Some(share) = draft.spare() {
            text.push_str(&format!(" Spare parts: {}.", spare_name(Some(&share))));
        }
        let left = self.contents.count(Files::LeftOut);
        if left != 0 && !self.needs_plan() {
            let (count, are) = (left as u64, if left == 1 { "is" } else { "are" });
            text.push_str(&format!(
                " {} {are} left out.",
                counted(count, "item", "items")
            ));
        }
        if let Some(unused) = unused_sentence(draft) {
            text.push(' ');
            text.push_str(&unused);
        }
        if let Some(extras) = self.extras().filter(|_| !self.sources.is_empty()) {
            text.push_str(&left_behind(extras));
        }
        text.push_str(&self.afterward());
        text
    }

    /// What happens when the archive is there. The files that go away matter
    /// most, so they come first.
    ///
    /// The plan is taken apart without `..`: nothing may happen to the files
    /// that this sentence does not say.
    pub(super) fn afterward(&self) -> String {
        let PostActionPlan {
            programs,
            sources,
            reveal,
            notify,
        } = &self.draft.after;
        if !self.has(EditionFeature::Automation) {
            return String::new();
        }
        let files = match sources {
            SourceAction::Keep => None,
            SourceAction::Trash if cfg!(windows) => {
                Some("the packed files go to the Recycle Bin".to_owned())
            }
            SourceAction::Trash => Some("the packed files go to the Trash".to_owned()),
            SourceAction::Move { folder } => {
                Some(format!("the packed files move to {}", folder_name(folder)))
            }
        };
        let manager = if cfg!(target_os = "macos") {
            "Finder shows the archive"
        } else if cfg!(windows) {
            "File Explorer shows the archive"
        } else {
            "the file manager shows the archive"
        };
        let programs = programs.len() as u64;
        let ends = if programs == 1 { "runs" } else { "run" };
        let steps: Vec<_> = [
            files,
            reveal.then(|| manager.to_owned()),
            notify.then(|| "a notification comes".to_owned()),
            (programs != 0).then(|| format!("{} {ends}", counted(programs, "program", "programs"))),
        ]
        .into_iter()
        .flatten()
        .collect();
        match steps.as_slice() {
            [] => String::new(),
            [one] => format!(" Afterward {one}."),
            [first @ .., last] => format!(" Afterward {} and {last}.", first.join(", ")),
        }
    }

    /// The folder that the packed files can go to: the one of the preset,
    /// also when another choice is on.
    fn move_target(&self) -> Option<SourceAction> {
        let of_preset = self
            .preset
            .as_ref()
            .and_then(|used| used.values.after.as_ref())
            .map(|plan| &plan.sources);
        [Some(&self.draft.after.sources), of_preset]
            .into_iter()
            .flatten()
            .find(|sources| matches!(sources, SourceAction::Move { .. }))
            .cloned()
    }
}

/// What the page says until another folder is chosen.
pub(super) fn folder_is_gone(folder: &Path) -> String {
    format!(
        "The folder {} is not there. Choose another one.",
        native_path::display(folder)
    )
}

/// What the files have and the archive does not keep.
pub(super) fn left_behind(extras: InputExtras) -> String {
    let attributes = if cfg!(target_os = "macos") {
        "Finder tags, comments or resource forks"
    } else {
        "extended attributes"
    };
    let has: Vec<_> = [
        (extras.attributes, attributes),
        (extras.access_lists, "access lists"),
    ]
    .into_iter()
    .filter_map(|(has, what)| has.then_some(what))
    .collect();
    let mut text = String::new();
    if !has.is_empty() {
        let has = has.join(" and ");
        text.push_str(&format!(
            " Some files have {has}. The archive does not keep them."
        ));
    }
    if extras.other_owner {
        text.push_str(
            " Some files belong to other users. The archive does not keep who owns them.",
        );
    }
    text
}

/// "ZIP has no parts and no recovery data. These choices are not used."
pub(super) fn unused_sentence(draft: &Draft) -> Option<String> {
    let unused = draft.unused();
    let list = match unused.as_slice() {
        [] => return None,
        [one] => format!("no {one}"),
        [first @ .., last] => {
            let first: Vec<_> = first.iter().map(|it| format!("no {it}")).collect();
            format!("{} and no {last}", first.join(", "))
        }
    };
    let used = if unused.len() == 1 {
        "This choice is not used."
    } else {
        "These choices are not used."
    };
    let list = list.replace("no one archive for each item", "one archive for all items");
    // RAR 5 has what the old version has not.
    let name = match (draft.kind, draft.rar, draft.part_size()) {
        (ArchiveKind::Rar, RarVersion::Rar4, Some(_)) => "A RAR 4 in parts".into(),
        (ArchiveKind::Rar, RarVersion::Rar4, None) => "RAR 4".into(),
        _ => draft.kind.name(),
    };
    Some(format!("{name} has {list}. {used}"))
}

pub(super) fn spare_name(share: Option<&RarRecoveryVolumes>) -> String {
    match share {
        None => "None".into(),
        Some(RarRecoveryVolumes::Percent(percent)) => format!("{percent}% of the parts"),
        Some(RarRecoveryVolumes::Count(count)) => counted(u64::from(*count), "part", "parts"),
    }
}

/// The name a part's size has in the list, or its bytes.
pub(super) fn size_name(draft: &Draft, bytes: u64) -> String {
    let offered = parts::sizes(draft)
        .into_iter()
        .find(|(size, _)| *size == bytes);
    offered.map_or_else(
        || volume_size_label(bytes),
        |(_, title)| title.split(" (").next().unwrap_or_default().to_owned(),
    )
}

/// The last part of a folder's path, or all of it.
fn folder_name(folder: &Path) -> String {
    folder.file_name().map_or_else(
        || native_path::bounded(folder),
        |name| native_path::bounded(Path::new(name)),
    )
}

impl ArchiveWorkspace {
    /// The window of New Archive as it is now.
    pub(crate) fn new_archive_form(&self) -> Option<Form> {
        let creation = self
            .new_archive
            .as_ref()
            .filter(|creation| creation.window_open())?;
        let locked = creation.locked();
        #[cfg(target_os = "macos")]
        if self.appkit_forms()
            && let Some(name) = &creation.view.preset_name
        {
            return Some(creation.preset_question(name));
        }
        let mut assistant = creation.assistant();
        if !creation.view.steps {
            let mut rows = creation.short_rows(self, &mut assistant);
            if locked {
                for row in &mut rows {
                    row.enabled = false;
                }
            }
            return Some(Form {
                title: platform_case("New Archive"),
                pages: vec![Page {
                    title: platform_case("New Archive"),
                    question: platform_case("New Archive"),
                    rows,
                    ..Page::default()
                }],
                assistant: Some(assistant),
                ..Form::default()
            });
        }
        let pages = creation
            .steps()
            .map(|step| {
                // Only the page on screen needs its rows.
                let mut rows = if step == creation.view.step {
                    self.creation_rows(creation, step)
                } else {
                    Vec::new()
                };
                for row in rows.iter_mut().filter(|_| locked) {
                    row.enabled = false;
                }
                Page {
                    title: step.title().into(),
                    symbol: step.symbol(),
                    state: creation.state(step),
                    question: step.question().into(),
                    rows,
                }
            })
            .collect();
        Some(Form {
            title: platform_case("New Archive"),
            pages,
            page: creation.page_of(creation.view.step),
            assistant: Some(assistant),
            ..Form::default()
        })
    }

    fn creation_rows(&self, creation: &NewArchive, step: Step) -> Vec<Row> {
        let mut rows: Vec<Row> = creation.problem_row(step).into_iter().collect();
        rows.extend(match step {
            Step::Files => creation.files_rows(self),
            Step::Purpose => creation.purpose_rows(self),
            Step::Compression => creation.compression_rows(),
            Step::Protection => creation.protection_rows(self),
            Step::Parts => creation.parts_rows(),
            Step::Save => creation.save_rows(self),
        });
        if step != Step::Files {
            rows.push(row(
                key::FEWER,
                "",
                "",
                Control::Button {
                    title: platform_case("Fewer Options"),
                },
            ));
        }
        rows
    }

    /// Apply what the user did in the window.
    pub(crate) fn apply_new_archive_event(&mut self, event: FormEvent, context: &egui::Context) {
        #[cfg(target_os = "macos")]
        let native = self.appkit_forms();
        #[cfg(target_os = "macos")]
        if native && self.handle_preset_question(&event, context) {
            return;
        }
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        let acts = matches!(
            event,
            FormEvent::Page(_) | FormEvent::Detail(_) | FormEvent::Finish
        );
        if creation.locked() && acts {
            return;
        }
        if creation.order.is_some() {
            creation.late.push(Late::Event(event));
            return;
        }
        let looks = matches!(
            event,
            FormEvent::Page(_)
                | FormEvent::Detail(_)
                | FormEvent::Press {
                    row: key::ELSEWHERE | key::FEWER
                }
                | FormEvent::Finish
                | FormEvent::Filter { .. }
                | FormEvent::Search { .. }
                | FormEvent::Select {
                    row: key::FILES,
                    ..
                }
                | FormEvent::Toggle {
                    row: key::ADVANCED | key::LEAVE_OUT | key::SHOW_FILES,
                    ..
                }
        );
        if !looks {
            // After a change, the last saved preset may no longer describe
            // the draft. Merely switching pages keeps the confirmation.
            #[cfg(target_os = "macos")]
            if native {
                creation.view.preset_saved = None;
            }
            creation.touched = true;
            // Create waited for the files, and this is another answer than
            // the one that it was pressed for.
            creation.create_when_ready = false;
        }
        match event {
            FormEvent::Detail(steps) => creation.view.steps = steps,
            FormEvent::Press { row: key::FEWER } => creation.view.steps = false,
            FormEvent::Press {
                row: key::ELSEWHERE,
            } => {
                if let Some((step, _)) = creation.short_notice() {
                    creation.view.step = step;
                    creation.view.steps = true;
                }
            }
            FormEvent::Page(page) => {
                creation.view.steps = true;
                let step = creation.steps().nth(page);
                creation.view.step = step.unwrap_or(creation.view.step);
            }
            FormEvent::Finish => self.finish_creation(context),
            FormEvent::Files(paths) => creation.add_sources(paths),
            FormEvent::Filter {
                row: key::FILES,
                filter,
            } => {
                creation.view.list = Files::ALL.get(filter).copied().unwrap_or_default();
                creation.view.selected = None;
            }
            FormEvent::Search {
                row: key::FILES,
                text,
            } => {
                creation.view.search = text;
                creation.view.selected = None;
            }
            FormEvent::Select {
                row: key::FILES,
                item,
            } => creation.view.selected = item,
            FormEvent::Select {
                row: key::KINDS,
                item,
            } => creation.select_kind(item),
            FormEvent::TableButton {
                row: key::FILES,
                button,
                item,
            } => match button {
                button::REMOVE => creation.remove(item),
                _ => {
                    // Leave the list open for another Add after a file panel.
                    creation.view.show_files = true;
                    self.native_picker_request = Some(NativePickerPurpose::CreateSources {
                        folders: button == button::FOLDERS,
                    });
                }
            },
            FormEvent::Password {
                row: key::PASSWORD,
                entry,
            } => creation.type_password(entry),
            FormEvent::Toggle { row, on } => creation.toggle(row, on),
            FormEvent::Edit { row, text } => creation.edit(row, text),
            FormEvent::Choose {
                row: key::PRESET,
                option,
            } => {
                self.choose_creation_preset(option);
            }
            FormEvent::Choose {
                row: key::FILTER,
                option,
            } => {
                let saved = self.saved_filter_values();
                if let Some(creation) = &mut self.new_archive {
                    // The rules of a preset are the last option, and it is
                    // on already.
                    match option.checked_sub(1).map(|at| saved.into_iter().nth(at)) {
                        None => creation.draft.filter = None,
                        Some(Some((_, rules))) => creation.draft.filter = Some(rules),
                        Some(None) => {}
                    }
                }
            }
            FormEvent::Choose {
                row: key::LIMITS,
                option,
            } => {
                if let Some(profile) = ZipWriteProfile::ALL.get(option) {
                    creation.write_profile = *profile;
                    self.set_zip_write_profile(*profile, context);
                }
            }
            FormEvent::Choose {
                row: key::FOLDER,
                option,
            } => match creation.folders().into_iter().nth(option) {
                Some(folder) => self.creation_folder_picked(Some(folder)),
                None => {
                    self.native_picker_request = Some(NativePickerPurpose::CreateFolder);
                }
            },
            FormEvent::Choose { row, option } => creation.choose(row, option),
            FormEvent::Press { row: key::PASSWORD } => creation.prompting = Some(None),
            FormEvent::Press {
                row: key::LIMITS_REFUSED,
            } => {
                creation.write_profile = ZipWriteProfile::NoLimits;
                self.set_zip_write_profile(ZipWriteProfile::NoLimits, context);
            }
            FormEvent::Press {
                row: key::SAVE_PRESET,
            } => self.save_creation_preset(context),
            FormEvent::Press { row } => creation.press(row),
            _ => {}
        }
    }

    /// The names of the presets for new archives, as the menus have them.
    fn creation_preset_names(&self) -> Vec<String> {
        self.preset_names(PresetKind::Create)
    }

    /// Fill in the pages with a preset, or start again without one.
    fn choose_creation_preset(&mut self, option: usize) {
        let used = match option.checked_sub(1) {
            Some(index) => match self.usable_creation_preset(index) {
                Some(Ok(used)) => Some(used),
                Some(Err(reason)) => {
                    if let Some(creation) = &mut self.new_archive {
                        creation.fail(Step::Purpose, reason);
                    }
                    return;
                }
                None => return,
            },
            None => None,
        };
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        creation.problem = None;
        match used {
            Some(used) => creation.fill_in(used),
            None => {
                creation.preset = None;
                creation.stored = None;
                creation.look = None;
                creation.look_due = false;
                creation.view.own_size = None;
                creation.draft = Draft {
                    name: creation.draft.name.take(),
                    ..Default::default()
                };
                if let Some(name) = creation.draft.name.take() {
                    creation.type_name(&name);
                }
            }
        }
    }

    /// Ask for the name of the preset first, then save it.
    fn save_creation_preset(&mut self, context: &egui::Context) {
        #[cfg(target_os = "macos")]
        let native_question = self.appkit_forms();
        #[cfg(target_os = "macos")]
        let read_only = native_question && self.settings_read_only();
        let mut list = self.presets.clone();
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        creation.view.preset_saved = None;
        let Some(name) = creation.view.preset_name.take() else {
            #[cfg(target_os = "macos")]
            if native_question {
                creation.view.include_folder = false;
            }
            creation.view.preset_name = Some(list.free_name(&creation.draft.kind.name()));
            return;
        };
        #[cfg(target_os = "macos")]
        if read_only {
            creation.view.preset_name = Some(name);
            creation.view.preset_saved =
                Some("The preset could not be saved because settings are read-only.".into());
            return;
        }
        let approved = creation
            .preset
            .as_ref()
            .is_none_or(|used| used.approved || creation.draft.after.programs.is_empty());
        let preset = creation.draft.preset();
        #[cfg(target_os = "macos")]
        let preset = if native_question {
            arcforge_core::archive::preset::CreatePreset {
                destination: creation
                    .folder()
                    .filter(|_| creation.view.include_folder)
                    .map(arcforge_core::archive::preset::DestinationPolicy::Folder),
                ..preset
            }
        } else {
            preset
        };
        match list.add(name.trim(), Preset::Create(preset)) {
            Ok(id) => {
                creation.view.preset_saved =
                    Some(format!("Saved as “{}”.", escape_display(name.trim())));
                if let Some(item) = list.get(&id) {
                    let preset = Box::new(item.clone());
                    self.change_presets(
                        PresetChange::Put {
                            preset,
                            after: None,
                            approved,
                            fresh_password: None,
                        },
                        context,
                    );
                }
            }
            Err(error) => {
                creation.view.preset_saved = Some(error.to_string());
                creation.view.preset_name = Some(name);
            }
        }
    }
}

impl NewArchive {
    /// What the password fields start with. A failed write opens a new
    /// window, and its fields have to show what the archive would get.
    fn entered(&self) -> Suggestion {
        match &self.typed {
            Typed::Password {
                text: Some(text), ..
            } => {
                let text = text.clone();
                Suggestion::new(move || Some(Secret::clone(&text)))
            }
            _ => Suggestion::default(),
        }
    }

    /// Take the selected item off the list and select its neighbor, so
    /// several can be removed one after the other.
    fn remove(&mut self, item: Option<u32>) {
        let at = self
            .sources
            .iter()
            .position(|source| Some(contents::key(source)) == item);
        let Some(at) = at.filter(|_| self.view.list == Files::Chosen) else {
            return;
        };
        Arc::make_mut(&mut self.sources).remove(at);
        let next = self.sources.get(at).or(self.sources.last());
        self.view.selected = next.map(|source| contents::key(source));
        self.problem = None;
        if self.sources.is_empty() {
            self.inputs = None;
            self.contents = Default::default();
            self.summary = Default::default();
            self.planned = None;
        }
    }

    fn select_kind(&mut self, item: Option<u32>) {
        let kind = item
            .and_then(|item| usize::try_from(item).ok())
            .and_then(|item| self.kinds().get(item).copied());
        if let Some(kind) = kind.filter(|kind| *kind != self.draft.kind) {
            self.choose_kind(kind);
        }
    }

    fn type_password(&mut self, entry: PasswordEntry) {
        self.problem = None;
        self.typed = match entry {
            PasswordEntry::Empty => Typed::Nothing,
            PasswordEntry::Differs => Typed::Differs,
            PasswordEntry::Same(secret) => super::ArchivePassword::new(secret.text().to_owned())
                .map_or(Typed::Nothing, |password| Typed::Password {
                    password,
                    text: Some(Arc::new(secret)),
                }),
        };
    }

    fn toggle(&mut self, row: u16, on: bool) {
        let draft = &mut self.draft;
        match row {
            key::SHOW_FILES => {
                self.view.show_files = on;
                return;
            }
            key::PROTECT if !self.view.steps => {
                if !on {
                    self.view.hide_on_enable = draft.hide_names;
                }
                let hide = self.view.hide_on_enable && draft.kind.hides_names();
                self.choose(key::PROTECT, if on { 1 + usize::from(hide) } else { 0 });
                return;
            }
            key::LEAVE_OUT => self.view.leave_out = on,
            key::ADVANCED => self.view.advanced = on,
            key::GITIGNORE => draft.gitignore = on,
            key::SOLID => {
                draft.solid = Some(on);
                draft.chosen.solid = true;
            }
            key::REMEMBER => self.remember_password = on,
            key::EACH => draft.each = on,
            key::REVEAL => draft.after.reveal = on,
            key::NOTIFY => draft.after.notify = on,
            key::PROGRAMS => {
                let programs = self
                    .preset
                    .as_ref()
                    .and_then(|used| used.values.after.as_ref())
                    .map(|plan| plan.programs.clone());
                draft.after.programs = programs.filter(|_| on).unwrap_or_default();
            }
            _ => return,
        }
        self.problem = None;
    }

    fn edit(&mut self, row: u16, text: String) {
        match row {
            key::NAME => self.type_name(&text),
            key::PRESET_NAME => self.view.preset_name = Some(text),
            key::OWN_SIZE => {
                let size = parts::parse_size(&text);
                if let Ok(size) = size {
                    self.draft.parts = Some(size);
                }
                self.view.own_size = Some((text, size.err()));
            }
            _ => {}
        }
    }

    fn choose(&mut self, row: u16, option: usize) {
        self.problem = None;
        let draft = &mut self.draft;
        match row {
            key::PURPOSE => {
                if let Some(purpose) = Purpose::offered(self.edition()).nth(option) {
                    self.change_kind(|draft, edition| draft.choose_purpose(purpose, edition));
                    if purpose == Purpose::Own {
                        self.view.steps = true;
                        self.view.step = Step::Purpose;
                    }
                }
            }
            key::STREAM => {
                let stream = [StreamFormat::Zstd, StreamFormat::Gzip].get(option);
                if let Some(stream) = stream {
                    self.choose_kind(ArchiveKind::Tar(Some(*stream)));
                }
            }
            key::LEVEL => {
                if let Some(levels) = draft.kind.levels(draft.rar)
                    && let Some(level) = levels.all().get(option)
                {
                    draft.effort = Some(levels.effort(*level));
                    draft.chosen.effort = true;
                }
            }
            key::ZIP64 => {
                draft.size_mode = if option == 0 {
                    ZipSizeMode::AllowZip64
                } else {
                    ZipSizeMode::Classic
                };
                draft.chosen.size_mode = true;
            }
            key::RAR => {
                if let Some(version) = RarVersion::ALL.get(option) {
                    draft.rar = *version;
                    draft.chosen.rar = true;
                }
            }
            key::BLOCK => {
                if let Some(size) = blocks().get(option) {
                    draft.solid_block = *size;
                    draft.chosen.solid_block = true;
                }
            }
            key::DICTIONARY => {
                if let Some(size) = dictionaries().get(option) {
                    draft.dictionary = *size;
                    draft.chosen.dictionary = true;
                }
            }
            key::THREADS => {
                if let Some(count) = threads().get(option) {
                    draft.threads = *count;
                    draft.chosen.threads = true;
                }
            }
            key::PROCESSOR => {
                draft.x64 = option == 1;
                draft.chosen.x64 = true;
            }
            key::TAR => {
                if let Some(variant) = TarVariant::ALL.get(option) {
                    draft.tar = *variant;
                    draft.chosen.tar = true;
                }
            }
            key::PROTECT => match option {
                0 => {
                    draft.password = PasswordPolicy::None;
                    draft.hide_names = false;
                    self.typed = Typed::Nothing;
                    self.stored = None;
                    self.remember_password = false;
                }
                1 | 2 => {
                    if !draft.protected() {
                        draft.password = PasswordPolicy::Ask;
                    }
                    draft.hide_names = option == 2;
                }
                _ => {}
            },
            key::PARTS => {
                draft.parts = (option == 1).then_some(draft.parts.unwrap_or(parts::FIRST_SIZE));
                if option == 0 {
                    self.view.own_size = None;
                }
            }
            key::CUT => {
                if let Some(way) = parts::ways(draft).get(option) {
                    draft.cut = Some(*way);
                }
            }
            key::PART_SIZE => match parts::sizes(draft).get(option) {
                Some((size, _)) => {
                    draft.parts = Some(*size);
                    self.view.own_size = None;
                }
                None => {
                    let size = draft.parts.unwrap_or(parts::FIRST_SIZE);
                    self.view.own_size = Some((size_name(draft, size), None));
                }
            },
            key::RECOVERY => {
                if let Some(share) = RECOVERY.get(option) {
                    draft.recovery = Some(*share);
                    draft.chosen.recovery = true;
                }
            }
            key::SPARE => {
                if let Some(share) = SPARES.get(option) {
                    draft.spare = *share;
                }
            }
            key::SOURCES => match option {
                0 => draft.after.sources = SourceAction::Keep,
                1 => draft.after.sources = SourceAction::Trash,
                _ => {
                    if let Some(target) = self.move_target() {
                        self.draft.after.sources = target;
                    }
                }
            },
            _ => {}
        }
    }

    /// A button in a row: a way out of what the row says.
    fn press(&mut self, row: u16) {
        self.problem = None;
        let missing = match row {
            key::NO_PARTS => parts::split(&self.draft).err(),
            key::NO_RECOVERY => parts::recovery(&self.draft).err(),
            key::NO_SPARE => parts::spare(&self.draft).err(),
            _ => None,
        };
        if let Some(missing) = missing {
            match missing.instead {
                WayOut::Kind(kind) => {
                    self.choose_kind(kind);
                    if row == key::NO_PARTS {
                        self.draft.parts.get_or_insert(parts::FIRST_SIZE);
                    }
                }
                WayOut::Rar5 => self.draft.rar = RarVersion::Rar5,
                WayOut::Split => {
                    self.draft.parts.get_or_insert(parts::FIRST_SIZE);
                }
            }
            return;
        }
        match row {
            key::EMPTY => self.empty = true,
            key::LEFT_OUT => {
                self.view.show_files = true;
                self.view.list = Files::LeftOut;
                self.view.selected = None;
            }
            key::ONE_FILE => {
                if let ArchiveKind::Stream(stream) = self.draft.kind {
                    self.choose_kind(ArchiveKind::Tar(Some(stream)));
                }
            }
            key::NO_LEVEL => self.choose_kind(match self.draft.kind {
                ArchiveKind::Tar(_) => ArchiveKind::Tar(Some(StreamFormat::Zstd)),
                _ => ArchiveKind::Zip,
            }),
            key::RAR_WARNING => self.draft.rar = RarVersion::Rar5,
            key::NO_PASSWORD => {
                let kind = self.draft.kind;
                if kind == ArchiveKind::Rar {
                    self.draft.rar = RarVersion::Rar5;
                } else if kind.has_password()
                    || kind == ArchiveKind::SevenZipSfx
                    || self.draft.hide_names
                {
                    self.choose_kind(ArchiveKind::SevenZip);
                } else {
                    self.choose_kind(ArchiveKind::Zip);
                }
            }
            key::STORED => {
                self.stored = None;
                self.draft.password = PasswordPolicy::Ask;
            }
            key::NOT_EACH => {
                self.choose_kind(ArchiveKind::Zip);
                self.draft.each = true;
            }
            _ => {}
        }
    }
}
