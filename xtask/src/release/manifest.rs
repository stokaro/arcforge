use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::Result;
use crate::variant::Variant;

pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");
const SCHEMA_VERSION: u64 = 3;
/// The macOS application that holds both architectures. It is not a Rust
/// target: `package-universal` merges it from the bundles of its slices.
pub(crate) const UNIVERSAL: &str = "universal-apple-darwin";
/// The oldest macOS a 64-bit Arm Mac runs, and so the lowest minimum a
/// macOS row can name.
const OLDEST_APPLE_SILICON_MACOS: &str = "11.0";

/// A DLL a bundle carries: its Cargo package, file name and the exports
/// the package check requires.
#[derive(Debug)]
pub(crate) struct Library {
    pub package: &'static str,
    pub file: &'static str,
    pub exports: &'static [&'static str],
}

/// An executable a bundle carries beside the GUI: its Cargo package, its
/// file name, and whether it is built in a Cargo run of its own.
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Helper {
    pub package: &'static str,
    pub file: &'static str,
    /// No feature another package of the bundle enables reaches it: the
    /// self-extracting program is copied into the archives users make, and
    /// carries the licenses of exactly the code its own features include.
    pub alone: bool,
    /// Cargo target and output filename when a second build is shipped
    /// under a distinct name beside the native program.
    cross: Option<(&'static str, &'static str)>,
}

impl Helper {
    pub fn build_target<'a>(&self, native: &'a str) -> &'a str {
        self.cross.map_or(native, |(target, _)| target)
    }

    pub fn output(&self) -> &'static str {
        self.cross.map_or(self.file, |(_, file)| file)
    }
}

/// One architecture of the universal bundle.
#[derive(Clone, Debug)]
pub(crate) struct Slice {
    /// The target whose bundle the slice comes from, and whose computers
    /// must run it.
    pub target: String,
    /// The GitHub runner that checks the universal bundle natively on this
    /// architecture.
    pub runner: String,
}

#[derive(Clone, Debug)]
pub(crate) struct Target {
    pub target: String,
    /// The build variant this bundle delivers; the manifest's rows are the
    /// full one.
    pub variant: Variant,
    pub runner: String,
    pub archive: String,
    /// The command-line tool; ArcForge Unpacker has none.
    pub cli: Option<String>,
    pub gui: String,
    /// The installer built beside the bundle: `msi` on Windows (#59).
    pub installer: Option<String>,
    /// On macOS: the oldest system the bundle runs on. The build sets it
    /// as the deployment target and both Info.plist files publish it.
    pub minimum_macos: Option<String>,
    /// The architectures of the universal bundle; none for a target that is
    /// built.
    pub slices: Vec<Slice>,
}

impl Target {
    /// This target as `variant` delivers it. Sandboxed variants deliver ZIP
    /// archives containing their application bundle and supporting documents.
    /// Direct distributions include the command-line tool.
    pub fn for_variant(&self, variant: Variant) -> Result<Self> {
        let mut target = self.clone();
        target.variant = variant;
        if variant != Variant::Full && self.minimum_macos.is_none() {
            return Err(format!(
                "the {} variant exists only for macOS, not for {}",
                variant.name(),
                self.target
            )
            .into());
        }
        let application = variant.application();
        if variant.sandboxed() {
            target.cli = None;
        }
        if variant != Variant::Full {
            target.gui = application.contents("MacOS/arcforge");
        }
        if let Some(minimum) = variant.minimum_macos() {
            target.minimum_macos = Some(minimum.into());
        }
        Ok(target)
    }

    /// The command-line tool, for a check that runs it.
    pub fn cli(&self) -> Result<&str> {
        self.cli.as_deref().ok_or_else(|| {
            format!(
                "the {} variant has no command-line tool",
                self.variant.name()
            )
            .into()
        })
    }

    pub fn is_universal(&self) -> bool {
        !self.slices.is_empty()
    }

    /// The target whose code `host` runs from this bundle: the universal
    /// bundle runs as the host's own architecture.
    pub fn runs_as<'a>(&'a self, host: &'a str) -> &'a str {
        if self.is_universal() {
            host
        } else {
            &self.target
        }
    }

    /// The hosts whose native evidence a release needs: one per slice for
    /// the universal bundle, otherwise the target itself.
    pub fn evidence_hosts(&self) -> Vec<&str> {
        if self.is_universal() {
            self.slices
                .iter()
                .map(|slice| slice.target.as_str())
                .collect()
        } else {
            vec![&self.target]
        }
    }

    /// The name of a native evidence file for `asset` recorded on `host`.
    /// The universal bundle has one per architecture.
    fn evidence_name(&self, asset: &str, host: &str) -> String {
        if self.is_universal() {
            let architecture = host
                .split_once('-')
                .map_or(host, |(architecture, _)| architecture);
            format!("{asset}.{architecture}.evidence.json")
        } else {
            format!("{asset}.evidence.json")
        }
    }

    pub fn stem(&self) -> String {
        format!(
            "arcforge-{VERSION}-{}{}",
            self.target,
            self.variant.suffix()
        )
    }

    /// What a user runs to make this bundle again, for error messages.
    pub fn rebuild(&self) -> String {
        let variant = match self.variant {
            Variant::Full => String::new(),
            variant => format!(" --variant {}", variant.name()),
        };
        let command = if self.is_universal() {
            "package-universal".to_owned()
        } else {
            format!("package --target {}", self.target)
        };
        format!("rebuild the bundle with `cargo xtask {command}{variant}` from this checkout")
    }

    pub fn filename(&self) -> String {
        format!("{}.{}", self.stem(), self.archive)
    }

    pub fn evidence_filename(&self, host: &str) -> String {
        self.evidence_name(&self.stem(), host)
    }

    /// Executables installed next to the GUI: on Linux, the GTK alert
    /// helper (#172), which ArcForge finds beside its own executable; on
    /// Windows, the native program that starts a self-extracting archive
    /// and on Arm64, a second copy for x64 recipients.
    pub fn helpers(&self) -> &'static [Helper] {
        const NATIVE: Helper = Helper {
            package: "arcforge-sfx",
            file: "arcforge-sfx.exe",
            alone: true,
            cross: None,
        };
        if self.target.contains("linux") {
            &[Helper {
                package: "arcforge-alert-gtk",
                file: "arcforge-alert-gtk",
                alone: false,
                cross: None,
            }]
        } else if self.target == "aarch64-pc-windows-msvc" {
            &[
                NATIVE,
                Helper {
                    file: "arcforge-sfx-x64.exe",
                    cross: Some(("x86_64-pc-windows-msvc", NATIVE.file)),
                    ..NATIVE
                },
            ]
        } else if self.target.contains("windows") {
            &[NATIVE]
        } else {
            &[]
        }
    }

    pub fn binary_target(&self, path: &Path) -> &str {
        self.helpers()
            .iter()
            .find(|helper| path.file_name().is_some_and(|name| name == helper.file))
            .map_or(&self.target, |helper| helper.build_target(&self.target))
    }

    /// Libraries installed next to the GUI: on Windows, the Explorer
    /// preview handler (#97). The bundle carries it unregistered.
    pub fn libraries(&self) -> &'static [Library] {
        if self.target.contains("windows") {
            &[Library {
                package: "arcforge-preview-windows",
                file: "arcforge_preview.dll",
                exports: &[
                    "DllCanUnloadNow",
                    "DllGetClassObject",
                    "DllRegisterServer",
                    "DllUnregisterServer",
                ],
            }]
        } else {
            &[]
        }
    }

    /// The installer's file name, when the target has one.
    pub fn installer_filename(&self) -> Option<String> {
        self.installer
            .as_ref()
            .map(|extension| format!("{}.{extension}", self.stem()))
    }

    /// The installer's own lifecycle evidence, when the target has one.
    pub fn installer_evidence_filename(&self) -> Option<String> {
        self.installer_filename()
            .map(|filename| format!("{filename}.evidence.json"))
    }

    pub fn asset_names(&self) -> Vec<String> {
        let mut names = vec![self.filename(), format!("{}.sha256", self.filename())];
        names.extend(
            self.evidence_hosts()
                .iter()
                .map(|host| self.evidence_filename(host)),
        );
        if let (Some(installer), Some(evidence)) = (
            self.installer_filename(),
            self.installer_evidence_filename(),
        ) {
            names.push(format!("{installer}.sha256"));
            names.push(installer);
            names.push(evidence);
        }
        names
    }

    /// The C library package beside a bundle (#397), named like it:
    /// `arcforge-library-<version>-<target><variant>`. A sandboxed bundle
    /// has none, and neither has the universal one, which is merged from
    /// the bundles of its slices.
    pub fn library_stem(&self) -> Option<String> {
        (!self.is_universal() && !self.variant.sandboxed()).then(|| {
            format!(
                "arcforge-library-{VERSION}-{}{}",
                self.target,
                self.variant.suffix()
            )
        })
    }

    /// The library package's file name, in the bundle's archive format.
    pub fn library_filename(&self) -> Option<String> {
        self.library_stem()
            .map(|stem| format!("{stem}.{}", self.archive))
    }

    /// The native evidence that a C and a Rust program used the package.
    pub fn library_evidence_filename(&self) -> Option<String> {
        self.library_filename()
            .map(|filename| format!("{filename}.evidence.json"))
    }

    /// The library package, its checksum and its native evidence; none
    /// for a target without a package.
    pub fn library_asset_names(&self) -> Vec<String> {
        let (Some(filename), Some(evidence)) =
            (self.library_filename(), self.library_evidence_filename())
        else {
            return Vec::new();
        };
        vec![format!("{filename}.sha256"), evidence, filename]
    }

    /// The development disk image of a macOS target: unsigned, as its name
    /// says, so it is never mistaken for the notarized image of #61.
    pub fn disk_image_filename(&self) -> Option<String> {
        self.minimum_macos
            .as_ref()
            .filter(|_| !self.variant.sandboxed())
            .map(|_| format!("{}-unsigned.dmg", self.stem()))
    }

    /// The disk image's native evidence, when the target has an image.
    pub fn disk_image_evidence_filename(&self, host: &str) -> Option<String> {
        self.disk_image_filename()
            .map(|image| self.evidence_name(&image, host))
    }

    /// The disk image, its checksum and its native evidence; none for
    /// targets without one.
    pub fn disk_image_asset_names(&self) -> Vec<String> {
        let Some(image) = self.disk_image_filename() else {
            return Vec::new();
        };
        let mut names = vec![format!("{image}.sha256")];
        names.extend(
            self.evidence_hosts()
                .iter()
                .filter_map(|host| self.disk_image_evidence_filename(host)),
        );
        names.push(image);
        names
    }

    /// The minimum macOS, for a macOS target.
    pub fn minimum_macos(&self) -> Result<&str> {
        self.minimum_macos
            .as_deref()
            .ok_or_else(|| format!("{} is not a macOS target", self.target).into())
    }
}

pub(crate) struct Manifest {
    /// The targets that are built, each on its own runner.
    pub targets: Vec<Target>,
    /// The macOS bundle merged from two of them.
    pub universal: Target,
    pub sha256: String,
}

impl Manifest {
    pub(crate) fn for_macos_variant(mut self, variant: Variant) -> Result<Self> {
        for target in &mut self.targets {
            if target.minimum_macos.is_some() {
                *target = target.for_variant(variant)?;
            }
        }
        self.universal = self.universal.for_variant(variant)?;
        Ok(self)
    }

    pub fn load(root: &Path) -> Result<Self> {
        Self::parse(&fs::read(root.join("release/targets.json"))?)
    }

    fn parse(bytes: &[u8]) -> Result<Self> {
        let value: Value = serde_json::from_slice(bytes)?;
        exact_keys(&value, &["schema_version", "targets", "universal"])?;
        if value["schema_version"] != SCHEMA_VERSION {
            return Err("unsupported release manifest schema".into());
        }
        let rows = value["targets"]
            .as_array()
            .ok_or("missing release targets")?;
        if rows.len() != 6 {
            return Err("release manifest must contain all six primary native targets".into());
        }
        let mut names = BTreeSet::new();
        let mut targets = Vec::new();
        for row in rows {
            let target = string(row, "target")?;
            let macos = target.ends_with("-apple-darwin");
            let runner = string(row, "runner")?;
            if !target
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                || !valid_runner(runner)
                || !names.insert(target.to_owned())
            {
                return Err("invalid or duplicate release target/runner".into());
            }
            let (architecture, platform) = target.split_once('-').ok_or("invalid target")?;
            if !matches!(architecture, "x86_64" | "aarch64") {
                return Err(format!("unsupported executable architecture {architecture}").into());
            }
            let (expected, installer) = match platform {
                "unknown-linux-gnu" => (("tar.gz", "afc", "arcforge"), None),
                "pc-windows-msvc" => (("zip", "afc.exe", "arcforge.exe"), Some("msi")),
                "apple-darwin" => (("zip", "afc", "ArcForge.app/Contents/MacOS/arcforge"), None),
                _ => return Err(format!("unsupported executable platform {platform}").into()),
            };
            // Windows rows name their installer, macOS rows their disk
            // image and minimum system; no row carries another's keys.
            let mut keys = vec!["target", "runner", "archive", "cli", "gui"];
            keys.extend(installer.map(|_| "installer"));
            if macos {
                keys.extend(["disk_image", "minimum_macos"]);
            }
            exact_keys(row, &keys)?;
            if let Some(installer) = installer
                && string(row, "installer")? != installer
            {
                return Err(format!("{target} must deliver a {installer} installer").into());
            }
            let actual = (
                string(row, "archive")?,
                string(row, "cli")?,
                string(row, "gui")?,
            );
            if actual != expected {
                return Err(format!("invalid archive/executable layout for {target}").into());
            }
            let minimum_macos = if macos {
                if string(row, "disk_image")? != "dmg" {
                    return Err(format!("{target} must deliver a dmg disk image").into());
                }
                let minimum = string(row, "minimum_macos")?;
                let parsed = crate::package::macho::Version::parse(minimum)
                    .filter(|version| version.to_string() == minimum);
                let oldest = crate::package::macho::Version::parse(OLDEST_APPLE_SILICON_MACOS);
                if parsed.is_none() || parsed < oldest {
                    return Err(format!(
                        "{target} minimum_macos must be a version such as 11.0, at least {OLDEST_APPLE_SILICON_MACOS}"
                    )
                    .into());
                }
                Some(minimum.to_owned())
            } else {
                None
            };
            targets.push(Target {
                target: target.to_owned(),
                variant: Variant::default(),
                runner: runner.to_owned(),
                archive: actual.0.to_owned(),
                cli: Some(actual.1.to_owned()),
                gui: actual.2.to_owned(),
                installer: installer.map(str::to_owned),
                minimum_macos,
                slices: Vec::new(),
            });
        }
        let universal = universal(&value["universal"], &targets)?;
        Ok(Self {
            targets,
            universal,
            sha256: format!("{:x}", Sha256::digest(bytes)),
        })
    }

    pub fn target(&self, target: &str) -> Result<&Target> {
        self.targets
            .iter()
            .chain(std::iter::once(&self.universal))
            .find(|row| row.target == target)
            .ok_or_else(|| {
                format!("unsupported packaging target {target}; see release/targets.json").into()
            })
    }

    pub fn matrix(&self) -> Value {
        json!({"include": self.targets.iter().map(|row| {
            json!({"target": row.target, "runner": row.runner})
        }).collect::<Vec<_>>()})
    }

    /// The runners that check the universal bundle, one per architecture.
    pub fn universal_matrix(&self) -> Value {
        json!({"include": self.universal.slices.iter().map(|slice| {
            json!({"target": slice.target, "runner": slice.runner})
        }).collect::<Vec<_>>()})
    }
}

fn valid_runner(runner: &str) -> bool {
    runner
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.'))
}

/// The universal bundle: the two macOS targets joined, in their layout and
/// with the minimum macOS both publish.
fn universal(value: &Value, targets: &[Target]) -> Result<Target> {
    exact_keys(value, &["target", "slices"])?;
    if string(value, "target")? != UNIVERSAL {
        return Err(format!("the universal bundle must be named {UNIVERSAL}").into());
    }
    let mut slices = Vec::new();
    let mut rows = Vec::new();
    for slice in value["slices"]
        .as_array()
        .ok_or("the universal bundle has no slices")?
    {
        exact_keys(slice, &["target", "runner"])?;
        let target = string(slice, "target")?;
        let runner = string(slice, "runner")?;
        if !valid_runner(runner) {
            return Err(format!("invalid universal runner for {target}").into());
        }
        rows.push(
            targets
                .iter()
                .find(|row| row.target == target && row.minimum_macos.is_some())
                .ok_or_else(|| format!("{target} is not a macOS target of this manifest"))?,
        );
        slices.push(Slice {
            target: target.to_owned(),
            runner: runner.to_owned(),
        });
    }
    let names: BTreeSet<_> = slices.iter().map(|slice| slice.target.as_str()).collect();
    if slices.len() != 2 || names != BTreeSet::from(["x86_64-apple-darwin", "aarch64-apple-darwin"])
    {
        return Err("the universal bundle must join exactly the two macOS targets".into());
    }
    if rows[0].minimum_macos != rows[1].minimum_macos {
        return Err(
            "the macOS targets have different minimum_macos values; the universal Info.plist then needs LSMinimumSystemVersionByArchitecture, which the packager does not write yet"
                .into(),
        );
    }
    Ok(Target {
        target: UNIVERSAL.to_owned(),
        variant: Variant::Full,
        runner: rows[0].runner.clone(),
        archive: rows[0].archive.clone(),
        cli: rows[0].cli.clone(),
        gui: rows[0].gui.clone(),
        installer: None,
        minimum_macos: rows[0].minimum_macos.clone(),
        slices,
    })
}

fn exact_keys(value: &Value, keys: &[&str]) -> Result<()> {
    let object = value.as_object().ok_or("expected JSON object")?;
    if object.len() != keys.len() || keys.iter().any(|key| !object.contains_key(*key)) {
        return Err(format!("expected exactly these manifest keys: {}", keys.join(", ")).into());
    }
    Ok(())
}

fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .filter(|text| !text.is_empty())
        .ok_or_else(|| format!("manifest {key} must be a nonempty string").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_rejects_ambiguous_targets_and_incompatible_layouts() -> Result<()> {
        let bytes = include_bytes!("../../../release/targets.json");
        let valid = Manifest::parse(bytes)?;
        assert_eq!(valid.targets.len(), 6);
        assert_eq!(valid.matrix()["include"].as_array().unwrap().len(), 6);
        let mut value: Value = serde_json::from_slice(bytes)?;
        value["targets"][1] = value["targets"][0].clone();
        assert!(Manifest::parse(&serde_json::to_vec(&value)?).is_err());
        value = serde_json::from_slice(bytes)?;
        value["targets"][0]["gui"] = json!("../arcforge");
        assert!(Manifest::parse(&serde_json::to_vec(&value)?).is_err());
        value = serde_json::from_slice(bytes)?;
        value["schema_version"] = json!(2);
        assert!(Manifest::parse(&serde_json::to_vec(&value)?).is_err());
        value = serde_json::from_slice(bytes)?;
        value["targets"].as_array_mut().unwrap().pop();
        assert!(Manifest::parse(&serde_json::to_vec(&value)?).is_err());
        Ok(())
    }

    #[test]
    fn windows_targets_deliver_an_msi_beside_the_bundle() -> Result<()> {
        let bytes = include_bytes!("../../../release/targets.json");
        let valid = Manifest::parse(bytes)?;
        for target in &valid.targets {
            let windows = target.target.contains("windows");
            assert_eq!(target.installer.as_deref(), windows.then_some("msi"));
            let names = target.asset_names();
            assert_eq!(names.len(), if windows { 6 } else { 3 });
            if windows {
                let msi = format!("arcforge-{VERSION}-{}.msi", target.target);
                assert!(names.contains(&msi), "{names:?}");
                assert!(names.contains(&format!("{msi}.sha256")));
                assert!(names.contains(&format!("{msi}.evidence.json")));
            }
        }
        let windows = valid
            .targets
            .iter()
            .position(|target| target.target.contains("windows"))
            .unwrap();
        let linux = valid
            .targets
            .iter()
            .position(|target| target.target.contains("linux"))
            .unwrap();
        let mut value: Value = serde_json::from_slice(bytes)?;
        value["targets"][windows]
            .as_object_mut()
            .unwrap()
            .remove("installer");
        assert!(Manifest::parse(&serde_json::to_vec(&value)?).is_err());
        value = serde_json::from_slice(bytes)?;
        value["targets"][windows]["installer"] = json!("exe");
        assert!(Manifest::parse(&serde_json::to_vec(&value)?).is_err());
        value = serde_json::from_slice(bytes)?;
        value["targets"][linux]["installer"] = json!("msi");
        assert!(Manifest::parse(&serde_json::to_vec(&value)?).is_err());
        // The installer and the disk image each belong to one platform.
        let mac = valid
            .targets
            .iter()
            .position(|target| target.target.contains("apple"))
            .unwrap();
        value = serde_json::from_slice(bytes)?;
        value["targets"][mac]["installer"] = json!("msi");
        assert!(Manifest::parse(&serde_json::to_vec(&value)?).is_err());
        value = serde_json::from_slice(bytes)?;
        value["targets"][windows]["disk_image"] = json!("dmg");
        assert!(Manifest::parse(&serde_json::to_vec(&value)?).is_err());
        Ok(())
    }

    #[test]
    fn macos_rows_name_a_disk_image_and_a_valid_minimum() -> Result<()> {
        let bytes = include_bytes!("../../../release/targets.json");
        let valid = Manifest::parse(bytes)?;
        let mac = valid.target("aarch64-apple-darwin")?;
        assert_eq!(mac.minimum_macos()?, "11.0");
        assert_eq!(
            mac.disk_image_filename().as_deref(),
            Some(format!("arcforge-{VERSION}-aarch64-apple-darwin-unsigned.dmg").as_str())
        );
        assert_eq!(mac.disk_image_asset_names().len(), 3);
        let linux = valid.target("x86_64-unknown-linux-gnu")?;
        assert!(linux.disk_image_filename().is_none() && linux.minimum_macos().is_err());
        assert!(linux.disk_image_asset_names().is_empty());

        let index = valid
            .targets
            .iter()
            .position(|row| row.target == "x86_64-apple-darwin")
            .unwrap();
        let original: Value = serde_json::from_slice(bytes)?;
        let parse = |change: &dyn Fn(&mut Value)| {
            let mut value = original.clone();
            change(&mut value);
            Manifest::parse(&serde_json::to_vec(&value).unwrap())
        };
        // Both macOS rows, whose minimums must agree.
        let both = |minimum: &'static str| {
            move |value: &mut Value| {
                for row in value["targets"].as_array_mut().unwrap() {
                    if row.get("minimum_macos").is_some() {
                        row["minimum_macos"] = json!(minimum);
                    }
                }
            }
        };
        for minimum in ["10.15", "11", "11.0.0", "eleven", "", "11.0-beta"] {
            assert!(parse(&both(minimum)).is_err(), "{minimum}");
        }
        assert_eq!(
            parse(&both("13.5"))?.universal.minimum_macos.as_deref(),
            Some("13.5")
        );
        assert!(parse(&|value| value["targets"][index]["disk_image"] = json!("pkg")).is_err());
        assert!(
            parse(&|value| {
                value["targets"][index]
                    .as_object_mut()
                    .unwrap()
                    .remove("disk_image");
            })
            .is_err()
        );
        // Other platforms carry neither key.
        assert!(parse(&|value| value["targets"][0]["minimum_macos"] = json!("11.0")).is_err());
        Ok(())
    }
    #[test]
    fn the_universal_bundle_joins_exactly_the_two_macos_targets() -> Result<()> {
        let bytes = include_bytes!("../../../release/targets.json");
        let valid = Manifest::parse(bytes)?;
        let universal = valid.target(UNIVERSAL)?;
        assert!(universal.is_universal());
        assert_eq!(universal.minimum_macos()?, "11.0");
        // It is merged, not built: the native matrix keeps its six targets.
        assert!(valid.targets.iter().all(|target| !target.is_universal()));
        assert_eq!(
            valid.universal_matrix()["include"][0]["runner"],
            "macos-15-intel"
        );
        // Native evidence from both architectures, for the bundle and for
        // the image.
        assert_eq!(
            universal.asset_names(),
            [
                format!("arcforge-{VERSION}-universal-apple-darwin.zip"),
                format!("arcforge-{VERSION}-universal-apple-darwin.zip.sha256"),
                format!("arcforge-{VERSION}-universal-apple-darwin.x86_64.evidence.json"),
                format!("arcforge-{VERSION}-universal-apple-darwin.aarch64.evidence.json"),
            ]
        );
        assert_eq!(universal.disk_image_asset_names().len(), 4);
        assert_eq!(
            universal.runs_as("x86_64-apple-darwin"),
            "x86_64-apple-darwin"
        );
        assert!(universal.rebuild().contains("package-universal"));

        let original: Value = serde_json::from_slice(bytes)?;
        let refused = |change: &dyn Fn(&mut Value), expected: &str| {
            let mut value = original.clone();
            change(&mut value);
            let error = Manifest::parse(&serde_json::to_vec(&value).unwrap())
                .err()
                .unwrap_or_else(|| panic!("accepted: {expected}"))
                .to_string();
            assert!(error.contains(expected), "{expected}: {error}");
        };
        refused(
            &|value| {
                value.as_object_mut().unwrap().remove("universal");
            },
            "expected exactly these manifest keys",
        );
        refused(
            &|value| value["universal"]["target"] = json!("fat-apple-darwin"),
            "must be named",
        );
        refused(
            &|value| {
                value["universal"]["slices"].as_array_mut().unwrap().pop();
            },
            "exactly the two macOS targets",
        );
        refused(
            &|value| {
                let slice = value["universal"]["slices"][0].clone();
                value["universal"]["slices"]
                    .as_array_mut()
                    .unwrap()
                    .push(slice);
            },
            "exactly the two macOS targets",
        );
        refused(
            &|value| {
                value["universal"]["slices"][0]["target"] = json!("x86_64-unknown-linux-gnu");
            },
            "not a macOS target",
        );
        refused(
            &|value| value["universal"]["slices"][0]["runner"] = json!("macos 15"),
            "invalid universal runner",
        );
        // One architecture that needs a newer macOS.
        refused(
            &|value| {
                let row = value["targets"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|row| row["target"] == "aarch64-apple-darwin")
                    .unwrap();
                row["minimum_macos"] = json!("12.0");
            },
            "LSMinimumSystemVersionByArchitecture",
        );
        Ok(())
    }
}
