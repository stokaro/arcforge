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
#[cfg(all(arcforge_variant = "unpacker-free", not(target_os = "macos")))]
compile_error!("the unpacker-free variant exists only for macOS");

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
    /// ArcForge Unpacker Free, also in the Mac App Store: it opens ZIP and
    /// `.tar.gz` archives without a password and writes none.
    UnpackerFree,
}

/// A part of the desktop app that an edition can leave out. The window asks
/// [`BuildVariant::has`] where it makes a command, a menu or a page, and
/// the worker asks again before it writes. The core's own operations and
/// `afc` have every feature in every build but the unpacker.
///
/// The unpacker has none of these, and its executable must not hold their
/// code. The libraries of the formats it lacks are not among its
/// dependencies at all. For the rest, the core and the window ask
/// [`BuildVariant::CURRENT`] at the entry of the operation: the answer is a
/// constant, so the compiler drops what follows. `cargo xtask package`
/// reads the finished executables to check it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditionFeature {
    /// Writing RAR, 7z, CAB and WIM archives.
    RarSevenZipCabAndWimWriting,
    /// Writing a new archive by converting an existing one.
    Conversion,
    /// A password, volumes or recovery data for a new archive.
    ProtectedArchives,
    /// Presets, filters, and what follows a finished archive or extraction.
    Automation,
    /// Renaming and moving entries inside an archive.
    Renaming,
    /// Taking over what an external editor saved to a file of the archive.
    EditorChanges,
    /// Update, Freshen and Synchronize. Adding files is in every edition
    /// that changes archives.
    UpdateFromDisk,
    /// New files that hold an archive or a part of one: creating, joining
    /// and splitting, converting, and repair from recovery data.
    Creating,
    /// Any change to an open archive, and to its own file.
    Editing,
    /// Every format ArcForge reads, not only ZIP and `.tar.gz`.
    EveryFormat,
    /// Archives with a password, and the passwords kept for them.
    Passwords,
}

impl EditionFeature {
    pub const ALL: [Self; 11] = [
        Self::RarSevenZipCabAndWimWriting,
        Self::Conversion,
        Self::ProtectedArchives,
        Self::Automation,
        Self::Renaming,
        Self::EditorChanges,
        Self::UpdateFromDisk,
        Self::Creating,
        Self::Editing,
        Self::EveryFormat,
        Self::Passwords,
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

    /// Whether macOS runs it in the App Sandbox: it has the files and
    /// folders the user names, and not the ones around them.
    pub const fn is_sandboxed(self) -> bool {
        matches!(self, Self::AppStore | Self::UnpackerFree)
    }

    /// Whether a preset may run programs after an archive operation. The App
    /// Sandbox refuses programs the user installed.
    pub const fn runs_programs(self) -> bool {
        !self.is_sandboxed()
    }

    /// Whether the edition may update itself, as the planned updater (#100)
    /// would. The Mac App Store delivers the updates of its editions, and App
    /// Review allows no other way (guideline 2.4.5 (vii)). The updater asks
    /// this before it offers anything; the other editions keep the choice.
    pub const fn may_update_itself(self) -> bool {
        !self.is_sandboxed()
    }

    /// Whether the edition may run code that does not come in its bundle,
    /// such as the archive plugins of #114. App Review forbids downloading
    /// code that adds functions (guidelines 2.4.5 (iv) and 2.5.2), so the
    /// store editions have only what was reviewed.
    pub const fn may_load_outside_code(self) -> bool {
        !self.is_sandboxed()
    }

    /// Whether an archive can be opened as a folder in Finder. The volume is
    /// a disk image, and the App Sandbox lets nobody attach one.
    pub const fn attaches_disk_images(self) -> bool {
        !self.is_sandboxed()
    }

    /// Whether Help offers Install Command-Line Tool. The tool and its
    /// Midnight Commander setup are written outside the container, and the
    /// store editions do not carry `afc`.
    pub const fn installs_command_line_tool(self) -> bool {
        !self.is_sandboxed()
    }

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

    /// The application's name, as macOS shows it and as its folders for
    /// settings and cached files are called. ArcForge Unpacker Free is an
    /// application of its own, installed beside ArcForge (#643).
    pub const fn application_name(self) -> &'static str {
        match self {
            Self::Full | Self::Free | Self::AppStore => "ArcForge",
            Self::UnpackerFree => "ArcForge Unpacker Free",
        }
    }

    /// Whether this edition has `feature`. Every edition names every
    /// feature, so a new one has to be assigned here.
    pub const fn has(self, feature: EditionFeature) -> bool {
        match self {
            Self::Full | Self::AppStore => true,
            Self::Free => match feature {
                EditionFeature::RarSevenZipCabAndWimWriting
                | EditionFeature::Conversion
                | EditionFeature::ProtectedArchives
                | EditionFeature::Automation
                | EditionFeature::Renaming
                | EditionFeature::EditorChanges
                | EditionFeature::UpdateFromDisk => false,
                EditionFeature::Creating
                | EditionFeature::Editing
                | EditionFeature::EveryFormat
                | EditionFeature::Passwords => true,
            },
            Self::UnpackerFree => false,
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
                self.has(EditionFeature::Creating)
            }
            CreateFormat::Rar(_)
            | CreateFormat::SevenZip(_)
            | CreateFormat::Cab
            | CreateFormat::Wim(_) => self.has(EditionFeature::RarSevenZipCabAndWimWriting),
        }
    }

    /// Whether files from disk can be taken in this way.
    pub const fn updates(self, mode: UpdateMode) -> bool {
        self.has(EditionFeature::Editing)
            && (matches!(mode, UpdateMode::AddReplace) || self.has(EditionFeature::UpdateFromDisk))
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
    use crate::archive::wim::WimWriteOptions;

    use super::*;

    /// The store editions get updates and code only from the Mac App Store
    /// (#635); the others keep the updater, plugins and the command-line tool
    /// that are planned or present for them.
    #[test]
    fn only_the_store_editions_leave_out_updates_outside_code_and_the_tool() {
        for variant in BuildVariant::ALL {
            let direct = matches!(variant, BuildVariant::Full | BuildVariant::Free);
            assert_eq!(variant.may_update_itself(), direct, "{variant:?}");
            assert_eq!(variant.may_load_outside_code(), direct, "{variant:?}");
            assert_eq!(variant.installs_command_line_tool(), direct, "{variant:?}");
        }
    }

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
        for format in ["7z", "rar", "wim", "asar", "tar-pax", "zip", "gzip"] {
            assert!(full.iter().any(|id| id == format), "{format}: {full:?}");
        }
        assert_eq!(full, written(BuildVariant::AppStore));
        let mut free = full;
        free.retain(|id| !matches!(id.as_str(), "7z" | "rar" | "cab" | "wim" | "asar"));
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
            CreateFormat::Wim(WimWriteOptions::default()),
        ] {
            assert!(!free.creates(format));
            assert!(BuildVariant::Full.creates(format));
            assert!(BuildVariant::AppStore.creates(format));
        }
        assert!(!free.has(EditionFeature::ProtectedArchives));
    }

    #[test]
    fn editions_that_change_archives_add_files_and_only_the_full_ones_update() {
        for variant in BuildVariant::ALL {
            let updates = variant.has(EditionFeature::UpdateFromDisk);
            for mode in UpdateMode::ALL {
                assert_eq!(
                    variant.updates(mode),
                    updates
                        || (mode == UpdateMode::AddReplace && variant.has(EditionFeature::Editing)),
                    "{variant:?} {mode:?}"
                );
            }
        }
        for feature in EditionFeature::ALL {
            assert!(BuildVariant::Full.has(feature));
            assert!(BuildVariant::AppStore.has(feature));
            assert!(!BuildVariant::UnpackerFree.has(feature));
        }
    }

    /// `cargo xtask test --variant app-store` runs this in that variant.
    #[test]
    fn the_marker_names_the_variant_that_was_compiled() {
        let name = if cfg!(arcforge_variant = "app-store") {
            "app-store"
        } else if cfg!(arcforge_variant = "free") {
            "free"
        } else if cfg!(arcforge_variant = "unpacker-free") {
            "unpacker-free"
        } else {
            "full"
        };
        assert_eq!(MARKER, format!("arcforge-build-variant={name};"));
        assert_eq!(BuildVariant::CURRENT.edition().is_none(), name == "full");
    }
}
