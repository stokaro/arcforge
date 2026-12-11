use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::Result;
use crate::variant::Variant;

pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");
const SCHEMA_VERSION: u64 = 2;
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

#[derive(Clone, Debug)]
pub(crate) struct Target {
    pub target: String,
    /// The build variant this bundle delivers; the manifest's rows are the
    /// full one.
    pub variant: Variant,
    pub runner: String,
    pub archive: String,
    /// The command-line tool; ArcForge Unpacker Free has none.
    pub cli: Option<String>,
    pub gui: String,
    /// The installer built beside the bundle: `msi` on Windows (#59).
    pub installer: Option<String>,
    /// On macOS: the oldest system the bundle runs on. The build sets it
    /// as the deployment target and both Info.plist files publish it.
    pub minimum_macos: Option<String>,
}

impl Target {
    /// This target as `variant` delivers it. A sandboxed variant is the
    /// application alone: no command-line tool beside it, no disk image.
    /// ArcForge Unpacker Free has no command-line tool at all.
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
            target.cli = variant
                .has_cli_and_extension()
                .then(|| application.contents("MacOS/arcforge-cli"));
        }
        if variant != Variant::Full {
            target.gui = application.contents("MacOS/arcforge");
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
        format!(
            "rebuild the bundle with `cargo xtask package --target {}{variant}` from this checkout",
            self.target
        )
    }

    pub fn filename(&self) -> String {
        format!("{}.{}", self.stem(), self.archive)
    }

    pub fn evidence_filename(&self) -> String {
        format!("{}.evidence.json", self.stem())
    }

    /// Executables installed next to the GUI: on Linux, the GTK alert
    /// helper (#172), which ArcForge finds beside its own executable.
    pub fn helpers(&self) -> &'static [&'static str] {
        if self.target.contains("linux") {
            &["arcforge-alert-gtk"]
        } else {
            &[]
        }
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
        let mut names = vec![
            self.filename(),
            format!("{}.sha256", self.filename()),
            self.evidence_filename(),
        ];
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

    /// The development disk image of a macOS target: unsigned, as its name
    /// says, so it is never mistaken for the notarized image of #61.
    pub fn disk_image_filename(&self) -> Option<String> {
        self.minimum_macos
            .as_ref()
            .filter(|_| !self.variant.sandboxed())
            .map(|_| format!("{}-unsigned.dmg", self.stem()))
    }

    /// The disk image, its checksum and its native evidence; none for
    /// targets without one.
    pub fn disk_image_asset_names(&self) -> Vec<String> {
        self.disk_image_filename()
            .map(|image| {
                vec![
                    format!("{image}.sha256"),
                    format!("{image}.evidence.json"),
                    image,
                ]
            })
            .unwrap_or_default()
    }

    /// The minimum macOS, for a macOS target.
    pub fn minimum_macos(&self) -> Result<&str> {
        self.minimum_macos
            .as_deref()
            .ok_or_else(|| format!("{} is not a macOS target", self.target).into())
    }
}

pub(crate) struct Manifest {
    pub targets: Vec<Target>,
    pub sha256: String,
}

impl Manifest {
    pub fn load(root: &Path) -> Result<Self> {
        Self::parse(&fs::read(root.join("release/targets.json"))?)
    }

    fn parse(bytes: &[u8]) -> Result<Self> {
        let value: Value = serde_json::from_slice(bytes)?;
        exact_keys(&value, &["schema_version", "targets"])?;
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
                || !runner
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.'))
                || !names.insert(target.to_owned())
            {
                return Err("invalid or duplicate release target/runner".into());
            }
            let (architecture, platform) = target.split_once('-').ok_or("invalid target")?;
            if !matches!(architecture, "x86_64" | "aarch64") {
                return Err(format!("unsupported executable architecture {architecture}").into());
            }
            let (expected, installer) = match platform {
                "unknown-linux-gnu" => (("tar.gz", "arcforge-cli", "arcforge"), None),
                "pc-windows-msvc" => (("zip", "arcforge-cli.exe", "arcforge.exe"), Some("msi")),
                "apple-darwin" => (
                    (
                        "zip",
                        "arcforge-cli",
                        "ArcForge.app/Contents/MacOS/arcforge",
                    ),
                    None,
                ),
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
            });
        }
        Ok(Self {
            targets,
            sha256: format!("{:x}", Sha256::digest(bytes)),
        })
    }

    pub fn target(&self, target: &str) -> Result<&Target> {
        self.targets
            .iter()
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
        value["schema_version"] = json!(1);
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
        for minimum in ["10.15", "11", "11.0.0", "eleven", "", "11.0-beta"] {
            assert!(
                parse(&|value| value["targets"][index]["minimum_macos"] = json!(minimum)).is_err(),
                "{minimum}"
            );
        }
        assert!(parse(&|value| value["targets"][index]["minimum_macos"] = json!("13.5")).is_ok());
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
}
