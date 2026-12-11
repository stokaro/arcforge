//! The license of each ArcForge crate, as `docs/decisions/licensing.md` sets
//! it: the code for Windows and macOS only is under PolyForm Strict, the
//! rest under MIT, and MIT code does not depend on the other.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::Result;

const MIT: &str = "MIT";
/// Not on the SPDX list, so the manifests use a reference of their own.
pub(crate) const POLYFORM_STRICT: &str = "LicenseRef-PolyForm-Strict-1.0.0";
/// The text of that license, which every package carries.
pub(crate) const POLYFORM_STRICT_TEXT: &str = "licenses/PolyForm-Strict-1.0.0.txt";
/// The crates under it.
const NATIVE: [&str; 4] = [
    "arcforge-platform-macos",
    "arcforge-platform-windows",
    "arcforge-preview-windows",
    "arcforge-quicklook-macos",
];
/// The desktop program starts the shell of its platform.
const DESKTOP: &str = "arcforge";

fn check(metadata: &Value, text: &[u8]) -> Result<BTreeSet<String>> {
    let members = metadata["workspace_members"]
        .as_array()
        .ok_or("metadata has no workspace members")?;
    let mut violations = BTreeSet::new();
    let mut native = BTreeSet::new();
    for package in metadata["packages"]
        .as_array()
        .ok_or("metadata has no packages")?
        .iter()
        .filter(|package| members.contains(&package["id"]))
    {
        let name = package["name"].as_str().ok_or("package has no name")?;
        let license = package["license"].as_str().unwrap_or("none");
        if NATIVE.contains(&name) {
            native.insert(name);
            if license != POLYFORM_STRICT {
                violations.insert(format!("{name}: license {license}, not {POLYFORM_STRICT}"));
            }
            let manifest = package["manifest_path"]
                .as_str()
                .ok_or("package has no manifest path")?;
            let file = Path::new(manifest).with_file_name("LICENSE");
            if fs::read(&file).ok().as_deref() != Some(text) {
                violations.insert(format!(
                    "{name}: {} is not {POLYFORM_STRICT_TEXT}",
                    file.display()
                ));
            }
            continue;
        }
        if license != MIT {
            violations.insert(format!("{name}: license {license}, not {MIT}"));
        }
        for dependency in package["dependencies"]
            .as_array()
            .ok_or("package has no dependency list")?
        {
            let dependency = dependency["name"].as_str().unwrap_or_default();
            if NATIVE.contains(&dependency) && name != DESKTOP {
                violations.insert(format!(
                    "{name} is under {MIT} and depends on {dependency}, which is not"
                ));
            }
        }
    }
    for missing in NATIVE.iter().filter(|name| !native.contains(*name)) {
        violations.insert(format!("{missing}: no such workspace crate"));
    }
    Ok(violations)
}

pub fn run(root: &Path) -> Result<()> {
    let text = fs::read(root.join(POLYFORM_STRICT_TEXT))?;
    let violations = check(&crate::metadata(root, true)?, &text)?;
    if violations.is_empty() {
        println!("Crate licenses pass; no MIT crate but the desktop program needs native code.");
        Ok(())
    } else {
        Err(violations.into_iter().collect::<Vec<_>>().join("\n").into())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The workspace's own metadata, changed by `edit`.
    fn violations(edit: impl Fn(&str, &mut Value)) -> BTreeSet<String> {
        let root = crate::workspace_root().unwrap();
        let text = fs::read(root.join(POLYFORM_STRICT_TEXT)).unwrap();
        let mut metadata = crate::metadata(&root, true).unwrap();
        for package in metadata["packages"].as_array_mut().unwrap() {
            let name = package["name"].as_str().unwrap().to_owned();
            edit(&name, package);
        }
        check(&metadata, &text).unwrap()
    }

    #[test]
    fn every_crate_has_its_license_and_its_text() {
        assert_eq!(violations(|_, _| {}), BTreeSet::new());
        let root = crate::workspace_root().unwrap();
        let metadata = crate::metadata(&root, true).unwrap();
        assert_eq!(check(&metadata, b"other").unwrap().len(), NATIVE.len());
    }

    #[test]
    fn a_wrong_license_and_a_dependency_on_native_code_are_found() {
        let found = violations(|name, package| match name {
            "arcforge-quicklook-macos" => package["license"] = json!(MIT),
            "arcforge-cli" => package["license"] = json!(POLYFORM_STRICT),
            "arcforge-ui-egui" => package["dependencies"]
                .as_array_mut()
                .unwrap()
                .push(json!({"name": "arcforge-platform-macos"})),
            _ => {}
        });
        let found: Vec<_> = found.iter().map(String::as_str).collect();
        assert_eq!(
            found,
            [
                "arcforge-cli: license LicenseRef-PolyForm-Strict-1.0.0, not MIT",
                "arcforge-quicklook-macos: license MIT, not LicenseRef-PolyForm-Strict-1.0.0",
                "arcforge-ui-egui is under MIT and depends on arcforge-platform-macos, which is not",
            ]
        );
    }
}
