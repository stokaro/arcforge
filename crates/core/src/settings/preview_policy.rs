//! The macOS file for the one setting shared with the Quick Look extension.

use std::path::Path;

use super::{Settings, SettingsError};

/// Read the host's current policy. An absent or unreadable file uses the
/// same defaults as the application.
#[cfg(target_os = "macos")]
pub fn not_archives() -> Vec<String> {
    path()
        .and_then(|path| Settings::load(&path).ok())
        .unwrap_or_default()
        .not_archives()
}

/// Publish the current policy from the desktop settings worker. An
/// unbundled build or a process without group access has no shared file.
#[cfg(target_os = "macos")]
pub fn publish(source: &Path) -> Result<(), SettingsError> {
    path().map_or(Ok(()), |path| project(source, &path))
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

pub(super) fn project(source: &Path, destination: &Path) -> Result<(), SettingsError> {
    // Load the source under the destination lock. An older desktop worker
    // finishing after a newer one must publish the latest choice too.
    let _lock = super::lock(destination)
        .filter(super::Lock::held)
        .ok_or_else(|| SettingsError::Io("could not lock the Quick Look settings".into()))?;
    let saved = Settings::load(source)?;
    saved.check_writable()?;
    let mut policy = Settings::default();
    policy.set_not_archives(&saved.not_archives());
    let mut current = Settings::load(destination)?;
    current.check_writable()?;
    current.values.remove(super::SCHEMA_VERSION);
    if current.values == policy.values {
        return Ok(());
    }
    policy.write(destination)
}
