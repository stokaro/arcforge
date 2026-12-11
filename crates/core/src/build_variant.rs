//! Which of the four variants of the desktop app this is, chosen when it is
//! compiled.
//!
//! `cargo xtask package --variant app-store` compiles the workspace with
//! `--cfg arcforge_variant="app-store"`; a build without that cfg is the full
//! one. docs/decisions/build-variants.md has the variants and why they are a
//! compiler cfg and not a Cargo feature.

use crate::archive::stream::StreamFormat;
use crate::archive::tar::TarVariant;
use crate::archive::{CreateFormat, UpdateMode};

#[cfg(all(arcforge_variant = "app-store", not(target_os = "macos")))]
compile_error!("the App Store variant exists only for macOS");
#[cfg(all(arcforge_variant = "free", not(target_os = "macos")))]
compile_error!("the free variant exists only for macOS");
// What this one leaves out is not implemented, so it would be the full app
// under another name.
#[cfg(arcforge_variant = "unpacker-free")]
compile_error!("the unpacker-free variant is https://github.com/stokaro/arcforge/issues/643");

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BuildVariant {
    /// Everything: local builds, Windows, Linux and the paid direct download
    /// for macOS.
    #[default]
    Full,
    /// The macOS build on GitHub.
    Free,
    /// The sandboxed Mac App Store application, paid.
    AppStore,
    /// ArcForge Unpacker Free, also in the Mac App Store.
    UnpackerFree,
}

/// A part of the desktop app that an edition can leave out. The window asks
/// [`BuildVariant::has`] where it makes a command, a menu or a page, and
/// the worker asks again before it writes. The core's own operations and
/// `arcforge-cli` have every feature in every build.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditionFeature {
    /// Creating RAR and 7z archives, and changing the ones that open.
    RarAndSevenZipWriting,
    /// A password, volumes or recovery data for a new archive.
    ProtectedArchives,
    /// Presets, filters, and what follows a finished archive or extraction.
    Automation,
    /// Renaming and moving entries inside an archive.
    Renaming,
    /// Taking over what an external editor saved to a file of the archive.
    EditorChanges,
    /// Update, Freshen and Synchronize. Adding files is in every edition.
    UpdateFromDisk,
}

impl EditionFeature {
    pub const ALL: [Self; 6] = [
        Self::RarAndSevenZipWriting,
        Self::ProtectedArchives,
        Self::Automation,
        Self::Renaming,
        Self::EditorChanges,
        Self::UpdateFromDisk,
    ];
}

impl BuildVariant {
    pub const ALL: [Self; 4] = [Self::Full, Self::Free, Self::AppStore, Self::UnpackerFree];

    pub const CURRENT: Self = if cfg!(arcforge_variant = "app-store") {
        Self::AppStore
    } else if cfg!(arcforge_variant = "free") {
        Self::Free
    } else if cfg!(arcforge_variant = "unpacker-free") {
        Self::UnpackerFree
    } else {
        Self::Full
    };

    /// The edition as a report names it, `None` for the full one. What an
    /// edition leaves out must not be taken for a bug.
    pub const fn edition(self) -> Option<&'static str> {
        match self {
            Self::Full => None,
            Self::Free => Some("Free"),
            Self::AppStore => Some("Mac App Store"),
            Self::UnpackerFree => Some("Unpacker Free"),
        }
    }

    /// Whether this edition has `feature`. Every edition names every
    /// feature, so a new one has to be assigned here.
    pub const fn has(self, feature: EditionFeature) -> bool {
        match self {
            Self::Full | Self::AppStore => true,
            // The unpacker leaves out every change to an archive. #643 adds
            // the features for that.
            Self::Free | Self::UnpackerFree => match feature {
                EditionFeature::RarAndSevenZipWriting
                | EditionFeature::ProtectedArchives
                | EditionFeature::Automation
                | EditionFeature::Renaming
                | EditionFeature::EditorChanges
                | EditionFeature::UpdateFromDisk => false,
            },
        }
    }

    /// Whether this edition creates archives in the format with this ID and
    /// saves changes to them, as far as the format can do either. The free
    /// edition has its formats listed here, so a new one is left out until
    /// it is added.
    pub fn writes(self, format: &str) -> bool {
        match self {
            Self::Full | Self::AppStore => true,
            Self::Free => {
                matches!(format, "zip" | "zip64")
                    || TarVariant::from_id(format).is_some()
                    || StreamFormat::ALL.iter().any(|stream| stream.id() == format)
            }
            Self::UnpackerFree => false,
        }
    }

    /// Whether New Archive offers this format.
    pub const fn creates(self, format: CreateFormat) -> bool {
        match format {
            CreateFormat::Zip | CreateFormat::Stream(_) | CreateFormat::Tar(_) => {
                !matches!(self, Self::UnpackerFree)
            }
            CreateFormat::Rar(_) | CreateFormat::SevenZip(_) => {
                self.has(EditionFeature::RarAndSevenZipWriting)
            }
        }
    }

    /// Whether files from disk can be taken in this way.
    pub const fn updates(self, mode: UpdateMode) -> bool {
        matches!(mode, UpdateMode::AddReplace) || self.has(EditionFeature::UpdateFromDisk)
    }
}

/// Packaging reads this text back from every macOS executable and refuses
/// one that was compiled as another variant (`xtask/src/variant.rs`).
#[used]
static MARKER: &str = match BuildVariant::CURRENT {
    BuildVariant::Full => "arcforge-build-variant=full;",
    BuildVariant::Free => "arcforge-build-variant=free;",
    BuildVariant::AppStore => "arcforge-build-variant=app-store;",
    BuildVariant::UnpackerFree => "arcforge-build-variant=unpacker-free;",
};

#[cfg(test)]
mod tests {
    use crate::archive::builtin_registry;
    use crate::archive::rar::RarWriteOptions;
    use crate::archive::sevenz::SevenZipWriteOptions;
    use crate::archive::tar::TarWriteOptions;

    use super::*;

    /// The owner's list (#784): ZIP and TAR, and everything else read-only.
    #[test]
    fn the_free_edition_writes_zip_and_tar_and_the_full_one_every_format() {
        let written = |variant: BuildVariant| -> Vec<String> {
            let mut formats: Vec<_> = builtin_registry()
                .descriptors()
                .flat_map(|provider| &provider.variants)
                .filter(|format| format.write && variant.writes(&format.id))
                .map(|format| format.id.clone())
                .collect();
            formats.sort();
            formats
        };
        let full = written(BuildVariant::Full);
        for format in ["7z", "rar", "tar-pax", "zip", "gzip"] {
            assert!(full.iter().any(|id| id == format), "{format}: {full:?}");
        }
        assert_eq!(full, written(BuildVariant::AppStore));
        let mut free = full;
        free.retain(|id| !matches!(id.as_str(), "7z" | "rar"));
        assert_eq!(free, written(BuildVariant::Free));
        assert!(written(BuildVariant::UnpackerFree).is_empty());
    }

    #[test]
    fn new_archives_of_the_free_edition_are_zip_and_tar() {
        let free = BuildVariant::Free;
        assert!(free.creates(CreateFormat::Zip));
        assert!(free.creates(CreateFormat::Tar(TarWriteOptions::default())));
        assert!(free.creates(CreateFormat::stream(StreamFormat::Gzip).unwrap()));
        for format in [
            CreateFormat::Rar(RarWriteOptions::default()),
            CreateFormat::SevenZip(SevenZipWriteOptions::default()),
        ] {
            assert!(!free.creates(format));
            assert!(BuildVariant::Full.creates(format));
            assert!(BuildVariant::AppStore.creates(format));
        }
        assert!(!free.has(EditionFeature::ProtectedArchives));
    }

    #[test]
    fn every_edition_adds_files_and_only_the_full_ones_update() {
        for variant in BuildVariant::ALL {
            let updates = variant.has(EditionFeature::UpdateFromDisk);
            for mode in UpdateMode::ALL {
                assert_eq!(
                    variant.updates(mode),
                    updates || mode == UpdateMode::AddReplace,
                    "{variant:?} {mode:?}"
                );
            }
        }
        for feature in EditionFeature::ALL {
            assert!(BuildVariant::Full.has(feature));
            assert!(BuildVariant::AppStore.has(feature));
        }
    }

    /// `cargo xtask test --variant app-store` runs this in that variant.
    #[test]
    fn the_marker_names_the_variant_that_was_compiled() {
        let name = if cfg!(arcforge_variant = "app-store") {
            "app-store"
        } else if cfg!(arcforge_variant = "free") {
            "free"
        } else {
            "full"
        };
        assert_eq!(MARKER, format!("arcforge-build-variant={name};"));
        assert_eq!(BuildVariant::CURRENT.edition().is_none(), name == "full");
    }
}
