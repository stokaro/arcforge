//! Presets (#48): the `preset` command, and the options of create and
//! extract that use one.
//!
//! The presets are in the settings file the desktop has, and the plan comes
//! from the resolver the desktop uses. A preset is used only when it is
//! named: the default ones are a proposal for the desktop's windows, and a
//! script must not change when one is chosen there.

use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::io::{self, IsTerminal, Write as _};
use std::path::{Path, PathBuf};

use arcforge_core::archive::credentials::{
    CredentialId, CredentialKey, RememberedPasswords, StoreError, system_store,
};
use arcforge_core::archive::post_action::{PostActionPlan, ProgramAction, SourceAction};
use arcforge_core::archive::preset::{
    CreatePreset, CreateRequest, ExtractPreset, ExtractRequest, Origin, PasswordPolicy, Preset,
    PresetError, PresetFile, PresetKind, PresetProblem, ResolvedCreate, ResolvedExtract,
    ResolvedValue, UsedPreset, resolve_create, resolve_extract,
};
use arcforge_core::archive::{ArchivePassword, escape_display};
use arcforge_core::settings::saved::{Saved, SavedError, SavedList};
use arcforge_core::settings::{self, NameInUse, Settings, SettingsError};
use serde_json::{Value, json};

use super::{Output, json_output, usage_error};

/// The preset options of create and extract.
#[derive(Default)]
pub(super) struct PresetArguments {
    name: Option<String>,
    file: Option<PathBuf>,
    allow_programs: bool,
}

impl PresetArguments {
    /// Whether `option` is one of them, and if it is, whether a value
    /// follows it.
    pub fn takes_value(option: &str) -> Option<bool> {
        match option {
            "--preset" | "--preset-file" => Some(true),
            "--allow-programs" => Some(false),
            _ => None,
        }
    }

    pub fn set(&mut self, option: &str, value: &OsStr) -> Result<(), String> {
        if option != "--allow-programs" && value.is_empty() {
            return Err(format!("{option} requires a value"));
        }
        match option {
            "--preset" => {
                self.name = Some(
                    value
                        .to_str()
                        .ok_or("--preset requires a UTF-8 name")?
                        .to_owned(),
                );
            }
            "--preset-file" => self.file = Some(value.into()),
            "--allow-programs" => self.allow_programs = true,
            _ => unreachable!("a preset option"),
        }
        Ok(())
    }

    /// Whether one of the options was given.
    pub fn is_used(&self) -> bool {
        self.name.is_some() || self.file.is_some() || self.allow_programs
    }

    /// Read the preset and the user's settings.
    pub fn load(self) -> Result<Loaded, String> {
        let (settings, _) = load_settings()?;
        let (name, preset, approved) = match (&self.file, &self.name) {
            (None, None) => return Err("--allow-programs is for the programs of a --preset".into()),
            (None, Some(name)) => {
                let presets = settings.presets();
                let saved = find(&presets, name)?;
                let preset = readable(saved)?.clone();
                let approved = settings.preset_programs_approved(saved);
                (saved.name.clone(), preset, approved)
            }
            (Some(file), name) => {
                let named = from_file(file, name.as_deref())?;
                (named.0, named.1, false)
            }
        };
        Ok(Loaded {
            name,
            preset,
            programs_approved: approved || self.allow_programs,
            settings,
        })
    }
}

/// The preset of `file`, or the one with `name` when it has several.
fn from_file(file: &Path, name: Option<&str>) -> Result<(String, Preset), String> {
    let shown = escape_display(&file.to_string_lossy());
    let read = PresetFile::read(file).map_err(|error| format!("{shown}: {error}"))?;
    let mut presets = read.presets;
    let found = match name {
        Some(name) => presets
            .iter()
            .position(|preset| preset.name == name)
            .ok_or_else(|| format!("{shown} has no preset named “{name}”"))?,
        None if presets.len() == 1 => 0,
        None => {
            return Err(format!(
                "{shown} has {} presets; name one with --preset",
                presets.len()
            ));
        }
    };
    let preset = presets.swap_remove(found);
    Ok((preset.name, preset.preset))
}

/// The settings of the desktop, and where they are.
fn load_settings() -> Result<(Settings, PathBuf), String> {
    let path = settings_path()?;
    let settings = Settings::load(&path).map_err(|error| error.to_string())?;
    Ok((settings, path))
}

fn settings_path() -> Result<PathBuf, String> {
    settings::location(
        dirs::config_dir(),
        std::env::var_os(settings::PORTABLE_HOME).as_deref(),
    )?
    .ok_or_else(|| {
        format!(
            "this user has no folder for settings; name one with {}",
            settings::PORTABLE_HOME
        )
    })
}

fn find<'a>(presets: &'a SavedList<Preset>, name: &str) -> Result<&'a Saved<Preset>, String> {
    presets
        .named(name)
        .ok_or_else(|| format!("there is no preset named “{name}”; see preset list"))
}

fn readable(saved: &Saved<Preset>) -> Result<&Preset, String> {
    saved
        .value
        .as_ref()
        .map_err(|reason| format!("the preset “{}” cannot be used: {reason}", saved.name))
}

/// A preset with the settings it is resolved with.
pub(super) struct Loaded {
    name: String,
    preset: Preset,
    programs_approved: bool,
    settings: Settings,
}

impl Loaded {
    fn wrong_kind(&self) -> String {
        format!(
            "“{}” is a preset for {}",
            self.name,
            self.preset.kind().purpose()
        )
    }

    /// Resolve a create. `request` comes without its preset.
    pub fn create(
        &self,
        request: CreateRequest<'_>,
        dry_run: bool,
    ) -> Result<(ResolvedCreate, Plan), String> {
        let Preset::Create(values) = &self.preset else {
            return Err(self.wrong_kind());
        };
        let resolved = resolve_create(
            &CreateRequest {
                preset: Some(self.used::<CreatePreset>(values)),
                ..request
            },
            &self.settings,
        );
        let problems = resolved.problems(store_kind(&resolved.password));
        self.check(
            &problems,
            &resolved.after,
            &resolved.unapproved_programs,
            dry_run,
        )?;
        let plan = Plan {
            json: resolved.to_json(),
            text: self.plan_text(&resolved.values, &resolved.unapproved_programs),
            stored: stored(&resolved.password),
        };
        Ok((resolved, plan))
    }

    /// Resolve an extraction. `request` comes without its preset.
    pub fn extract(
        &self,
        request: ExtractRequest<'_>,
        dry_run: bool,
    ) -> Result<(ResolvedExtract, Plan), String> {
        let Preset::Extract(values) = &self.preset else {
            return Err(self.wrong_kind());
        };
        let resolved = resolve_extract(
            &ExtractRequest {
                preset: Some(self.used::<ExtractPreset>(values)),
                ..request
            },
            &self.settings,
        );
        let problems = resolved.problems(store_kind(&resolved.password));
        self.check(
            &problems,
            &resolved.after,
            &resolved.unapproved_programs,
            dry_run,
        )?;
        let plan = Plan {
            json: resolved.to_json(),
            text: self.plan_text(&resolved.values, &resolved.unapproved_programs),
            stored: stored(&resolved.password),
        };
        Ok((resolved, plan))
    }

    fn used<'a, T>(&'a self, values: &'a T) -> UsedPreset<'a, T> {
        UsedPreset {
            name: &self.name,
            values,
            programs_approved: self.programs_approved,
        }
    }

    /// Stop before any work when the plan cannot run. A dry run shows
    /// programs that wait for the user's word instead of refusing them.
    fn check(
        &self,
        problems: &[PresetProblem],
        after: &PostActionPlan,
        unapproved: &[ProgramAction],
        dry_run: bool,
    ) -> Result<(), String> {
        if !problems.is_empty() {
            let problems: Vec<_> = problems.iter().map(ToString::to_string).collect();
            return Err(format!(
                "the preset “{}” cannot be used as it is. {}",
                self.name,
                problems.join(". ")
            ));
        }
        if dry_run {
            return Ok(());
        }
        if !unapproved.is_empty() {
            return Err(format!(
                "the preset “{}” runs {}, which nobody approved on this computer. Nothing was done. Look at the whole plan with --dry-run, then add --allow-programs or approve the preset in ArcForge",
                self.name,
                program_names(unapproved)
            ));
        }
        if !after.is_empty() {
            return Err(format!(
                "the preset “{}” has actions for afterward, which the command line cannot run yet",
                self.name
            ));
        }
        Ok(())
    }

    fn plan_text(&self, values: &[ResolvedValue], unapproved: &[ProgramAction]) -> String {
        let mut text = format!("Preset: {}\n", escape_display(&self.name));
        for value in values {
            let _ = writeln!(
                text,
                "  {}: {} ({})",
                value.setting.label(),
                escape_display(&value.text),
                match value.from {
                    Origin::Option => "option",
                    Origin::Preset => "preset",
                    Origin::Settings => "your settings",
                    Origin::Default => "default",
                }
            );
        }
        if !unapproved.is_empty() {
            let _ = writeln!(
                text,
                "  Not approved on this computer, and not run without --allow-programs: {}",
                escape_display(&program_names(unapproved))
            );
        }
        text
    }
}

fn program_names(programs: &[ProgramAction]) -> String {
    programs
        .iter()
        .map(|action| format!("“{}”", action.program.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The store is asked for only when the preset has a password in it.
fn store_kind(password: &PasswordPolicy) -> Option<arcforge_core::archive::credentials::StoreKind> {
    stored(password)
        .and_then(|_| system_store())
        .map(|store| store.kind())
}

fn stored(password: &PasswordPolicy) -> Option<CredentialId> {
    match password {
        PasswordPolicy::Stored(id) => Some(id.clone()),
        PasswordPolicy::None | PasswordPolicy::Ask => None,
    }
}

/// What a preset and everything else gave, to show and to report.
pub(super) struct Plan {
    json: Value,
    text: String,
    /// The password of the plan, when it is in the credential store.
    pub stored: Option<CredentialId>,
}

impl Plan {
    /// The lines for the text of a dry run.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Put the plan into the `data` of a JSON document.
    pub fn add_to(plan: Option<&Self>, document: &mut Value) {
        if let Some(plan) = plan {
            document["data"]["preset"] = plan.json.clone();
        }
    }

    /// Show the plan before the work starts to a person who can stop it.
    pub fn show(&self) {
        let mut stderr = io::stderr().lock();
        if stderr.is_terminal() {
            let _ = stderr.write_all(self.text.as_bytes());
        }
    }
}

/// The password a preset has in `store`, or a sentence that says why there
/// is none to use.
pub(super) fn find_password(
    store: Option<&RememberedPasswords>,
    id: &CredentialId,
) -> Result<ArchivePassword, String> {
    let Some(store) = store else {
        return Err("This system has no credential store for the password of the preset.".into());
    };
    match store.find(&CredentialKey::for_preset(id)) {
        Ok(Some(password)) => Ok(password),
        Ok(None) => Err(format!(
            "The password of the preset is not in {}.",
            store.kind().name()
        )),
        Err(StoreError::Locked) => Err(format!(
            "{} is locked, so the password of the preset cannot be read.",
            store.kind().title()
        )),
        Err(error) => Err(format!(
            "The password of the preset cannot be read: {error}."
        )),
    }
}

/// [`find_password`] in the system's store, with the reason on standard
/// error.
pub(super) fn system_password(id: &CredentialId) -> Option<ArchivePassword> {
    match find_password(system_store().as_ref(), id) {
        Ok(password) => Some(password),
        Err(reason) => {
            let _ = writeln!(
                io::stderr().lock(),
                "arcforge-cli: {}",
                escape_display(&reason)
            );
            None
        }
    }
}

/// Why a `preset` command did nothing.
enum Failure {
    /// The arguments are wrong.
    Usage(String),
    /// Nothing was changed.
    Refused(String),
}

impl From<SettingsError> for Failure {
    fn from(error: SettingsError) -> Self {
        Self::Refused(error.to_string())
    }
}

impl From<SavedError> for Failure {
    fn from(error: SavedError) -> Self {
        Self::Refused(error.to_string())
    }
}

impl From<PresetError> for Failure {
    fn from(error: PresetError) -> Self {
        Self::Refused(error.to_string())
    }
}

/// The arguments of a `preset` command.
#[derive(Default)]
struct Arguments {
    names: Vec<String>,
    output: Option<PathBuf>,
    json: bool,
    keep_names: bool,
    clear: bool,
}

impl Arguments {
    fn parse(action: &str, args: &[OsString]) -> Result<Self, String> {
        let mut parsed = Self::default();
        let mut args = args.iter();
        let mut positional = false;
        while let Some(argument) = args.next() {
            let text = argument
                .to_str()
                .ok_or("a preset name must be valid UTF-8")?;
            match text {
                _ if positional || !text.starts_with('-') => parsed.names.push(text.to_owned()),
                "--" => positional = true,
                "--json" => parsed.json = true,
                "--keep-names" if action == "import" => parsed.keep_names = true,
                "--clear" if action == "default" => parsed.clear = true,
                "--output" if action == "export" => {
                    let path = args
                        .next()
                        .filter(|path| !path.is_empty())
                        .ok_or("--output requires a path")?;
                    parsed.output = Some(path.into());
                }
                _ => {
                    return Err(format!(
                        "unrecognized argument {text:?} of preset {action}; use -- before a name that starts with -"
                    ));
                }
            }
        }
        Ok(parsed)
    }
}

const ACTIONS: &str =
    "preset needs one of list, show, import, export, rename, duplicate, remove and default";

/// `preset ACTION …`.
pub(super) fn run(args: &[OsString]) -> Output {
    let Some(action) = args.first().and_then(|action| action.to_str()) else {
        return usage_error(ACTIONS);
    };
    // The import file may have any name, and the rest are names of presets.
    let (file, rest) = match (action, &args[1..]) {
        ("import", rest) => {
            let at = rest
                .iter()
                .position(|argument| !argument.as_encoded_bytes().starts_with(b"-"));
            match at {
                Some(at) => {
                    let mut rest = rest.to_vec();
                    (Some(PathBuf::from(rest.remove(at))), rest)
                }
                None => (None, rest.to_vec()),
            }
        }
        (_, rest) => (None, rest.to_vec()),
    };
    let arguments = match Arguments::parse(action, &rest) {
        Ok(arguments) => arguments,
        Err(error) => return usage_error(&error),
    };
    let json = arguments.json;
    let result = match (action, arguments.names.as_slice()) {
        ("list", []) => list(json),
        ("show", [name]) => show(name, json),
        ("import", []) if file.is_some() => {
            import(&file.unwrap_or_default(), arguments.keep_names, json)
        }
        ("export", names) => export(names, arguments.output.as_deref(), json),
        ("rename", [from, to]) => rename(from, to, json),
        ("duplicate", [name]) => duplicate(name, None, json),
        ("duplicate", [name, copy]) => duplicate(name, Some(copy), json),
        ("remove", [_, ..]) => remove(&arguments.names, json),
        ("default", names) => default(names, arguments.clear, json),
        ("list", _) => Err(Failure::Usage("preset list takes no name".into())),
        ("show", _) => Err(Failure::Usage("preset show needs one NAME".into())),
        ("import", _) => Err(Failure::Usage("preset import needs one FILE".into())),
        ("rename", _) => Err(Failure::Usage(
            "preset rename needs a NAME and its NEW-NAME".into(),
        )),
        ("duplicate", _) => Err(Failure::Usage(
            "preset duplicate needs a NAME and at most one NEW-NAME".into(),
        )),
        ("remove", _) => Err(Failure::Usage("preset remove needs a NAME".into())),
        _ => Err(Failure::Usage(ACTIONS.into())),
    };
    match result {
        Ok(output) => output,
        Err(Failure::Usage(message)) => usage_error(&message),
        Err(Failure::Refused(message)) => Output {
            code: 4,
            text: if json {
                format!(
                    "{}\n",
                    json!({"kind": "error", "data": {
                        "exit_code": 4,
                        "error": {"kind": "preset", "message": message},
                    }})
                )
            } else {
                format!("arcforge-cli: {}\n", escape_display(&message))
            },
        },
    }
}

fn refused(message: String) -> Failure {
    Failure::Refused(message)
}

/// Change the settings file, or nothing when `change` fails.
fn change<T>(change: impl FnOnce(&mut Settings) -> Result<T, Failure>) -> Result<T, Failure> {
    settings::try_update(&settings_path().map_err(refused)?, change)
}

/// One preset for JSON. A value this version cannot read is not repeated:
/// it may hold anything.
fn item_json(settings: &Settings, saved: &Saved<Preset>) -> Value {
    let preset = saved.value.as_ref();
    let kind = preset.ok().map(Preset::kind);
    json!({
        "id": saved.id,
        "name": saved.name,
        "kind": kind,
        "default": is_default(settings, saved),
        "programs_approved": settings.preset_programs_approved(saved),
        "preset": preset.ok().map(Preset::to_value),
        "problem": preset.err(),
    })
}

fn is_default(settings: &Settings, saved: &Saved<Preset>) -> bool {
    PresetKind::ALL.into_iter().any(|kind| {
        settings
            .default_preset(kind)
            .is_some_and(|default| default.id == saved.id)
    })
}

fn text(text: String) -> Output {
    Output { code: 0, text }
}

fn list(json: bool) -> Result<Output, Failure> {
    let (settings, _) = load_settings().map_err(refused)?;
    let presets = settings.presets();
    if json {
        let items: Vec<_> = presets
            .items()
            .iter()
            .map(|saved| item_json(&settings, saved))
            .collect();
        return Ok(json_output(&json!({"kind": "presets", "data": items})));
    }
    if presets.items().is_empty() {
        return Ok(text("There are no presets.\n".into()));
    }
    let mut lines = String::new();
    for saved in presets.items() {
        let mut notes = Vec::new();
        match &saved.value {
            Ok(preset) => {
                notes.push(format!("for {}", preset.kind().purpose()));
                if is_default(&settings, saved) {
                    notes.push("default".into());
                }
                if !settings.preset_programs_approved(saved) {
                    notes.push("its programs are not approved".into());
                }
            }
            Err(reason) => notes.push(format!("cannot be used: {reason}")),
        }
        let _ = writeln!(
            lines,
            "{}: {}",
            escape_display(&saved.name),
            escape_display(&notes.join(", "))
        );
    }
    Ok(text(lines))
}

fn show(name: &str, json: bool) -> Result<Output, Failure> {
    let (settings, _) = load_settings().map_err(refused)?;
    let presets = settings.presets();
    let saved = find(&presets, name).map_err(refused)?;
    if json {
        return Ok(json_output(
            &json!({"kind": "preset", "data": item_json(&settings, saved)}),
        ));
    }
    let preset = readable(saved).map_err(refused)?;
    let mut lines = format!(
        "{}: for {}{}\n",
        escape_display(&saved.name),
        preset.kind().purpose(),
        if is_default(&settings, saved) {
            ", default"
        } else {
            ""
        }
    );
    for value in preset.summary() {
        let _ = writeln!(
            lines,
            "  {}: {}",
            value.setting.label(),
            escape_display(&value.text)
        );
    }
    if !settings.preset_programs_approved(saved) {
        lines.push_str("Its programs are not approved on this computer.\n");
    }
    lines.push_str("Everything else comes from your settings or from ArcForge.\n");
    Ok(text(lines))
}

fn import(file: &Path, keep_names: bool, json: bool) -> Result<Output, Failure> {
    let read = PresetFile::read(file)?;
    let in_use = if keep_names {
        NameInUse::Refuse
    } else {
        NameInUse::Number
    };
    let imported = change(|settings| Ok(settings.import_presets(&read, in_use)?))?;
    if json {
        let items: Vec<_> = imported
            .iter()
            .zip(&read.presets)
            .map(|(item, named)| {
                json!({
                    "id": item.id,
                    "name": item.name,
                    "original_name": item.original,
                    "attention": attention(&named.preset),
                })
            })
            .collect();
        return Ok(json_output(
            &json!({"kind": "preset-import", "data": {"imported": items}}),
        ));
    }
    let mut lines = String::new();
    for (item, named) in imported.iter().zip(&read.presets) {
        let _ = if item.name == item.original.trim() {
            writeln!(lines, "Imported “{}”.", escape_display(&item.name))
        } else {
            writeln!(
                lines,
                "Imported “{}” as “{}”, because the name was in use.",
                escape_display(&item.original),
                escape_display(&item.name)
            )
        };
        for line in attention(&named.preset) {
            let _ = writeln!(lines, "  {}", escape_display(&line));
        }
    }
    Ok(text(lines))
}

/// What a person should know about a preset somebody else made.
fn attention(preset: &Preset) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(after) = preset.after() {
        if !after.programs.is_empty() {
            lines.push(format!(
                "It runs {}. ArcForge runs no program of this preset before you approve it.",
                program_names(&after.programs)
            ));
        }
        match &after.sources {
            SourceAction::Keep => {}
            SourceAction::Trash => {
                lines.push("It moves the sources to the Trash or the Recycle Bin.".into());
            }
            SourceAction::Move { folder } => lines.push(format!(
                "It moves the sources to “{}”.",
                folder.to_string_lossy()
            )),
        }
    }
    if let Preset::Extract(extract) = preset
        && extract.leave_out_download_mark == Some(true)
    {
        lines.push(
            "It leaves out the mark of downloaded files, so the system does not check what is extracted."
                .into(),
        );
    }
    lines
}

fn export(names: &[String], output: Option<&Path>, json: bool) -> Result<Output, Failure> {
    if json {
        return Err(Failure::Usage(
            "preset export writes JSON already and takes no --json".into(),
        ));
    }
    let (settings, _) = load_settings().map_err(refused)?;
    let presets = settings.presets();
    let items = if names.is_empty() {
        presets.items().iter().collect()
    } else {
        names
            .iter()
            .map(|name| find(&presets, name))
            .collect::<Result<Vec<_>, _>>()
            .map_err(refused)?
    };
    if items.is_empty() {
        return Err(refused("there are no presets to export".into()));
    }
    let file = PresetFile::export(&items)?;
    let Some(output) = output else {
        return Ok(text(file));
    };
    let shown = escape_display(&output.to_string_lossy());
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)
        .and_then(|mut target| target.write_all(file.as_bytes()))
        .map_err(|error| refused(format!("{shown} could not be written: {error}")))?;
    let mut lines = format!(
        "Exported {} {} to {shown}.\n",
        items.len(),
        if items.len() == 1 {
            "preset"
        } else {
            "presets"
        }
    );
    if items.iter().any(|item| names_paths(item)) {
        lines.push_str(
            "The file has the folders and the programs with their arguments in it. Look at it before you give it away.\n",
        );
    }
    Ok(text(lines))
}

/// Whether the exported preset says something about this computer.
fn names_paths(saved: &Saved<Preset>) -> bool {
    use arcforge_core::archive::preset::DestinationPolicy;
    let Ok(preset) = &saved.value else {
        return true;
    };
    let destination = match preset {
        Preset::Create(preset) => &preset.destination,
        Preset::Extract(preset) => &preset.destination,
    };
    matches!(destination, Some(DestinationPolicy::Folder(_)))
        || preset.after().is_some_and(|after| {
            !after.programs.is_empty() || matches!(after.sources, SourceAction::Move { .. })
        })
}

/// The ID of the preset with `name`.
fn id(settings: &Settings, name: &str) -> Result<String, Failure> {
    find(&settings.presets(), name)
        .map(|saved| saved.id.clone())
        .map_err(refused)
}

/// The changed preset, for a script, or a sentence.
fn changed(json: bool, id: &str, name: &str, sentence: String) -> Output {
    if json {
        json_output(&json!({"kind": "preset-change", "data": {"id": id, "name": name}}))
    } else {
        text(sentence)
    }
}

fn rename(from: &str, to: &str, json: bool) -> Result<Output, Failure> {
    let (id, name) = change(|settings| {
        let id = id(settings, from)?;
        let mut presets = settings.presets();
        presets.rename(&id, to)?;
        settings.set_presets(&presets);
        let name = presets.get(&id).map(|saved| saved.name.clone());
        Ok((id, name.unwrap_or_default()))
    })?;
    let sentence = format!(
        "Renamed “{}” to “{}”.\n",
        escape_display(from),
        escape_display(&name)
    );
    Ok(changed(json, &id, &name, sentence))
}

fn duplicate(name: &str, copy: Option<&String>, json: bool) -> Result<Output, Failure> {
    let (id, new) = change(|settings| {
        let id = id(settings, name)?;
        let new = settings.duplicate_preset(&id)?;
        let mut presets = settings.presets();
        if let Some(copy) = copy {
            presets.rename(&new, copy)?;
            settings.set_presets(&presets);
        }
        let name = presets.get(&new).map(|saved| saved.name.clone());
        Ok((new, name.unwrap_or_default()))
    })?;
    let sentence = format!(
        "Copied “{}” to “{}”.\n",
        escape_display(name),
        escape_display(&new)
    );
    Ok(changed(json, &id, &new, sentence))
}

fn remove(names: &[String], json: bool) -> Result<Output, Failure> {
    let credentials = change(|settings| {
        names
            .iter()
            .map(|name| {
                let id = id(settings, name)?;
                Ok(settings.remove_preset(&id)?)
            })
            .collect::<Result<Vec<_>, Failure>>()
    })?;
    // The presets are gone already. A password that stays in the store does
    // no harm and is named, so that the user can remove it there.
    let mut kept = None;
    for credential in credentials.into_iter().flatten() {
        let Some(store) = system_store() else {
            continue;
        };
        if let Err(error) = store.forget(&CredentialKey::for_preset(&credential)) {
            kept = Some(format!(
                "The password of a removed preset is still in {}: {error}",
                store.kind().name()
            ));
        }
    }
    if json {
        return Ok(json_output(&json!({
            "kind": "preset-remove",
            "data": {"removed": names, "warning": kept},
        })));
    }
    let mut lines = String::new();
    for name in names {
        let _ = writeln!(lines, "Removed “{}”.", escape_display(name));
    }
    if let Some(kept) = kept {
        let _ = writeln!(lines, "{}", escape_display(&kept));
    }
    Ok(text(lines))
}

fn default(names: &[String], clear: bool, json: bool) -> Result<Output, Failure> {
    match (names, clear) {
        ([], false) => {}
        ([name], false) => {
            change(|settings| {
                let presets = settings.presets();
                let saved = find(&presets, name).map_err(refused)?;
                readable(saved).map_err(refused)?;
                settings.set_default_preset(&saved.id)?;
                Ok(())
            })?;
        }
        ([kind], true) => {
            let kind = PresetKind::ALL
                .into_iter()
                .find(|known| known.name() == kind)
                .ok_or_else(|| {
                    Failure::Usage("preset default --clear needs create or extract".into())
                })?;
            change(|settings| {
                settings.clear_default_preset(kind);
                Ok(())
            })?;
        }
        _ => {
            return Err(Failure::Usage(
                "preset default takes one NAME, or --clear with create or extract".into(),
            ));
        }
    }
    let (settings, _) = load_settings().map_err(refused)?;
    let name = |kind| settings.default_preset(kind).map(|saved| saved.name);
    if json {
        return Ok(json_output(&json!({
            "kind": "preset-defaults",
            "data": {
                "create": name(PresetKind::Create),
                "extract": name(PresetKind::Extract),
            },
        })));
    }
    let mut lines = String::new();
    for kind in PresetKind::ALL {
        let _ = writeln!(
            lines,
            "For {}: {}",
            kind.purpose(),
            name(kind).map_or_else(
                || "no default preset".into(),
                |name| format!("“{}”", escape_display(&name))
            )
        );
    }
    lines.push_str("The desktop offers the default first. The command line uses a preset only with --preset.\n");
    Ok(text(lines))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use arcforge_core::archive::credentials::{MemoryState, MemoryStore, StoreKind};

    use super::*;

    #[test]
    fn a_password_of_a_preset_is_found_or_its_absence_is_a_sentence() {
        let id = CredentialId::new().unwrap();
        let store = Arc::new(MemoryStore::new(StoreKind::SecretService));
        let remembered = RememberedPasswords::new(store.clone());
        let reason = |store: Option<&RememberedPasswords>| {
            find_password(store, &id)
                .map(|_| ())
                .expect_err("there is no password")
        };
        assert!(reason(None).contains("no credential store"));
        assert!(reason(Some(&remembered)).contains("not in the keyring"));
        let password = ArchivePassword::from_utf8(b"swordfish".to_vec()).unwrap();
        remembered
            .remember(&CredentialKey::for_preset(&id), &password)
            .unwrap();
        assert!(
            find_password(Some(&remembered), &id)
                .unwrap()
                .matches(b"swordfish")
        );
        store.set_state(MemoryState::Locked);
        let locked = reason(Some(&remembered));
        assert!(locked.contains("is locked"), "{locked}");
        assert!(!locked.contains("swordfish"));
    }
}
