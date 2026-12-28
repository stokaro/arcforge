//! `cargo xtask forks`: which of ArcForge's changed copies of other projects'
//! crates are behind the newest release upstream.
//!
//! ArcForge builds such crates from `vendor/`, from a fork of stokaro on
//! GitHub, or from the copies in stokaro/uturis. All are found here, not
//! listed, so a new one cannot be left out.
//! The rules for bringing one up to date are in
//! `docs/development.md#keeping-forks-current`. The command reads the
//! crates.io index, so it needs network access and is not part of
//! `cargo xtask check`; CI runs it once a week.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::Result;
use crate::crates_io::{download, index_path};

const VENDOR: &str = "vendor";
const FORK_HOST: &str = "git+https://github.com/stokaro/";
/// What a copy has before the name of its upstream.
const PREFIXES: [&str; 2] = ["arcforge-", "uturis-"];
/// The crates that name this repository as theirs are no copies.
const OWN: &str = "https://github.com/stokaro/uturis";
/// Copies that are known to be behind, by the start of their place, and the
/// issue that brings them up to date. They do not fail the command.
const PLANNED: &[(&str, u32)] = &[];

/// A changed copy, by the name and version of the release it is based on.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Fork {
    upstream: String,
    base: String,
    place: String,
}

pub fn run(root: &Path) -> Result<()> {
    let mut forks = vendored(root)?;
    forks.extend(from_git(&crate::metadata(root, true)?)?);
    forks.sort();
    let mut behind = Vec::new();
    let mut planned = BTreeSet::new();
    for fork in &forks {
        let index = download(&format!(
            "https://index.crates.io/{}",
            index_path(&fork.upstream)
        ))?
        .ok_or_else(|| format!("crates.io has no {}", fork.upstream))?;
        let newest = newest_release(&String::from_utf8_lossy(&index))
            .ok_or_else(|| format!("crates.io has no release of {}", fork.upstream))?;
        let line = format!(
            "{} {} ({}): newest {newest}",
            fork.upstream, fork.base, fork.place
        );
        if number(&fork.base) >= number(&newest) {
            println!("current  {line}");
        } else if let Some(issue) = planned_in(PLANNED, &fork.place) {
            println!("planned  {line}, #{issue}");
            planned.insert(issue);
        } else {
            println!("behind   {line}");
            behind.push(fork.upstream.as_str());
        }
    }
    if let Some((place, issue)) = PLANNED.iter().find(|(_, issue)| !planned.contains(issue)) {
        return Err(format!(
            "{place} is current; remove it and #{issue} from PLANNED in xtask/src/forks.rs"
        )
        .into());
    }
    if behind.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} of {} forks are behind upstream: {}; see docs/development.md#keeping-forks-current",
        behind.len(),
        forks.len(),
        behind.join(", ")
    )
    .into())
}

fn planned_in(planned: &[(&str, u32)], place: &str) -> Option<u32> {
    planned
        .iter()
        .find(|(start, _)| place.starts_with(start))
        .map(|&(_, issue)| issue)
}

/// The crates of `vendor/`, at most one folder deeper than it.
fn vendored(root: &Path) -> Result<Vec<Fork>> {
    let mut forks = Vec::new();
    for folder in folders(&root.join(VENDOR))? {
        if folder.join("Cargo.toml").is_file() {
            forks.push(vendored_crate(root, &folder)?);
            continue;
        }
        let nested = folders(&folder)?;
        if nested.is_empty() {
            return Err(format!("{} holds no crate", folder.display()).into());
        }
        for folder in nested {
            forks.push(vendored_crate(root, &folder)?);
        }
    }
    Ok(forks)
}

fn folders(parent: &Path) -> Result<Vec<PathBuf>> {
    let mut folders = Vec::new();
    for entry in fs::read_dir(parent)? {
        let path = entry?.path();
        if path.is_dir() {
            folders.push(path);
        }
    }
    folders.sort();
    Ok(folders)
}

/// The release a vendored crate is based on. `Cargo.toml.orig` stays as
/// upstream published it, but may take its version from upstream's
/// workspace; `Cargo.toml` always has one.
fn vendored_crate(root: &Path, folder: &Path) -> Result<Fork> {
    let manifest = fs::read_to_string(folder.join("Cargo.toml"))
        .map_err(|error| format!("{}: {error}", folder.join("Cargo.toml").display()))?;
    let original = fs::read_to_string(folder.join("Cargo.toml.orig")).unwrap_or_default();
    let field = |name| package_field(&original, name).or_else(|| package_field(&manifest, name));
    let missing = |name| format!("{} has no package {name}", folder.display());
    Ok(Fork {
        upstream: field("name").ok_or_else(|| missing("name"))?,
        base: field("version").ok_or_else(|| missing("version"))?,
        place: folder
            .strip_prefix(root)
            .unwrap_or(folder)
            .to_string_lossy()
            .replace('\\', "/"),
    })
}

/// A string field of a manifest's `[package]` table.
fn package_field(manifest: &str, name: &str) -> Option<String> {
    manifest
        .lines()
        .skip_while(|line| line.trim() != "[package]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .find(|(key, _)| key.trim() == name)
        .and_then(|(_, value)| value.trim().strip_prefix('"')?.split_once('"'))
        .map(|(value, _)| value.to_owned())
}

/// The crates that the workspace builds from stokaro's repositories.
fn from_git(metadata: &Value) -> Result<Vec<Fork>> {
    let packages = metadata["packages"]
        .as_array()
        .ok_or("metadata has no packages")?;
    let mut forks = Vec::new();
    for package in packages {
        let Some(source) = package["source"].as_str() else {
            continue;
        };
        let Some(repository) = source.strip_prefix(FORK_HOST) else {
            continue;
        };
        if package["repository"] == OWN {
            continue;
        }
        let end = repository.find(['?', '#']).unwrap_or(repository.len());
        let repository = &repository[..end];
        let name = package["name"].as_str().ok_or("package has no name")?;
        let version = package["version"]
            .as_str()
            .ok_or("package has no version")?;
        // A fork can need a new package version before upstream releases
        // the next patch. Keep comparing against the source it was built on.
        let base = match package.pointer("/metadata/arcforge/upstream-version") {
            Some(value) => value
                .as_str()
                .filter(|base| number(base).is_some())
                .ok_or_else(|| format!("{name} has an invalid upstream-version: {value}"))?,
            None => version,
        };
        forks.push(Fork {
            upstream: upstream_name(name).to_owned(),
            base: base.to_owned(),
            place: format!("stokaro/{repository}"),
        });
    }
    Ok(forks)
}

/// The name on crates.io of the crate that a copy was made from.
fn upstream_name(name: &str) -> &str {
    PREFIXES
        .iter()
        .find_map(|prefix| name.strip_prefix(prefix))
        .unwrap_or(name)
}

/// The highest version in a crate's index file, without prereleases and
/// yanked versions.
fn newest_release(index: &str) -> Option<String> {
    index
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|entry| entry["yanked"] != true)
        .filter_map(|entry| entry["vers"].as_str().map(str::to_owned))
        .filter(|version| number(version).is_some())
        .max_by_key(|version| number(version))
}

/// The three numbers of a release; a prerelease has none. What follows `+`
/// does not count.
fn number(version: &str) -> Option<[u64; 3]> {
    let mut parts = version
        .split('+')
        .next()?
        .split('.')
        .map(|part| part.parse().ok());
    let number = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_release_is_neither_yanked_nor_a_prerelease() {
        let index = r#"{"name":"a","vers":"0.9.0","yanked":false}
{"name":"a","vers":"0.10.1+b2","yanked":false}
{"name":"a","vers":"0.10.2","yanked":true}
{"name":"a","vers":"0.11.0-beta.5","yanked":false}
{"name":"a","vers":"0.10.0","yanked":false}
"#;
        assert_eq!(newest_release(index).as_deref(), Some("0.10.1+b2"));
        assert_eq!(newest_release(""), None);
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(number("9.8.2") < number("9.10.1+arcforge"));
        assert_eq!(number("0.27.0+arcforge"), number("0.27.0"));
        assert_eq!(number("0.31.0-beta.5"), None);
        assert_eq!(number("1.2"), None);
    }

    #[test]
    fn a_planned_update_covers_its_place_only() {
        let planned = [("vendor/pdf/", 7)];
        assert_eq!(planned_in(&planned, "vendor/pdf/fonts"), Some(7));
        assert_eq!(planned_in(&planned, "vendor/pdfs"), None);
        assert_eq!(planned_in(&planned, "stokaro/rars"), None);
    }

    #[test]
    fn a_manifest_field_is_read_from_the_package_table_only() {
        let manifest = "[workspace]\nversion = \"9.9.9\"\n\n[package]\nname = \"zip\"\nversion.workspace = true\n\n[dependencies.x]\nversion = \"1.0.0\"\n";
        assert_eq!(package_field(manifest, "name").as_deref(), Some("zip"));
        assert_eq!(package_field(manifest, "version"), None);
    }

    #[test]
    fn a_fork_only_patch_does_not_hide_the_next_upstream_release() {
        let mut metadata = serde_json::json!({"packages": [{
            "name": "arcforge-rars", "version": "0.13.7+arcforge",
            "source": "git+https://github.com/stokaro/rars?rev=abcd#abcd",
            "metadata": {"arcforge": {"upstream-version": "0.13.6"}}
        }]});
        let forks = from_git(&metadata).unwrap();
        assert_eq!(forks[0].base, "0.13.6");
        assert!(number(&forks[0].base) < number("0.13.7"));

        metadata["packages"][0]["metadata"]["arcforge"]["upstream-version"] = "typo".into();
        assert!(from_git(&metadata).is_err());
    }

    #[test]
    fn git_forks_go_by_the_upstream_name() {
        let metadata = serde_json::json!({"packages": [
            {"name": "arcforge-rars", "version": "0.13.6+arcforge",
             "source": "git+https://github.com/stokaro/rars?rev=62dd#62dd"},
            {"name": "uturis-base", "version": "0.0.0",
             "repository": "https://github.com/stokaro/uturis",
             "source": "git+https://github.com/stokaro/uturis?rev=4a28#4a28"},
            {"name": "uturis-hayro", "version": "0.10.0",
             "repository": "https://github.com/LaurenzV/hayro",
             "source": "git+https://github.com/stokaro/uturis?rev=4a28#4a28"},
            {"name": "serde", "version": "1.0.0",
             "source": "registry+https://github.com/rust-lang/crates.io-index"},
            {"name": "arcforge-core", "version": "0.2.0-dev", "source": null},
        ]});
        assert_eq!(
            from_git(&metadata).unwrap(),
            [
                Fork {
                    upstream: "rars".into(),
                    base: "0.13.6+arcforge".into(),
                    place: "stokaro/rars".into(),
                },
                Fork {
                    upstream: "hayro".into(),
                    base: "0.10.0".into(),
                    place: "stokaro/uturis".into(),
                }
            ]
        );
    }

    /// The links would lead to another state of Uturis than the one that is
    /// built.
    #[test]
    fn every_place_names_the_same_commit_of_uturis() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let commits = |file: &str, before: &str| {
            let text = fs::read_to_string(root.join(file)).unwrap();
            let after = text.split(before).skip(1);
            let commits = after.map(|it| it.chars().take(40).collect::<String>());
            let commits: BTreeSet<_> = commits.collect();
            assert!(!commits.is_empty(), "{file}");
            commits
        };
        let pin = "stokaro/uturis\", rev = \"";
        let link = "stokaro/uturis/blob/";
        let built = commits("Cargo.toml", pin);
        assert_eq!(built.len(), 1, "{built:?}");
        for (file, before) in [
            ("research/documents-debug-media/Cargo.toml", pin),
            ("docs/reference/pdf-renderer.md", link),
            ("THIRD_PARTY_NOTICES.md", link),
        ] {
            assert_eq!(commits(file, before), built, "{file}");
        }
    }

    #[test]
    fn every_vendored_crate_names_its_release() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let forks = vendored(root).unwrap();
        for name in ["zip", "lzma-rust2", "eframe"] {
            assert!(forks.iter().any(|fork| fork.upstream == name), "{name}");
        }
        for fork in forks {
            assert!(
                !PREFIXES
                    .iter()
                    .any(|prefix| fork.upstream.starts_with(prefix)),
                "{fork:?}"
            );
            assert!(number(&fork.base).is_some(), "{fork:?}");
        }
    }
}
