//! The four build variants of the desktop app. Each place that differs by
//! variant asks [`Variant`], so it has to have an answer for all of them.
//!
//! The variant is an explicit input, `--variant`. It reaches the code as
//! `--cfg arcforge_variant="app-store"` and not as a Cargo feature, which
//! the `--all-features` checks would switch on everywhere; see
//! docs/decisions/build-variants.md. Each variant has its own Cargo output
//! and delivery folder, and every macOS executable names the variant it was
//! compiled as, so packaging refuses a stale or foreign one.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::Result;
use crate::release::Target;

const CFG: &str = "arcforge_variant";
/// What `crates/core/src/build_variant.rs` compiles into every executable,
/// in front of the variant's name and a semicolon.
const MARKER: &[u8] = b"arcforge-build-variant=";

/// The macOS application a variant delivers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Application {
    /// The bundle's folder, such as `ArcForge.app`.
    pub bundle: &'static str,
    pub identifier: &'static str,
    /// The name Finder, the Dock and the menu bar show.
    pub name: &'static str,
    /// The icon's name in `Assets.car` and the stem of its `.icns` file.
    pub icon: &'static str,
}

/// One Cargo command of a variant's operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Operation {
    pub arguments: Vec<&'static str>,
    /// What follows `--`.
    pub after: Vec<&'static str>,
}

impl Application {
    /// A file inside the bundle's `Contents` folder.
    pub(crate) fn contents(&self, relative: &str) -> String {
        format!("{}/Contents/{relative}", self.bundle)
    }
}

const ARCFORGE: Application = Application {
    bundle: "ArcForge.app",
    identifier: "com.stokaro.arcforge",
    name: "ArcForge",
    icon: "ArcForge",
};

/// Installed beside ArcForge, with a bundle identifier, and so a sandbox
/// container and settings, of its own (#643).
const UNPACKER: Application = Application {
    bundle: "ArcForge Unpacker.app",
    identifier: "com.stokaro.arcforge.unpacker",
    name: "ArcForge Unpacker",
    icon: "ArcForgeUnpackerFree",
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Variant {
    /// Everything: local builds, Windows, Linux and the paid direct download
    /// for macOS.
    #[default]
    Full,
    /// The macOS build on GitHub.
    Free,
    /// The sandboxed Mac App Store application, paid.
    AppStore,
    /// ArcForge Unpacker, also in the Mac App Store.
    UnpackerFree,
}

impl Variant {
    const ALL: [Self; 4] = [Self::Full, Self::Free, Self::AppStore, Self::UnpackerFree];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Free => "free",
            Self::AppStore => "app-store",
            Self::UnpackerFree => "unpacker-free",
        }
    }

    /// The application the variant is, as `BUILD-INFO.json` records it.
    pub(crate) fn product(self) -> &'static str {
        match self {
            Self::Full | Self::Free | Self::AppStore => "ArcForge",
            Self::UnpackerFree => "ArcForge Unpacker",
        }
    }

    /// Whether the App Sandbox holds the application, as the App Store
    /// requires. Such a bundle is the application alone, and its code is not
    /// started on the machine that builds it.
    pub(crate) fn sandboxed(self) -> bool {
        match self {
            Self::Full | Self::Free => false,
            Self::AppStore | Self::UnpackerFree => true,
        }
    }

    /// The oldest macOS, where it is another one than in `release/targets.json`.
    /// Purchases need StoreKit 2, which begins with macOS 12, and the App Store
    /// offers an application only to those who can run it (#1162).
    pub(crate) fn minimum_macos(self) -> Option<&'static str> {
        match self {
            Self::AppStore => Some("12.0"),
            Self::Full | Self::Free | Self::UnpackerFree => None,
        }
    }

    /// The macOS application.
    pub(crate) fn application(self) -> Application {
        match self {
            Self::Full | Self::Free | Self::AppStore => ARCFORGE,
            Self::UnpackerFree => UNPACKER,
        }
    }

    /// Whether the bundle previews archives in Finder. ArcForge Unpacker
    /// previews its two supported formats in its own workspace.
    pub(crate) fn has_quick_look_extension(self) -> bool {
        self != Self::UnpackerFree
    }

    /// Whether the macOS application carries the Spotlight importer the
    /// user can install (#104). A sandboxed app cannot write to
    /// `~/Library/Spotlight`, so only the direct-download variants do.
    pub(crate) fn has_spotlight_importer(self) -> bool {
        !self.sandboxed()
    }

    /// Whether the macOS application carries the Share extension (#645).
    /// The App Store edition's would need that edition's signing checked
    /// first (#640), so only the direct-download variants do.
    pub(crate) fn has_share_extension(self) -> bool {
        !self.sandboxed()
    }

    /// Whether the macOS application carries the Shortcuts actions (#73).
    /// As for the Share extension, the App Store edition's would need that
    /// edition's signing checked first (#640); Unpacker creates
    /// nothing.
    pub(crate) fn has_shortcuts_extension(self) -> bool {
        !self.sandboxed()
    }

    /// The Cargo commands of `operation` (`build`, `test` or `clippy`), each
    /// as its arguments before and after `--`; `None` for the whole
    /// workspace. ArcForge Unpacker compiles the application and the
    /// crates it is made of: the rest of the workspace, the CLI first,
    /// creates and changes archives. Of the core's and the interface's
    /// tests, only those of the edition run in it; the others use the
    /// formats and writers it leaves out, and run in the full variant.
    pub(crate) fn operations(self, operation: &str) -> Option<Vec<Operation>> {
        if self != Self::UnpackerFree {
            return None;
        }
        const APPLICATION: [&str; 6] = [
            "-p",
            "arcforge-ui-egui",
            "-p",
            "arcforge-platform-macos",
            "-p",
            "arcforge",
        ];
        let core = ["-p", "arcforge-core", "--test", "unpacker"];
        let command = |arguments: &[&'static str], after: &[&'static str]| Operation {
            arguments: arguments.to_vec(),
            after: after.to_vec(),
        };
        Some(match operation {
            "test" => vec![
                command(&[&["test"][..], &core].concat(), &[]),
                command(
                    &["test", "-p", "arcforge-ui-egui", "--lib"],
                    &["tests::unpacker::"],
                ),
                command(
                    &["test", "-p", "arcforge-platform-macos", "-p", "arcforge"],
                    &[],
                ),
            ],
            "clippy" => vec![
                command(
                    &[&["clippy", "--lib"][..], &core].concat(),
                    &["-D", "warnings"],
                ),
                command(
                    &[&["clippy", "--all-targets"][..], &APPLICATION].concat(),
                    &["-D", "warnings"],
                ),
            ],
            _ => vec![command(&["build", "-p", "arcforge"], &[])],
        })
    }

    pub(crate) fn parse(name: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|variant| variant.name() == name)
            .ok_or_else(|| {
                format!(
                    "unknown variant {name:?}; use {}",
                    Self::ALL.map(Self::name).join(", ")
                )
                .into()
            })
    }

    /// What the variant adds to the names of its package and its folder.
    pub(crate) fn suffix(self) -> String {
        match self {
            Self::Full => String::new(),
            variant => format!("-{}", variant.name()),
        }
    }

    /// Where the packages go. `dist` holds exactly the release assets, so
    /// another variant has a folder of its own.
    pub(crate) fn delivery_directory(self, root: &Path) -> PathBuf {
        root.join(format!("dist{}", self.suffix()))
    }

    /// The variant's Cargo output, inside the workspace's.
    pub(crate) fn target_directory(self, target_directory: &Path) -> PathBuf {
        match self {
            Self::Full => target_directory.to_owned(),
            variant => target_directory.join(variant.name()),
        }
    }

    /// Make `cargo`, a command that compiles the workspace at `root` for
    /// `target` (the host without one), compile this variant.
    pub(crate) fn configure(
        self,
        root: &Path,
        target: Option<&str>,
        cargo: &mut Command,
    ) -> Result<()> {
        let environment: Vec<_> = std::env::vars_os().collect();
        let Some(flags) = self.flags(&environment)? else {
            return Ok(());
        };
        let target = match target {
            Some(target) => target.to_owned(),
            None => crate::package::host_target(root)?,
        };
        if !target.ends_with("-apple-darwin") {
            return Err(format!(
                "the {} variant exists only for macOS, not for {target}",
                self.name()
            )
            .into());
        }
        cargo.env("CARGO_ENCODED_RUSTFLAGS", flags).env(
            "CARGO_TARGET_DIR",
            self.target_directory(&workspace_target_directory(root)?),
        );
        Ok(())
    }

    /// The compiler flags that select the variant, after the ones in
    /// `environment`; none for the full variant, which leaves Cargo's
    /// settings alone. Flags that already name the variant are refused: they
    /// would select it behind `--variant`.
    fn flags(self, environment: &[(OsString, OsString)]) -> Result<Option<OsString>> {
        const SEPARATOR: &str = "\u{1f}";
        let variable = |wanted: &str| {
            environment
                .iter()
                .find(|(name, _)| name == wanted)
                .map(|(_, value)| value)
        };
        if let Some((name, _)) = environment.iter().find(|(name, value)| {
            name.to_string_lossy().ends_with("RUSTFLAGS") && value.to_string_lossy().contains(CFG)
        }) {
            return Err(format!(
                "{} sets {CFG}; select the variant with cargo xtask --variant",
                name.to_string_lossy()
            )
            .into());
        }
        if self == Self::Full {
            return Ok(None);
        }
        // Cargo takes its flags from one place, this variable first.
        let mut flags = match (variable("CARGO_ENCODED_RUSTFLAGS"), variable("RUSTFLAGS")) {
            (Some(encoded), _) => encoded.clone(),
            (None, Some(plain)) => plain
                .to_str()
                .ok_or("RUSTFLAGS must be valid UTF-8")?
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(SEPARATOR)
                .into(),
            (None, None) => OsString::new(),
        };
        if !flags.is_empty() {
            flags.push(SEPARATOR);
        }
        flags.push(format!("--cfg{SEPARATOR}{CFG}=\"{}\"", self.name()));
        Ok(Some(flags))
    }
}

/// The target folder Cargo uses for the workspace at `root`.
fn workspace_target_directory(root: &Path) -> Result<PathBuf> {
    Ok(PathBuf::from(
        crate::metadata(root, false)?["target_directory"]
            .as_str()
            .ok_or("metadata has no target_directory")?,
    ))
}

/// Refuse a macOS bundle with an executable that was not compiled as the
/// target's variant. Other systems have the full variant only.
pub(crate) fn verify_bundle(bundle: &Path, target: &Target) -> Result<()> {
    if !target.target.ends_with("-apple-darwin") {
        return Ok(());
    }
    let expected = target.variant.name();
    for relative in crate::release::backends::components(target) {
        let compiled = compiled_variants(&fs::read(bundle.join(&relative))?);
        if compiled != BTreeSet::from([expected.to_owned()]) {
            return Err(format!(
                "{relative} must be compiled as the {expected} variant, but names {}; {}",
                if compiled.is_empty() {
                    "none".to_owned()
                } else {
                    compiled.into_iter().collect::<Vec<_>>().join(" and ")
                },
                target.rebuild()
            )
            .into());
        }
    }
    Ok(())
}

/// The variants the code of an executable names. A universal file has a
/// marker in each slice.
fn compiled_variants(bytes: &[u8]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut rest = bytes;
    while let Some(start) = rest.windows(MARKER.len()).position(|part| part == MARKER) {
        rest = &rest[start + MARKER.len()..];
        let name = rest
            .iter()
            .take(32)
            .take_while(|byte| **byte != b';')
            .copied()
            .collect::<Vec<_>>();
        found.insert(String::from_utf8_lossy(&name).into_owned());
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment(variables: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        variables
            .iter()
            .map(|(name, value)| (name.into(), value.into()))
            .collect()
    }

    #[test]
    fn only_the_store_build_with_purchases_raises_the_macos_minimum() {
        for variant in Variant::ALL {
            assert_eq!(
                variant.minimum_macos(),
                (variant == Variant::AppStore).then_some("12.0")
            );
        }
    }

    #[test]
    fn names_are_exact_and_the_full_variant_is_the_default() -> Result<()> {
        assert_eq!(Variant::default(), Variant::Full);
        for variant in Variant::ALL {
            assert_eq!(Variant::parse(variant.name())?, variant);
        }
        for unknown in ["", "App-Store", "appstore", "ordinary"] {
            let error = Variant::parse(unknown).unwrap_err().to_string();
            assert!(
                error.contains("full, free, app-store, unpacker-free"),
                "{error}"
            );
        }
        Ok(())
    }

    #[test]
    fn only_another_variant_than_the_full_one_changes_the_compiler_flags() -> Result<()> {
        let cfg = "--cfg\u{1f}arcforge_variant=\"app-store\"";
        for (variables, expected) in [
            (vec![], cfg.to_owned()),
            (vec![("RUSTFLAGS", "")], cfg.to_owned()),
            (
                vec![("RUSTFLAGS", "-C  debuginfo=0")],
                format!("-C\u{1f}debuginfo=0\u{1f}{cfg}"),
            ),
            // Cargo ignores RUSTFLAGS when the encoded variable is set.
            (
                vec![
                    ("RUSTFLAGS", "-C debuginfo=0"),
                    ("CARGO_ENCODED_RUSTFLAGS", "--cfg\u{1f}name=\"a b\""),
                ],
                format!("--cfg\u{1f}name=\"a b\"\u{1f}{cfg}"),
            ),
        ] {
            let variables = environment(&variables);
            assert_eq!(
                Variant::AppStore.flags(&variables)?,
                Some(expected.into()),
                "{variables:?}"
            );
            assert_eq!(Variant::Full.flags(&variables)?, None);
        }
        assert_eq!(
            Variant::Free.flags(&[])?,
            Some("--cfg\u{1f}arcforge_variant=\"free\"".into())
        );
        Ok(())
    }

    #[test]
    fn a_variant_in_the_callers_flags_is_refused() {
        for name in [
            "RUSTFLAGS",
            "CARGO_ENCODED_RUSTFLAGS",
            "CARGO_BUILD_RUSTFLAGS",
            "CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS",
        ] {
            let variables = environment(&[(name, "--cfg arcforge_variant=\"app-store\"")]);
            for variant in Variant::ALL {
                let error = variant.flags(&variables).unwrap_err().to_string();
                assert!(
                    error.contains(name) && error.contains("--variant"),
                    "{error}"
                );
            }
        }
    }

    /// The encoded variable replaces the flags of `.cargo/config.toml`, so
    /// the App Store build would lose any that macOS had there.
    #[test]
    fn the_cargo_configuration_has_no_flags_for_macos() -> Result<()> {
        let configuration =
            fs::read_to_string(crate::workspace_root()?.join(".cargo/config.toml"))?;
        let sections: Vec<_> = configuration
            .split("\n[")
            .filter(|section| section.contains("rustflags"))
            .collect();
        assert_eq!(sections.len(), 1, "{sections:?}");
        assert!(sections[0].starts_with("target.'cfg(all(windows"));
        Ok(())
    }

    /// The full variant keeps the folders and names it had before there were
    /// variants, and no two variants share one.
    #[test]
    fn the_variants_share_no_folder_and_no_file_name() -> Result<()> {
        let root = Path::new("root");
        let cache = Path::new("cache");
        assert_eq!(Variant::Full.delivery_directory(root), root.join("dist"));
        assert_eq!(Variant::Full.target_directory(cache), cache);
        assert_eq!(Variant::Full.suffix(), "");
        let places: BTreeSet<_> = Variant::ALL
            .into_iter()
            .flat_map(|variant| {
                [
                    variant.delivery_directory(root),
                    variant.target_directory(cache),
                    variant.suffix().into(),
                ]
            })
            .collect();
        assert_eq!(places.len(), 3 * Variant::ALL.len(), "{places:?}");
        Ok(())
    }

    /// ArcForge Unpacker is an application of its own, which macOS
    /// keeps apart from ArcForge: another bundle, identifier and icon.
    #[test]
    fn the_unpacker_is_an_application_of_its_own() -> Result<()> {
        let unpacker = Variant::UnpackerFree.application();
        for variant in [Variant::Full, Variant::Free, Variant::AppStore] {
            assert_eq!(variant.application(), ARCFORGE);
            assert!(variant.has_quick_look_extension());
            assert_eq!(variant.operations("test"), None);
        }
        assert_eq!(unpacker.identifier, "com.stokaro.arcforge.unpacker");
        assert_eq!(unpacker.name, "ArcForge Unpacker");
        assert_eq!(unpacker.bundle, format!("{}.app", unpacker.name));
        assert_ne!(unpacker.icon, ARCFORGE.icon);
        assert!(!Variant::UnpackerFree.has_quick_look_extension());
        for name in ["build", "test", "clippy"] {
            let operations = Variant::UnpackerFree
                .operations(name)
                .ok_or("the whole workspace")?;
            for operation in &operations {
                assert_eq!(operation.arguments[0], name);
                assert!(!operation.arguments.contains(&"arcforge-cli"));
                assert!(!operation.arguments.contains(&"--workspace"));
            }
        }
        Ok(())
    }

    /// The free GitHub build is the same bundle as the full one, with the
    /// CLI beside the application and a disk image, under its own name.
    #[test]
    fn the_free_bundle_has_the_files_of_the_full_one() -> Result<()> {
        let manifest = crate::release::Manifest::load(&crate::workspace_root()?)?;
        for target in &manifest.targets {
            let free = target.for_variant(Variant::Free);
            if !target.target.ends_with("-apple-darwin") {
                let error = free.unwrap_err().to_string();
                assert!(error.contains("exists only for macOS"), "{error}");
                continue;
            }
            let free = free?;
            assert_eq!(
                crate::release::backends::components(&free),
                crate::release::backends::components(target)
            );
            let image = free.disk_image_filename().ok_or("no disk image")?;
            assert!(image.ends_with("-free-unsigned.dmg"), "{image}");
            assert!(free.filename().ends_with("-free.zip"));
        }
        Ok(())
    }

    #[test]
    fn the_app_store_bundle_is_the_application_alone() -> Result<()> {
        let manifest = crate::release::Manifest::load(&crate::workspace_root()?)?;
        for target in &manifest.targets {
            assert_eq!(
                target.for_variant(Variant::Full)?.filename(),
                target.filename()
            );
            let store = target.for_variant(Variant::AppStore);
            if !target.target.ends_with("-apple-darwin") {
                let error = store.unwrap_err().to_string();
                assert!(error.contains("exists only for macOS"), "{error}");
                continue;
            }
            let store = store?;
            assert_ne!(store.filename(), target.filename());
            assert!(store.rebuild().contains("--variant app-store"));
            assert!(!target.rebuild().contains("--variant"));
            assert_eq!(store.disk_image_filename(), None);
            // Every executable is inside the application.
            assert!(
                crate::release::backends::components(&store)
                    .iter()
                    .all(|component| component.starts_with("ArcForge.app/"))
            );
        }
        Ok(())
    }

    #[test]
    fn executables_name_every_variant_they_hold() {
        let names = |bytes: &[u8]| compiled_variants(bytes).into_iter().collect::<Vec<_>>();
        assert!(names(b"no marker arcforge-build-variant").is_empty());
        assert_eq!(names(b"\0arcforge-build-variant=full;\0"), ["full"]);
        // Two slices, or an executable with code of both variants.
        assert_eq!(
            names(b"arcforge-build-variant=full;..arcforge-build-variant=app-store;"),
            ["app-store", "full"]
        );
        assert_eq!(names(b"arcforge-build-variant="), [""]);
    }
}
