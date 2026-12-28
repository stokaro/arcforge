// Copyright (c) 2026 ArtCraft Team and the PhotoCraft contributors
// Copyright (c) 2026 ArcForge contributors
// SPDX-License-Identifier: MIT
// Adapted from PhotoCraft 71f0d7483eb9ec56f483a2a4dbd13c2e6a0f65af,
// xtask/src/layers.rs: metadata/model separation and explicit layer rules.
// This smaller implementation also checks transitive dependencies and keeps the
// CLI subject to the headless rule. See licenses/artcraft-photocraft-MIT.txt.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

use serde_json::Value;

use crate::Result;

#[derive(Debug)]
struct Package {
    name: String,
    declared: Vec<String>,
    winui: bool,
    edges: Vec<String>,
}

#[derive(Debug)]
struct Graph {
    packages: BTreeMap<String, Package>,
    members: BTreeSet<String>,
}

fn layer(name: &str) -> Option<i8> {
    match name {
        "arcforge-asar"
        | "arcforge-form"
        | "arcforge-platform-fs"
        | "arcforge-quantum"
        | "arcforge-save-name"
        | "arcforge-sfx" => Some(-1),
        "arcforge-core" => Some(0),
        "arcforge-ui-egui"
        | "arcforge-platform-macos"
        | "arcforge-platform-windows"
        | "arcforge-platform-linux"
        | "arcforge-alert-gtk"
        | "arcforge-quicklook-macos"
        | "arcforge-spotlight-macos"
        | "arcforge-share-macos"
        | "arcforge-store-macos"
        | "arcforge-preview-windows"
        | "arcforge-sdk"
        | "arcforge-cli" => Some(1),
        "arcforge" | "arcforge-ffi" | "arcforge-shortcuts-macos" => Some(2),
        "xtask" => Some(3),
        _ => None,
    }
}

/// The core, the CLI and the libraries other programs build on (#397).
fn headless(name: &str) -> bool {
    matches!(
        name,
        "arcforge-core" | "arcforge-cli" | "arcforge-sfx" | "arcforge-sdk" | "arcforge-ffi"
    )
}

/// The libraries for pictures and PDF pages, which only the desktop crates use.
/// They are Git dependencies, so a crate that goes to crates.io cannot have
/// them either.
fn is_viewer(name: &str) -> bool {
    name.starts_with("uturis-")
}

/// The crates that may use [`is_viewer`] libraries.
fn is_desktop(name: &str) -> bool {
    matches!(
        name,
        "arcforge"
            | "arcforge-ui-egui"
            | "arcforge-platform-macos"
            | "arcforge-platform-windows"
            | "arcforge-platform-linux"
            | "arcforge-quicklook-macos"
            | "arcforge-preview-windows"
    )
}

fn is_ui(name: &str) -> bool {
    matches!(
        name,
        "egui" | "eframe" | "winit" | "rfd" | "gtk4" | "libadwaita" | "smithay-clipboard"
    ) || name.starts_with("egui_")
        || name.starts_with("gdk4")
        || name.starts_with("gtk4")
        || matches!(
            name,
            "arcforge-ui-egui"
                | "arcforge-platform-macos"
                | "arcforge-platform-windows"
                | "arcforge-platform-linux"
                | "arcforge-alert-gtk"
                | "arcforge-quicklook-macos"
                | "arcforge-share-macos"
                | "arcforge-preview-windows"
                | "objc2-app-kit"
        )
}

fn parse(metadata: &Value) -> Result<Graph> {
    let mut packages = BTreeMap::new();
    for package in metadata["packages"]
        .as_array()
        .ok_or("metadata has no packages")?
    {
        let id = package["id"].as_str().ok_or("package has no id")?;
        let name = package["name"].as_str().ok_or("package has no name")?;
        let declared = package["dependencies"]
            .as_array()
            .ok_or("package has no dependency list")?
            .iter()
            .map(|dependency| {
                dependency["name"]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "dependency has no package name".into())
            })
            .collect::<Result<Vec<_>>>()?;
        // WinUI projections are generated in the platform adapter. The
        // COM support crates also serve ordinary Win32 callers, so check
        // their XAML aliases separately from dedicated SDK packages.
        let winui = package["dependencies"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|dep| {
                let name = dep["name"].as_str().unwrap_or_default();
                matches!(
                    name,
                    "windows-app-sdk" | "windows-appsdk" | "winui" | "winui3"
                ) || name.starts_with("winui-")
                    || dep["rename"]
                        .as_str()
                        .is_some_and(|alias| alias.starts_with("xaml-"))
            });
        packages.insert(
            id.to_owned(),
            Package {
                name: name.to_owned(),
                declared,
                winui,
                edges: Vec::new(),
            },
        );
    }
    let members = metadata["workspace_members"]
        .as_array()
        .ok_or("metadata has no workspace members")?
        .iter()
        .map(|id| {
            id.as_str()
                .map(str::to_owned)
                .ok_or_else(|| "invalid workspace member id".into())
        })
        .collect::<Result<BTreeSet<_>>>()?;
    for member in &members {
        if !packages.contains_key(member) {
            return Err(format!("workspace member {member} is missing from metadata").into());
        }
    }

    let nodes = metadata["resolve"]["nodes"]
        .as_array()
        .ok_or("full dependency resolution is required; do not use --no-deps")?;
    let mut resolved = BTreeSet::new();
    for node in nodes {
        let id = node["id"].as_str().ok_or("resolve node has no id")?;
        let mut edges = Vec::new();
        for dependency in node["deps"].as_array().ok_or("resolve node has no deps")? {
            // Intentionally retain all normal/build/dev and target-conditioned
            // edges. `pkg`, not the rename in `name`, identifies the package.
            let dependency_id = dependency["pkg"]
                .as_str()
                .ok_or("resolved dependency has no pkg")?;
            if !packages.contains_key(dependency_id) {
                return Err(
                    format!("resolved dependency {dependency_id} has no package metadata").into(),
                );
            }
            edges.push(dependency_id.to_owned());
        }
        packages
            .get_mut(id)
            .ok_or("resolve node has no package metadata")?
            .edges = edges;
        resolved.insert(id);
    }
    if members.iter().any(|id| !resolved.contains(id.as_str())) {
        return Err("a workspace member is absent from the resolved dependency graph".into());
    }
    Ok(Graph { packages, members })
}

fn check(graph: &Graph) -> BTreeSet<String> {
    let mut violations = BTreeSet::new();
    let member_names: BTreeSet<&str> = graph
        .members
        .iter()
        .map(|id| graph.packages[id].name.as_str())
        .collect();
    for id in &graph.members {
        let package = &graph.packages[id];
        let Some(from) = layer(&package.name) else {
            violations.insert(format!(
                "{}: register the new workspace crate in xtask/src/layers.rs",
                package.name
            ));
            continue;
        };
        if package.winui && package.name != "arcforge-platform-windows" {
            violations.insert(format!(
                "{}: only arcforge-platform-windows may use the WinUI bindings",
                package.name
            ));
        }
        if package.name == "xtask" {
            continue;
        }
        // Declared dependencies also cover optional edges that resolution may
        // omit. Cargo metadata supplies actual package names despite aliases.
        for dependency in &package.declared {
            if dependency == &package.name {
                continue;
            }
            if member_names.contains(dependency.as_str())
                && let Some(to) = layer(dependency)
                && to >= from
            {
                violations.insert(format!("{} (L{from}) -> {dependency} (L{to}): dependencies must point to a lower layer", package.name));
            }
            if is_viewer(dependency) && !is_desktop(&package.name) {
                violations.insert(format!(
                    "{}: only the desktop crates may use {dependency}",
                    package.name
                ));
            }
            if headless(&package.name) && is_ui(dependency) {
                violations.insert(format!(
                    "{}: headless package declares UI dependency {dependency}",
                    package.name
                ));
            }
        }
        if !headless(&package.name) {
            continue;
        }
        let mut queue = VecDeque::from([(id.clone(), vec![package.name.clone()])]);
        let mut visited = BTreeSet::new();
        while let Some((current, path)) = queue.pop_front() {
            if !visited.insert(current.clone()) {
                continue;
            }
            let node = &graph.packages[&current];
            if is_ui(&node.name) || is_viewer(&node.name) {
                violations.insert(format!("headless dependency path: {}", path.join(" -> ")));
                continue;
            }
            for next in &node.edges {
                let mut next_path = path.clone();
                next_path.push(graph.packages[next].name.clone());
                queue.push_back((next.clone(), next_path));
            }
        }
    }
    violations
}

/// What other programs build from this repository: a package and its
/// arguments for Cargo.
const LIBRARIES: [(&str, &[&str]); 4] = [
    ("arcforge-core", &[]),
    ("arcforge-sdk", &[]),
    ("arcforge-ffi", &[]),
    ("arcforge-cli", &["--no-default-features"]),
];

/// Clients of the services of a desktop session, and the runtime they bring.
fn is_desktop_service(name: &str) -> bool {
    matches!(name, "zbus" | "zvariant" | "async-io" | "ashpd" | "atspi")
}

/// The desktop services in the output of `cargo tree --prefix none`.
fn desktop_services(tree: &str) -> BTreeSet<&str> {
    tree.lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|name| is_desktop_service(name))
        .collect()
}

/// The libraries leave the services of the desktop to the program that uses
/// them (#1166). Cargo metadata unites the features of the whole workspace,
/// and the application turns these on. So each library is asked for alone, as
/// another program gets it.
fn check_libraries(root: &Path) -> Result<BTreeSet<String>> {
    let mut violations = BTreeSet::new();
    for (package, arguments) in LIBRARIES {
        let mut command = crate::cargo(root);
        command.args(["tree", "--locked", "--package", package]);
        command.args(["--target", "all", "--edges", "normal,build"]);
        command.args(["--prefix", "none", "--format", "{p}"]);
        let output = command.args(arguments).output()?;
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            return Err(format!("cargo tree of {package} failed: {error}").into());
        }
        let tree = String::from_utf8(output.stdout)?;
        if !tree.starts_with(package) {
            return Err(format!("cargo tree omitted {package}").into());
        }
        for service in desktop_services(&tree) {
            violations.insert(format!(
                "{package}: depends on {service}, which only the desktop needs; \
                 cargo tree -p {package} -i {service} --target all shows the way"
            ));
        }
    }
    Ok(violations)
}

pub fn run(root: &Path) -> Result<()> {
    let graph = parse(&crate::metadata(root, true)?)?;
    let mut violations = check(&graph);
    violations.extend(check_libraries(root)?);
    if violations.is_empty() {
        println!(
            "Dependency layers pass; archive core and CLI have no GUI dependency paths, \
             and the libraries need no desktop session."
        );
        Ok(())
    } else {
        Err(violations.into_iter().collect::<Vec<_>>().join("\n").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture(members: &[&str], edges: &[(&str, &str, &str)]) -> Value {
        let names: BTreeSet<&str> = members
            .iter()
            .copied()
            .chain(edges.iter().flat_map(|(from, to, _)| [*from, *to]))
            .collect();
        json!({
            "workspace_members": members,
            "packages": names.iter().map(|name| json!({
                "id": name, "name": name,
                "dependencies": edges.iter().filter(|(from, _, _)| from == name).map(|(_, to, kind)| json!({
                    "name": to, "rename": "innocent_alias", "kind": kind,
                    "target": "cfg(target_os = \"windows\")"
                })).collect::<Vec<_>>()
            })).collect::<Vec<_>>(),
            "resolve": { "nodes": names.iter().map(|name| json!({
                "id": name,
                "deps": edges.iter().filter(|(from, _, _)| from == name).map(|(_, to, kind)| json!({
                    "name": "innocent_alias", "pkg": to,
                    "dep_kinds": [{"kind":kind, "target":"cfg(target_os = \"windows\")"}]
                })).collect::<Vec<_>>()
            })).collect::<Vec<_>>() }
        })
    }

    fn violations(metadata: &Value) -> Vec<String> {
        check(&parse(metadata).expect("valid test graph"))
            .into_iter()
            .collect()
    }

    #[test]
    fn only_the_windows_adapter_can_declare_winui_bindings() {
        for owner in [
            "arcforge",
            "arcforge-ui-egui",
            "arcforge-platform-windows",
            "xtask",
        ] {
            let mut metadata = fixture(&[owner], &[(owner, "windows-core", "normal")]);
            let package = metadata["packages"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|it| it["name"] == owner)
                .unwrap();
            package["dependencies"][0]["rename"] = json!("xaml-core");
            assert_eq!(
                violations(&metadata).is_empty(),
                owner == "arcforge-platform-windows",
                "{owner}"
            );
        }
        let hidden = fixture(&["arcforge"], &[("arcforge", "windows-app-sdk", "build")]);
        assert!(
            violations(&hidden)
                .iter()
                .any(|message| message.contains("WinUI"))
        );
    }

    #[test]
    fn gui_dependencies_do_not_contaminate_independent_headless_packages() {
        let metadata = fixture(
            &[
                "arcforge-core",
                "arcforge-cli",
                "arcforge-ui-egui",
                "arcforge",
                "xtask",
            ],
            &[
                ("arcforge-cli", "arcforge-core", "normal"),
                ("arcforge-ui-egui", "arcforge-core", "normal"),
                ("arcforge-ui-egui", "egui", "normal"),
                ("arcforge", "arcforge-ui-egui", "normal"),
                ("arcforge", "eframe", "normal"),
            ],
        );
        assert!(violations(&metadata).is_empty());
    }

    #[test]
    fn only_the_desktop_crates_use_the_viewer_libraries() {
        let metadata = fixture(
            &["arcforge", "arcforge-core", "arcforge-ui-egui"],
            &[
                ("arcforge", "arcforge-ui-egui", "normal"),
                ("arcforge-ui-egui", "arcforge-core", "normal"),
                ("arcforge-ui-egui", "uturis-picture", "normal"),
                ("uturis-picture", "uturis-base", "normal"),
            ],
        );
        assert!(violations(&metadata).is_empty());
        for user in ["arcforge-core", "arcforge-cli", "arcforge-asar"] {
            for kind in ["normal", "dev", "build"] {
                let metadata = fixture(&[user], &[(user, "uturis-base", kind)]);
                let message = format!("{user}: only the desktop crates may use uturis-base");
                assert!(violations(&metadata).contains(&message), "{user}, {kind}");
            }
        }
        let metadata = fixture(
            &["arcforge-core"],
            &[
                ("arcforge-core", "bridge", "normal"),
                ("bridge", "uturis-picture", "normal"),
            ],
        );
        assert_eq!(
            violations(&metadata),
            ["headless dependency path: arcforge-core -> bridge -> uturis-picture"]
        );
    }

    #[test]
    fn the_libraries_stay_headless_and_above_the_core() {
        let metadata = fixture(
            &["arcforge-core", "arcforge-sdk", "arcforge-ffi"],
            &[
                ("arcforge-sdk", "arcforge-core", "normal"),
                ("arcforge-ffi", "arcforge-sdk", "normal"),
            ],
        );
        assert!(
            violations(&metadata).is_empty(),
            "{:?}",
            violations(&metadata)
        );
        for library in ["arcforge-sdk", "arcforge-ffi"] {
            let metadata = fixture(
                &[library],
                &[(library, "bridge", "normal"), ("bridge", "winit", "normal")],
            );
            assert!(
                violations(&metadata)
                    .iter()
                    .any(|message| message.contains(&format!("{library} -> bridge -> winit")))
            );
        }
        let metadata = fixture(
            &["arcforge-sdk", "arcforge-ffi"],
            &[("arcforge-sdk", "arcforge-ffi", "normal")],
        );
        assert!(
            violations(&metadata)
                .iter()
                .any(|message| message.contains("lower layer"))
        );
    }

    #[test]
    fn a_client_of_the_desktop_session_is_found_in_a_dependency_tree() {
        let tree = "arcforge-sdk v0.4.0-dev (/work/crates/sdk)\n\
                    arcforge-core v0.4.0-dev (/work/crates/core)\n\
                    zbus v6.9.0\nasync-io v2.6.0\nzbus v6.9.0 (*)\n\
                    async-io-mini v0.1.0\nserde v1.0.0\n\n";
        let found: Vec<_> = desktop_services(tree).into_iter().collect();
        assert_eq!(found, ["async-io", "zbus"]);
        assert!(desktop_services("arcforge-sdk v0.4.0-dev\nserde v1.0.0\n").is_empty());
    }

    #[test]
    fn cli_is_not_exempt_from_layering_even_in_dev_or_build_dependencies() {
        for kind in ["normal", "dev", "build"] {
            let metadata = fixture(
                &["arcforge-cli", "arcforge-ui-egui"],
                &[("arcforge-cli", "arcforge-ui-egui", kind)],
            );
            assert!(
                violations(&metadata)
                    .iter()
                    .any(|message| message.contains("lower layer"))
            );
        }
    }

    #[test]
    fn finds_renamed_transitive_ui_dependencies_in_all_edge_kinds_and_targets() {
        for head in ["arcforge-core", "arcforge-cli"] {
            for kind in ["normal", "dev", "build"] {
                for ui in ["egui", "eframe", "winit", "rfd", "gtk4", "libadwaita"] {
                    let metadata =
                        fixture(&[head], &[(head, "bridge", kind), ("bridge", ui, "normal")]);
                    assert!(
                        violations(&metadata)
                            .iter()
                            .any(|message| message.contains(&format!("{head} -> bridge -> {ui}")))
                    );
                }
            }
        }
    }

    #[test]
    fn declared_optional_ui_dependencies_cannot_hide_from_resolution() {
        let mut metadata = fixture(&["arcforge-core"], &[]);
        metadata["packages"][0]["dependencies"] =
            json!([{"name":"egui", "rename":"paint", "kind":"build", "optional":true}]);
        assert!(
            violations(&metadata)
                .iter()
                .any(|message| message.contains("declares UI dependency egui"))
        );
    }

    #[test]
    fn cycles_do_not_hide_ui_or_loop_forever() {
        let metadata = fixture(
            &["arcforge-cli"],
            &[
                ("arcforge-cli", "a", "dev"),
                ("a", "b", "normal"),
                ("b", "a", "normal"),
                ("b", "rfd", "build"),
            ],
        );
        assert!(
            violations(&metadata)
                .iter()
                .any(|message| message.contains("arcforge-cli -> a -> b -> rfd"))
        );
    }

    #[test]
    fn requires_registration_and_complete_resolved_metadata() {
        assert!(!violations(&fixture(&["arcforge-new"], &[])).is_empty());
        let mut metadata = fixture(&["arcforge-core"], &[]);
        metadata["resolve"] = Value::Null;
        assert!(parse(&metadata).is_err());
    }
}
