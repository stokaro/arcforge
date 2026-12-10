//! The published desktop baselines: where each release target was tested.
//!
//! `release/tested-baselines.json` lists each tested system and desktop
//! session, the display scales used, and the evidence for each kind of
//! check. `check` validates it against the release target manifest and the
//! files in the repository, and requires the generated page in
//! `docs/verification/tested-baselines.md` to match; `sync` rewrites it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path};

use serde_json::Value;

use crate::Result;
use crate::release::Manifest;

const SOURCE: &str = "release/tested-baselines.json";
const PAGE: &str = "docs/verification/tested-baselines.md";
const SCHEMA_VERSION: u64 = 1;

/// The kinds of check a configuration can cite, with their labels.
const CHECKS: [(&str, &str); 10] = [
    ("keyboard", "Keyboard"),
    ("accessibility-tree", "Accessibility tree"),
    ("announcements", "Announcements"),
    ("screen-reader-speech", "Screen reader speech"),
    ("ime", "IME"),
    ("dead-keys", "Dead keys"),
    ("hidpi", "HiDPI"),
    ("monitor-move", "Monitor move"),
    ("native-dialogs", "Native dialogs"),
    ("package", "Package"),
];

#[derive(Debug)]
struct Configuration {
    target: String,
    os: String,
    version: String,
    build: Option<String>,
    desktop: String,
    session: String,
    scales: Vec<f64>,
    /// Each check, in [`CHECKS`] order, with its evidence paths.
    checks: Vec<(&'static str, Vec<String>)>,
}

impl Configuration {
    fn system(&self) -> String {
        match &self.build {
            Some(build) => format!("{} {} ({build})", self.os, self.version),
            None => format!("{} {}", self.os, self.version),
        }
    }
}

#[derive(Debug)]
struct Blocker {
    issue: u64,
    summary: String,
    targets: Vec<String>,
}

#[derive(Debug)]
struct Baselines {
    configurations: Vec<Configuration>,
    blockers: Vec<Blocker>,
}

pub fn check(root: &Path) -> Result<()> {
    let expected = render(&load(root)?);
    let actual = fs::read_to_string(root.join(PAGE)).unwrap_or_default();
    if actual != expected {
        return Err(
            format!("{PAGE} does not match {SOURCE}; run cargo xtask baselines-sync").into(),
        );
    }
    println!("baselines: {SOURCE} and {PAGE} are consistent");
    Ok(())
}

pub fn sync(root: &Path) -> Result<()> {
    fs::write(root.join(PAGE), render(&load(root)?))?;
    println!("baselines: wrote {PAGE}");
    Ok(())
}

fn load(root: &Path) -> Result<Baselines> {
    let manifest = Manifest::load(root)?;
    parse(&fs::read(root.join(SOURCE))?, &manifest, &|path| {
        root.join(path).is_file()
    })
}

fn parse(bytes: &[u8], manifest: &Manifest, exists: &dyn Fn(&str) -> bool) -> Result<Baselines> {
    let value: Value = serde_json::from_slice(bytes)?;
    keys(
        &value,
        &["schema_version", "configurations", "blockers"],
        &[],
    )?;
    if value["schema_version"] != SCHEMA_VERSION {
        return Err(format!("unsupported {SOURCE} schema").into());
    }
    let mut configurations = Vec::new();
    let mut seen = BTreeSet::new();
    for row in array(&value, "configurations")? {
        let configuration = configuration(row, manifest, exists)?;
        let identity = format!(
            "{} {} {} {} {}",
            configuration.target,
            configuration.os,
            configuration.version,
            configuration.desktop,
            configuration.session
        );
        if !seen.insert(identity.clone()) {
            return Err(format!("duplicate tested configuration: {identity}").into());
        }
        configurations.push(configuration);
    }
    for target in &manifest.targets {
        if !configurations.iter().any(|row| row.target == target.target) {
            return Err(
                format!("{SOURCE} has no tested configuration for {}", target.target).into(),
            );
        }
    }
    let mut blockers = Vec::new();
    for row in array(&value, "blockers")? {
        keys(row, &["issue", "summary", "targets"], &[])?;
        let issue = row["issue"]
            .as_u64()
            .filter(|issue| *issue > 0)
            .ok_or("blocker issue must be a positive issue number")?;
        let summary = string(row, "summary")?;
        if !summary.ends_with('.') || summary.contains('\n') || summary.contains('|') {
            return Err(format!(
                "blocker #{issue} summary must be one sentence line ending in a period"
            )
            .into());
        }
        let mut targets = Vec::new();
        for target in array(row, "targets")? {
            let target = target.as_str().ok_or("blocker targets must be strings")?;
            manifest.target(target)?;
            if targets.iter().any(|known| known == target) {
                return Err(format!("blocker #{issue} lists {target} twice").into());
            }
            targets.push(target.to_owned());
        }
        if targets.is_empty() {
            return Err(format!("blocker #{issue} names no target").into());
        }
        blockers.push(Blocker {
            issue,
            summary: summary.to_owned(),
            targets,
        });
    }
    Ok(Baselines {
        configurations,
        blockers,
    })
}

fn configuration(
    row: &Value,
    manifest: &Manifest,
    exists: &dyn Fn(&str) -> bool,
) -> Result<Configuration> {
    keys(
        row,
        &[
            "target", "os", "version", "desktop", "session", "scales", "checks",
        ],
        &["build"],
    )?;
    let target = manifest.target(string(row, "target")?)?;
    let os = string(row, "os")?;
    let version = string(row, "version")?;
    let parsed = dotted(version).ok_or_else(|| format!("invalid {os} version {version:?}"))?;
    let session = string(row, "session")?;
    let platform = target
        .target
        .split_once('-')
        .map_or("", |(_, platform)| platform);
    let (os_matches, sessions): (bool, &[&str]) = match platform {
        "apple-darwin" => (os == "macOS", &["aqua"]),
        "pc-windows-msvc" => (os.starts_with("Windows "), &["win32"]),
        _ => (
            os != "macOS" && !os.starts_with("Windows"),
            &["x11", "wayland"],
        ),
    };
    if !os_matches || !sessions.contains(&session) {
        return Err(format!("{os} with a {session} session cannot run {}", target.target).into());
    }
    if let Some(minimum) = &target.minimum_macos
        && dotted(minimum).is_none_or(|minimum| parsed < minimum)
    {
        return Err(format!(
            "{} was tested on macOS {version}, older than its minimum {minimum}",
            target.target
        )
        .into());
    }
    let build = match row.get("build") {
        Some(_) => Some(string(row, "build")?.to_owned()),
        None => None,
    };
    let scales: Vec<f64> = array(row, "scales")?
        .iter()
        .map(|scale| scale.as_f64().filter(|scale| (0.5..=4.0).contains(scale)))
        .collect::<Option<_>>()
        .ok_or("scales must be display scale factors from 0.5 to 4")?;
    if scales.is_empty() || scales.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err("scales must be a nonempty ascending list".into());
    }
    let named = row["checks"]
        .as_object()
        .filter(|checks| !checks.is_empty())
        .ok_or("checks must name at least one kind of check")?;
    if let Some(unknown) = named
        .keys()
        .find(|name| !CHECKS.iter().any(|(known, _)| known == name))
    {
        return Err(format!("unknown check {unknown:?}").into());
    }
    let mut checks = Vec::new();
    for (name, _) in CHECKS {
        let Some(paths) = named.get(name) else {
            continue;
        };
        let paths: Vec<String> = paths
            .as_array()
            .filter(|paths| !paths.is_empty())
            .ok_or_else(|| format!("{name} needs at least one evidence path"))?
            .iter()
            .map(|path| path.as_str().map(str::to_owned))
            .collect::<Option<_>>()
            .ok_or_else(|| format!("{name} evidence must be repository paths"))?;
        for path in &paths {
            let file = path.split_once('#').map_or(path.as_str(), |(file, _)| file);
            let relative = Path::new(file);
            if file.is_empty()
                || !relative
                    .components()
                    .all(|component| matches!(component, Component::Normal(_)))
                || !exists(file)
            {
                return Err(
                    format!("{name} evidence {path:?} is not a file in the repository").into(),
                );
            }
        }
        checks.push((name, paths));
    }
    Ok(Configuration {
        target: target.target.clone(),
        os: os.to_owned(),
        version: version.to_owned(),
        build,
        desktop: string(row, "desktop")?.to_owned(),
        session: session.to_owned(),
        scales,
        checks,
    })
}

/// A version of two to four dot-separated numbers.
fn dotted(text: &str) -> Option<Vec<u32>> {
    let parts: Vec<u32> = text
        .split('.')
        .map(|part| {
            (!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
                .then(|| part.parse().ok())
                .flatten()
        })
        .collect::<Option<_>>()?;
    (2..=4).contains(&parts.len()).then_some(parts)
}

fn keys(value: &Value, required: &[&str], optional: &[&str]) -> Result<()> {
    let object = value.as_object().ok_or("expected a JSON object")?;
    if required.iter().any(|key| !object.contains_key(*key))
        || object
            .keys()
            .any(|key| !required.contains(&key.as_str()) && !optional.contains(&key.as_str()))
    {
        return Err(format!(
            "expected the keys {} and optionally {}",
            required.join(", "),
            if optional.is_empty() {
                "none".to_owned()
            } else {
                optional.join(", ")
            }
        )
        .into());
    }
    Ok(())
}

fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .filter(|text| !text.trim().is_empty() && !text.contains('|') && !text.contains('\n'))
        .ok_or_else(|| format!("{key} must be a nonempty single-line string").into())
}

fn array<'a>(value: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    value[key]
        .as_array()
        .ok_or_else(|| format!("{key} must be an array").into())
}

fn scale(scale: f64) -> String {
    format!("{}×", (scale * 100.0).round() / 100.0)
}

fn render(baselines: &Baselines) -> String {
    let mut page = String::from(
        "# Tested desktop baselines\n\n\
         <!-- Generated by `cargo xtask baselines-sync` from release/tested-baselines.json. Edit that file instead. -->\n\n\
         The [release target manifest](../../release/targets.json) lists what ArcForge is built for. \
         This page lists the systems and desktop sessions where each target's desktop behavior was \
         exercised, the display scales used, and the evidence for each kind of check. A target built \
         for an older system than the oldest one listed here is untested there. \
         `cargo xtask check` validates the [source file](../../release/tested-baselines.json) and \
         requires this page to match it.\n\n\
         ## Oldest tested systems\n\n\
         | Target | Oldest tested system | Desktop sessions |\n\
         | --- | --- | --- |\n",
    );
    let mut by_target: BTreeMap<&str, Vec<&Configuration>> = BTreeMap::new();
    for row in &baselines.configurations {
        by_target.entry(&row.target).or_default().push(row);
    }
    for (target, rows) in &by_target {
        // The oldest version of each operating system, in first-listed order.
        let mut oldest: Vec<&Configuration> = Vec::new();
        for row in rows {
            match oldest.iter_mut().find(|known| known.os == row.os) {
                Some(known) if dotted(&row.version) < dotted(&known.version) => *known = row,
                Some(_) => {}
                None => oldest.push(row),
            }
        }
        let systems: Vec<String> = oldest.iter().map(|row| row.system()).collect();
        let mut sessions: Vec<String> = Vec::new();
        for row in rows {
            let session = format!("{} ({})", row.desktop, session_label(&row.session));
            if !sessions.contains(&session) {
                sessions.push(session);
            }
        }
        page.push_str(&format!(
            "| `{target}` | {} | {} |\n",
            systems.join(", "),
            sessions.join(", ")
        ));
    }
    page.push_str(
        "\n## Tested configurations\n\n\
         | Target | System | Desktop | Scales | Checks with evidence |\n\
         | --- | --- | --- | --- | --- |\n",
    );
    for (target, rows) in &by_target {
        for row in rows {
            let checks: Vec<String> = row
                .checks
                .iter()
                .map(|(name, paths)| {
                    let label = CHECKS
                        .iter()
                        .find(|(known, _)| known == name)
                        .map_or(*name, |(_, label)| label);
                    let mut text = format!("[{label}](../../{})", paths[0]);
                    if paths.len() > 1 {
                        let more: Vec<String> = paths[1..]
                            .iter()
                            .enumerate()
                            .map(|(index, path)| format!("[{}](../../{path})", index + 2))
                            .collect();
                        text.push_str(&format!(" ({})", more.join(", ")));
                    }
                    text
                })
                .collect();
            let scales: Vec<String> = row.scales.iter().copied().map(scale).collect();
            page.push_str(&format!(
                "| `{target}` | {} | {} ({}) | {} | {} |\n",
                row.system(),
                row.desktop,
                session_label(&row.session),
                scales.join(", "),
                checks.join(" · ")
            ));
        }
    }
    page.push_str("\n## Unresolved blockers\n\n");
    if baselines.blockers.is_empty() {
        page.push_str("None recorded.\n");
    }
    for blocker in &baselines.blockers {
        let targets: Vec<String> = blocker
            .targets
            .iter()
            .map(|target| format!("`{target}`"))
            .collect();
        page.push_str(&format!(
            "- [#{issue}](https://github.com/stokaro/arcforge/issues/{issue}): {} Targets: {}.\n",
            blocker.summary,
            targets.join(", "),
            issue = blocker.issue
        ));
    }
    page
}

fn session_label(session: &str) -> &str {
    match session {
        "aqua" => "AppKit",
        "win32" => "Win32",
        "x11" => "X11",
        "wayland" => "Wayland",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn manifest() -> Manifest {
        Manifest::load(&crate::workspace_root().unwrap()).unwrap()
    }

    fn valid() -> Value {
        let targets = manifest().targets;
        let configurations: Vec<Value> = targets
            .iter()
            .map(|target| {
                let (os, version, session) = match target.target.split_once('-').unwrap().1 {
                    "apple-darwin" => ("macOS", "15.8.2", "aqua"),
                    "pc-windows-msvc" => ("Windows 11", "10.0.26200", "win32"),
                    _ => ("Ubuntu", "24.04.5", "wayland"),
                };
                json!({
                    "target": target.target, "os": os, "version": version,
                    "desktop": "Desktop", "session": session, "scales": [1.0, 2.0],
                    "checks": {"keyboard": ["screenshots/README.md#topic"]}
                })
            })
            .collect();
        json!({
            "schema_version": 1,
            "configurations": configurations,
            "blockers": [{"issue": 41, "summary": "Speech is unverified.", "targets": [targets[0].target]}]
        })
    }

    fn parse_value(value: &Value) -> Result<Baselines> {
        parse(&serde_json::to_vec(value).unwrap(), &manifest(), &|path| {
            path == "screenshots/README.md"
        })
    }

    #[test]
    fn the_committed_baselines_and_page_are_consistent() -> Result<()> {
        check(&crate::workspace_root()?)
    }

    #[test]
    fn every_target_needs_a_tested_configuration() {
        assert!(parse_value(&valid()).is_ok());
        let mut value = valid();
        value["configurations"].as_array_mut().unwrap().pop();
        assert!(parse_value(&value).is_err());
        let mut value = valid();
        let first = value["configurations"][0].clone();
        value["configurations"].as_array_mut().unwrap().push(first);
        assert!(parse_value(&value).is_err(), "duplicate configuration");
    }

    #[test]
    fn configurations_must_fit_their_target_and_cite_real_evidence() {
        let mac = manifest()
            .targets
            .iter()
            .position(|target| target.target.ends_with("-apple-darwin"))
            .unwrap();
        let linux = manifest()
            .targets
            .iter()
            .position(|target| target.target.ends_with("-linux-gnu"))
            .unwrap();
        let rejected = |index: usize, key: &str, change: Value| {
            let mut value = valid();
            value["configurations"][index][key] = change;
            parse_value(&value).is_err()
        };
        // Older than the bundle's minimum macOS, or the wrong system.
        assert!(rejected(mac, "version", json!("10.15")));
        assert!(rejected(mac, "os", json!("Ubuntu")));
        assert!(rejected(mac, "session", json!("x11")));
        assert!(rejected(linux, "os", json!("Windows 11")));
        assert!(rejected(linux, "session", json!("win32")));
        for version in ["24", "24.04.5.1.2", "24.x", ""] {
            assert!(rejected(linux, "version", json!(version)), "{version}");
        }
        assert!(rejected(linux, "scales", json!([])));
        assert!(rejected(linux, "scales", json!([2.0, 1.0])));
        assert!(rejected(linux, "scales", json!([8.0])));
        assert!(rejected(linux, "checks", json!({})));
        assert!(rejected(
            linux,
            "checks",
            json!({"speech": ["screenshots/README.md"]})
        ));
        assert!(rejected(linux, "checks", json!({"keyboard": []})));
        assert!(rejected(
            linux,
            "checks",
            json!({"keyboard": ["screenshots/missing.md"]})
        ));
        assert!(rejected(
            linux,
            "checks",
            json!({"keyboard": ["../screenshots/README.md"]})
        ));
        assert!(rejected(
            linux,
            "checks",
            json!({"keyboard": ["/screenshots/README.md"]})
        ));
        assert!(rejected(linux, "desktop", json!("GNOME | Plasma")));
        assert!(rejected(linux, "extra", json!(true)));
        let mut value = valid();
        value["configurations"][linux]["build"] = json!("noble");
        assert!(parse_value(&value).is_ok());
    }

    #[test]
    fn blockers_name_an_issue_and_known_targets() {
        let rejected = |key: &str, change: Value| {
            let mut value = valid();
            value["blockers"][0][key] = change;
            parse_value(&value).is_err()
        };
        assert!(rejected("issue", json!(0)));
        assert!(rejected("summary", json!("No period")));
        assert!(rejected("targets", json!([])));
        assert!(rejected("targets", json!(["riscv64gc-unknown-linux-gnu"])));
        let target = manifest().targets[0].target.clone();
        assert!(rejected("targets", json!([target, target])));
    }

    #[test]
    fn the_page_lists_the_oldest_system_and_each_check() -> Result<()> {
        let targets = manifest().targets;
        let mac = targets
            .iter()
            .position(|target| target.target.ends_with("-apple-darwin"))
            .unwrap();
        let mut value = valid();
        let mut older = value["configurations"][mac].clone();
        older["version"] = json!("15.7.9");
        older["checks"] = json!({"ime": ["screenshots/README.md"], "keyboard": ["screenshots/README.md", "screenshots/README.md#second"]});
        value["configurations"].as_array_mut().unwrap().push(older);
        let page = render(&parse_value(&value)?);
        let target = &targets[mac].target;
        assert!(
            page.contains(&format!("| `{target}` | macOS 15.7.9 | Desktop (AppKit) |")),
            "{page}"
        );
        // Checks follow the fixed order, whatever the JSON order.
        assert!(page.contains(
            "[Keyboard](../../screenshots/README.md) ([2](../../screenshots/README.md#second)) · [IME](../../screenshots/README.md)"
        ), "{page}");
        assert!(page.contains("| 1×, 2× |"), "{page}");
        assert!(page.contains(
            "- [#41](https://github.com/stokaro/arcforge/issues/41): Speech is unverified. Targets:"
        ));
        Ok(())
    }
}
