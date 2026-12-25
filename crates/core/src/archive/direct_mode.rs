//! Whether Direct Mode may save each edit of an opened archive at once
//! (#102). Direct Mode runs the same verified save as Save after every
//! edit; it never changes the file in place. It is offered only where that
//! save is proven and costs about as much as the edit: never for a solid
//! archive, a volume set or a compressed TAR, where every save writes or
//! compresses again much more than the change.

use serde::Serialize;

use super::{ArchiveCapability, ArchiveSnapshot};

/// The format variants whose save over the opened file Direct Mode may
/// repeat after each edit. Another provider is added here only with tests
/// of Direct Mode for it.
const VERIFIED_FORMATS: &[&str] = &[
    "zip",
    "zip64",
    "rar",
    "7z",
    "tar-ustar",
    "tar-pax",
    "tar-gnu",
    "asar",
];

/// Whether Direct Mode is offered for an archive, and why not.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DirectMode {
    pub available: bool,
    /// Why Direct Mode is not offered, as a sentence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl DirectMode {
    const AVAILABLE: Self = Self {
        available: true,
        reason: None,
    };

    fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            available: false,
            reason: Some(sentence(reason.into())),
        }
    }
}

impl ArchiveSnapshot {
    /// Whether Direct Mode, which saves each edit over this archive's file
    /// at once, is offered for it. The desktop app and `afc info`
    /// both ask here, so they agree.
    pub fn direct_mode(&self) -> DirectMode {
        let capabilities = self.capabilities();
        let replace = ArchiveCapability::ReplaceArchive;
        if !capabilities.supports(replace) || !capabilities.supports(ArchiveCapability::SaveCopy) {
            let reason = capabilities
                .read_only_reason(replace)
                .map(str::to_owned)
                .or_else(|| self.session.disabled_reason(ArchiveCapability::SaveCopy))
                .or_else(|| self.session.disabled_reason(replace))
                .unwrap_or_else(|| "ArcForge does not save this archive over its own file.".into());
            return DirectMode::unavailable(reason);
        }
        let format = &capabilities.format;
        if !VERIFIED_FORMATS.contains(&format.id.as_str()) {
            return DirectMode::unavailable(format!(
                "Direct Mode is not yet verified for {} archives.",
                format.label
            ));
        }
        if self.session.volume_files().len() > 1
            || self.session.has_shared_inputs() && !self.session.saves_alone()
        {
            return DirectMode::unavailable(
                "The archive is a set of volumes, so each save would write all of them again.",
            );
        }
        if self
            .entries
            .iter()
            .any(|entry| self.session.solid_group(entry.id).is_some())
        {
            return DirectMode::unavailable(
                "The archive is solid, so each save would compress again every file stored after the changed one.",
            );
        }
        if let Some(reason) = self.session.direct_mode_blocker() {
            return DirectMode::unavailable(reason);
        }
        DirectMode::AVAILABLE
    }
}

/// `reason` with a capital letter and a full stop, as providers word some
/// reasons as clauses.
fn sentence(reason: String) -> String {
    let reason = reason.trim();
    let mut characters = reason.chars();
    let mut text: String = characters
        .next()
        .map(|first| first.to_uppercase().chain(characters).collect())
        .unwrap_or_default();
    if !text.ends_with(['.', '!', '?']) {
        text.push('.');
    }
    text
}
