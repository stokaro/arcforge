//! ArcForge's actions in Shortcuts on the Mac (#73): Create Archive,
//! Extract Archive and Test Archive.
//!
//! The App Intents extension is a small Swift program
//! (`swift/`) linked with this crate's static library. Swift declares the
//! actions, takes the files Shortcuts hands over and turns the outcome into
//! the action's result or a readable error. Everything else is here: the
//! request is checked, the preset is resolved with the user's settings, and
//! the shared core does the work, so an action behaves as the desktop and
//! the command line do. See docs/decisions/shortcuts.md.
//!
//! The extension can ask nobody anything. A choice that would need the
//! user (a password, an existing destination, a program a preset runs) is
//! refused with a typed error before anything is written.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[allow(unsafe_code)]
mod abi;
mod check;
mod create;
mod extract;
mod job;
mod watch;

#[cfg(test)]
mod tests;

pub use job::Job;
pub use watch::CancelWatch;

/// What an action asks for, as the Swift side sends it.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Create(CreateRequest),
    Extract(ExtractRequest),
    Test(TestRequest),
}

/// Create one archive in `folder` from `inputs`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CreateRequest {
    pub inputs: Vec<PathBuf>,
    /// The folder the archive goes into. It has to exist.
    pub folder: PathBuf,
    /// The archive's file name; ArcForge proposes one when it is `None`.
    #[serde(default, deserialize_with = "blank_is_none")]
    pub name: Option<String>,
    /// A format as a preset names it: `zip`, `7z`, `rar`, `tar`, `tar.gz`.
    /// `None` takes the preset's format, or the edition's default.
    #[serde(default, deserialize_with = "blank_is_none")]
    pub format: Option<String>,
    #[serde(default)]
    pub level: Option<u32>,
    /// The name of a saved create preset.
    #[serde(default, deserialize_with = "blank_is_none")]
    pub preset: Option<String>,
    #[serde(default)]
    pub if_exists: IfExists,
    /// The desktop's settings file, for presets and defaults. Without it
    /// the defaults apply and no preset can be named.
    #[serde(default)]
    pub settings: Option<PathBuf>,
}

/// Extract an archive into a new folder in `folder`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExtractRequest {
    pub archive: PathBuf,
    /// The folder the new folder goes into. It has to exist.
    pub folder: PathBuf,
    /// The new folder's name; ArcForge proposes one when it is `None`.
    #[serde(default, deserialize_with = "blank_is_none")]
    pub name: Option<String>,
    /// The name of a saved extract preset.
    #[serde(default, deserialize_with = "blank_is_none")]
    pub preset: Option<String>,
    #[serde(default)]
    pub if_exists: IfExists,
    /// Keep what was extracted when an item fails. By default a failed
    /// extraction leaves nothing.
    #[serde(default)]
    pub keep_partial: bool,
    #[serde(default)]
    pub settings: Option<PathBuf>,
}

/// An optional text that is empty or only spaces, as Shortcuts can pass a
/// parameter that was cleared or given an empty variable, means the same as
/// a parameter left empty.
fn blank_is_none<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Ok(Option::<String>::deserialize(deserializer)?.filter(|text| !text.trim().is_empty()))
}

/// Read every entry of an archive and check it.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TestRequest {
    pub archive: PathBuf,
}

/// What to do when the archive or folder to be made exists.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum IfExists {
    /// Stop before anything is written.
    #[default]
    Stop,
    /// Add a number to the new name: "Photos 2.zip".
    KeepBoth,
}

/// How a job ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Everything was done.
    Completed,
    /// Some was done and kept, and `missing` says what was not.
    Partial,
    /// Nothing was kept, and `error` says why.
    Failed,
    /// The job was canceled. Nothing was kept.
    Canceled,
}

/// Why a job did not complete: a stable code and a sentence for the user.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Failure {
    /// One of the C library's error names (`destination_exists`,
    /// `password_required` and the rest), or one of this crate's:
    /// `password_unavailable`, `preset`, `edition`.
    pub code: &'static str,
    pub message: String,
}

impl Failure {
    pub(crate) fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid_argument", message)
    }
}

impl From<arcforge_core::archive::ArchiveError> for Failure {
    fn from(error: arcforge_core::archive::ArchiveError) -> Self {
        if let arcforge_core::archive::ArchiveError::NeedsLevel { .. } = error {
            return Self::new("edition", sentence(&error.to_string()));
        }
        let error = arcforge_sdk::Error::from(error);
        Self::new(error.code().name(), sentence(error.message()))
    }
}

/// A message as the start of a sentence: the core's messages start in
/// lower case, for the command line's "afc: …".
pub(crate) fn sentence(text: &str) -> String {
    let mut characters = text.chars();
    let mut sentence = match characters.next() {
        Some(first) => first.to_uppercase().chain(characters).collect(),
        None => String::new(),
    };
    if !sentence.ends_with(['.', '?', '!']) {
        sentence.push('.');
    }
    sentence
}

/// What a test found.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TestResult {
    /// `verified`, `damaged`, `unverified` or `incomplete`.
    pub outcome: &'static str,
    pub verified: u64,
    pub damaged: u64,
    pub unverified: u64,
    pub not_tested: u64,
    /// The entries that did not pass, at most [`LISTED`] of them.
    pub problems: Vec<String>,
}

/// The most entry names a result lists; counts give the rest.
pub const LISTED: usize = 50;

/// The end of a job, as the Swift side reads it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Outcome {
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Failure>,
    /// One or two sentences for the user.
    pub message: String,
    /// What the job made: the archive and its other volumes, or the new
    /// folder. Empty unless the status is completed or partial.
    pub outputs: Vec<PathBuf>,
    /// The entries a partial extraction did not write, at most [`LISTED`].
    pub missing: Vec<String>,
    /// How many entries it did not write.
    pub missing_count: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub test: Option<TestResult>,
}

impl Outcome {
    pub(crate) fn completed(message: String, outputs: Vec<PathBuf>) -> Self {
        Self {
            status: Status::Completed,
            error: None,
            message,
            outputs,
            missing: Vec::new(),
            missing_count: 0,
            test: None,
        }
    }

    pub(crate) fn failed(failure: Failure) -> Self {
        let status = if failure.code == "canceled" {
            Status::Canceled
        } else {
            Status::Failed
        };
        Self {
            status,
            message: match status {
                Status::Canceled => "Canceled. Nothing was kept.".into(),
                _ => failure.message.clone(),
            },
            error: Some(failure),
            outputs: Vec::new(),
            missing: Vec::new(),
            missing_count: 0,
            test: None,
        }
    }
}

/// Do what `request` asks, to its end. A cancel through `job` stops the
/// work at the core's next check and removes what it wrote.
pub fn run(request: &Request, job: &Job) -> Outcome {
    // The extension runs in the App Sandbox with the files and folders the
    // shortcut passed, and not the folders they are in.
    arcforge_core::archive::assume_files_only();
    let outcome = match request {
        Request::Create(request) => create::run(request, job),
        Request::Extract(request) => extract::run(request, job),
        Request::Test(request) => check::run(request, job),
    };
    outcome.unwrap_or_else(Outcome::failed)
}

/// [`run`] for a request in JSON, with the outcome in JSON: the form the
/// C ABI passes.
pub fn run_json(request: &str, job: &Job) -> String {
    let outcome = match serde_json::from_str::<Request>(request) {
        Ok(request) => run(&request, job),
        Err(error) => Outcome::failed(Failure::new(
            "internal",
            format!("The action sent a request ArcForge does not understand: {error}."),
        )),
    };
    serde_json::to_string(&outcome).unwrap_or_else(|_| {
        // Paths come from file URLs and are UTF-8, so this does not happen.
        r#"{"status":"failed","error":{"code":"internal","message":"ArcForge could not report the result."},"message":"ArcForge could not report the result.","outputs":[],"missing":[],"missing_count":0}"#.into()
    })
}

/// A format Create Archive offers: the word the request uses and the name
/// Shortcuts shows.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct FormatChoice {
    pub value: String,
    pub title: String,
}

/// The edition of the app that the actions belong to.
pub(crate) fn edition() -> arcforge_core::Edition {
    arcforge_core::Edition::at(arcforge_core::level::of_the_app())
}

/// The formats Create Archive offers: every archive format this edition
/// writes, in the order of ArcForge's menus. A single compressed file, such
/// as a `.gz`, holds one file, not the items of a shortcut, so it is left
/// out.
pub fn formats() -> Vec<FormatChoice> {
    use arcforge_core::EditionFeature;
    use arcforge_core::archive::preset::PresetFormat;
    let edition = edition();
    PresetFormat::writable()
        .into_iter()
        .filter(|format| {
            !matches!(format, PresetFormat::Stream(_))
                && edition.has(EditionFeature::Creating)
                && edition.level.includes(format.level())
        })
        .map(|format| FormatChoice {
            value: format.name(),
            title: format.label(),
        })
        .collect()
}

/// [`formats`] as JSON, the form the C ABI passes.
pub fn formats_json() -> String {
    serde_json::to_string(&formats()).unwrap_or_else(|_| "[]".into())
}

/// The settings to resolve presets and defaults with. A preset needs the
/// file; without one the defaults apply.
pub(crate) fn settings(
    path: Option<&std::path::Path>,
    preset: Option<&str>,
) -> Result<arcforge_core::settings::Settings, Failure> {
    use arcforge_core::EditionFeature;
    use arcforge_core::settings::Settings;
    if preset.is_some() && !edition().has(EditionFeature::Automation) {
        return Err(Failure::new(
            "edition",
            "Presets are part of ArcForge Pro. Leave Preset empty, or choose the options in the action.",
        ));
    }
    match path {
        Some(path) => Settings::load(path).map_err(|error| {
            Failure::new(
                "preset",
                format!("ArcForge could not read its settings: {error}."),
            )
        }),
        None if preset.is_some() => Err(Failure::new(
            "preset",
            "ArcForge could not reach its settings, so it cannot use a preset.",
        )),
        None => Ok(Settings::default()),
    }
}

/// `name` as a name of a new file or folder in a chosen folder: one
/// component, not hidden, with no separator.
pub(crate) fn plain_name(name: &str, what: &str) -> Result<(), Failure> {
    let bad = name.is_empty()
        || name == "."
        || name == ".."
        || name.starts_with('.')
        || name.contains(['/', '\0', ':']);
    if bad {
        return Err(Failure::invalid(format!(
            "“{}” cannot be the name of the {what}: use a name without “/” or “:” that does not start with a dot.",
            arcforge_core::archive::escape_display(name)
        )));
    }
    Ok(())
}

/// The first of `name`, "stem 2.ext", "stem 3.ext" … that `taken` says
/// is free, or `None` when every one up to 1,000 is taken.
pub(crate) fn numbered(
    name: &std::ffi::OsStr,
    suffix_length: usize,
    taken: impl Fn(&std::ffi::OsStr) -> bool,
) -> Option<std::ffi::OsString> {
    if !taken(name) {
        return Some(name.to_owned());
    }
    let text = name.to_string_lossy();
    let split = text.len().saturating_sub(suffix_length);
    let (stem, suffix) = text.split_at(text.floor_char_boundary(split));
    (2..=1000)
        .map(|number| std::ffi::OsString::from(format!("{stem} {number}{suffix}")))
        .find(|candidate| !taken(candidate))
}
