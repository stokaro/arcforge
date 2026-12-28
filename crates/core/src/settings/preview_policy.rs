//! The macOS file for what the Quick Look extension shares with the app: one setting,
//! and the level the app last published for extensions (#1161). The desktop
//! never uses this file to grant access to paid features.

use std::path::Path;

use super::{Settings, SettingsError};
use crate::Level;

const LEVEL: &str = "level";

/// Read the host's current policy. An absent or unreadable file uses the
/// same defaults as the application.
#[cfg(target_os = "macos")]
pub fn not_archives() -> Vec<String> {
    path()
        .and_then(|path| Settings::load(&path).ok())
        .unwrap_or_default()
        .not_archives()
}

/// The level that the app had when it changed last.
#[cfg(target_os = "macos")]
pub(crate) fn level() -> Option<Level> {
    level_in(&Settings::load(&path()?).ok()?)
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn level_in(policy: &Settings) -> Option<Level> {
    serde_json::from_value(policy.values.get(LEVEL)?.clone()).ok()
}

/// Publish the current policy from the desktop settings worker. An
/// unbundled build or a process without group access has no shared file.
#[cfg(target_os = "macos")]
pub fn publish(source: &Path) -> Result<(), SettingsError> {
    let sells = crate::BuildVariant::CURRENT.sells_levels();
    let level = sells.then(crate::level::level);
    path().map_or(Ok(()), |path| project(source, level, &path))
}

#[cfg(target_os = "macos")]
fn path() -> Option<std::path::PathBuf> {
    use crate::BuildVariant;

    let group = match BuildVariant::CURRENT {
        BuildVariant::Full | BuildVariant::Free => "G663WAP3L2.com.stokaro.arcforge.preview",
        BuildVariant::AppStore => "G663WAP3L2.com.stokaro.arcforge.store-preview",
        BuildVariant::UnpackerFree => return None,
    };
    Some(
        arcforge_platform_fs::application_group_container(group)?
            .join("Library")
            .join("Application Support")
            .join("Preview Policy.json"),
    )
}

/// `level` is `None` in a variant whose level never changes.
pub(super) fn project(
    source: &Path,
    level: Option<Level>,
    destination: &Path,
) -> Result<(), SettingsError> {
    // Load the source under the destination lock. An older desktop worker
    // finishing after a newer one must publish the latest choice too.
    let _lock = super::lock(destination)
        .filter(super::Lock::held)
        .ok_or_else(|| SettingsError::Io("could not lock the Quick Look settings".into()))?;
    let saved = Settings::load(source)?;
    saved.check_writable()?;
    let mut policy = Settings::default();
    policy.set_not_archives(&saved.not_archives());
    if let Some(level) = level.and_then(|level| serde_json::to_value(level).ok()) {
        policy.values.insert(LEVEL.into(), level);
    }
    let mut current = Settings::load(destination)?;
    current.check_writable()?;
    current.values.remove(super::SCHEMA_VERSION);
    if current.values == policy.values {
        return Ok(());
    }
    policy.write(destination)
}
