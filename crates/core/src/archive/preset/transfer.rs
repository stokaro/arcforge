//! A file with presets, to give to another computer or another person.
//!
//! The file has the presets as the settings have them, with their names. It
//! thus has the paths in them and the programs with their arguments, and no
//! password. What belongs to this computer stays out: the IDs, the default
//! presets, and which programs the user approved.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Preset, PresetError};
use crate::settings::saved::{MAX_SAVED_ITEMS, MAX_SAVED_NAME_BYTES, Saved};

/// The largest file that is read: as much as the settings can hold.
pub const MAX_PRESET_FILE_BYTES: usize = 1024 * 1024;
/// The version of the file around the presets. Each preset has its own.
pub const PRESET_FILE_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct PresetFile {
    pub presets: Vec<NamedPreset>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NamedPreset {
    pub name: String,
    pub preset: Preset,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    presets: Vec<Item>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Item {
    name: String,
    preset: Value,
}

impl PresetFile {
    /// Read a preset file. All of its presets can be read, or none is
    /// returned. Reading one runs nothing and looks at no path in it.
    pub fn from_json(bytes: &[u8]) -> Result<Self, PresetError> {
        if bytes.len() > MAX_PRESET_FILE_BYTES {
            return Err(PresetError::TooLarge);
        }
        let invalid = |error: serde_json::Error| PresetError::invalid(error.to_string());
        let value: Value = serde_json::from_slice(bytes).map_err(invalid)?;
        // The version comes first: what a newer version adds must not be
        // reported as a mistake in the file.
        let version = value
            .get("version")
            .and_then(Value::as_u64)
            .filter(|version| *version > 0)
            .ok_or_else(|| PresetError::invalid("the file has no version number"))?;
        if version > u64::from(PRESET_FILE_VERSION) {
            return Err(PresetError::NewerVersion { version });
        }
        if value.get("presets").is_none() {
            return Err(PresetError::invalid(
                "the file has no presets. A preset file is made with an export",
            ));
        }
        let document = Document::deserialize(value).map_err(invalid)?;
        if document.presets.is_empty() {
            return Err(PresetError::invalid("the file has no presets"));
        }
        if document.presets.len() > MAX_SAVED_ITEMS {
            return Err(PresetError::invalid(format!(
                "a file has at most {MAX_SAVED_ITEMS} presets"
            )));
        }
        let presets = document
            .presets
            .into_iter()
            .enumerate()
            .map(|(index, Item { name, preset })| {
                let in_file = |reason: String| PresetError::InFile {
                    position: index + 1,
                    name: name.clone(),
                    reason,
                };
                if name.trim().is_empty() {
                    return Err(in_file("it has no name".into()));
                }
                if name.len() > MAX_SAVED_NAME_BYTES {
                    return Err(in_file(format!(
                        "its name is longer than {MAX_SAVED_NAME_BYTES} bytes"
                    )));
                }
                let preset = Preset::from_value(&preset).map_err(|error| match error {
                    PresetError::Invalid { reason } => in_file(reason),
                    other => in_file(other.to_string()),
                })?;
                Ok(NamedPreset { name, preset })
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { presets })
    }

    /// Read the file at `path`, at most as much as a preset file may have.
    pub fn read(path: &Path) -> Result<Self, PresetError> {
        let unreadable = |error: std::io::Error| PresetError::Unreadable {
            reason: error.to_string(),
        };
        let mut bytes = Vec::new();
        File::open(path)
            .map_err(unreadable)?
            .take(MAX_PRESET_FILE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(unreadable)?;
        Self::from_json(&bytes)
    }

    /// Write the `text` of an export to `path`. A file there is replaced
    /// once the new one is complete.
    pub fn write(path: &Path, text: &str) -> Result<(), PresetError> {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        crate::settings::replace_file(path, parent, text.as_bytes()).map_err(|error| {
            PresetError::Unwritable {
                reason: error.to_string(),
            }
        })
    }

    /// The file with `items`. A preset a newer ArcForge wrote goes into it
    /// as it is, so that one can read it back. A preset that is damaged is
    /// refused: what is wrong with it may be a password someone wrote
    /// there.
    pub fn export(items: &[&Saved<Preset>]) -> Result<String, PresetError> {
        let presets = items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let refused = |reason: &str| PresetError::InFile {
                    position: index + 1,
                    name: item.name.clone(),
                    reason: format!("{reason}. Nothing was exported"),
                };
                if let Some(field) = item.unknown_fields().next() {
                    return Err(refused(&format!(
                        "it has “{field}”, which this ArcForge does not know and cannot export"
                    )));
                }
                let preset = match &item.value {
                    Ok(preset) => preset.to_value(),
                    Err(reason) => item
                        .stored_value()
                        .filter(|stored| Preset::is_newer(stored))
                        .cloned()
                        .ok_or_else(|| refused(reason))?,
                };
                Ok(Item {
                    name: item.name.clone(),
                    preset,
                })
            })
            .collect::<Result<_, _>>()?;
        let mut text = serde_json::to_string_pretty(&Document {
            version: PRESET_FILE_VERSION,
            presets,
        })
        .expect("presets have only words, numbers and paths");
        text.push('\n');
        if text.len() > MAX_PRESET_FILE_BYTES {
            return Err(PresetError::TooLarge);
        }
        Ok(text)
    }
}
