//! ArcForge Unpacker Free leaves code out when it is compiled, not behind a
//! switch (#643): the RAR and 7-Zip readers, the codecs that only they and
//! the writers use, and the ciphers of archives and PDF files. This check reads the
//! application's dependency graph and its packaged executable and fails on
//! any of them. Other variants have them all.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde_json::Value;

use super::Target;
use crate::Result;
use crate::variant::Variant;

/// The packages ArcForge Unpacker Free must not link: the RAR and 7-Zip
/// providers, the bzip2, xz, LZMA and Zstandard codecs, and the ciphers and
/// key derivation of encrypted archives.
pub(crate) const EXCLUDED: [&str; 16] = [
    "rars",
    "sevenz-rust2",
    "lzma-rust2",
    "bzip2",
    "libbz2-rs-sys",
    "ruzstd",
    "aes",
    "cipher",
    "hmac",
    "sha1",
    "blake2s_simd",
    "deflate64",
    "ppmd-rust",
    "lzxd",
    "md-5",
    "quick-xml",
];

/// Module and symbol paths the edition must leave out: archive writers and
/// the ZIP and PDF ciphers. The `zip` crate
/// compiles its modules in every build, and the edition never calls them, so
/// the linker drops them. The PDF reader has no ciphers in this variant.
const EXCLUDED_MODULES: [(&str, &str); 7] = [
    ("zip", "write"),
    ("zip", "zipcrypto"),
    ("arcforge_core", "archive::tar::write::write_tar"),
    ("arcforge_core", "archive::tar::rewrite::write"),
    ("arcforge_core", "archive::cab::write"),
    ("hayro_syntax", "crypto::aes"),
    ("hayro_syntax", "crypto::rc4"),
];

pub(crate) fn check(root: &Path, bundle: &Path, target: &Target) -> Result<()> {
    if target.variant != Variant::UnpackerFree {
        return Ok(());
    }
    let graph = dependency_graph(root, target)?;
    let linked: Vec<&str> = EXCLUDED
        .into_iter()
        .filter(|name| graph.contains(*name))
        .collect();
    if !linked.is_empty() {
        return Err(format!(
            "ArcForge Unpacker Free depends on {}, which it leaves out; see docs/unpacker-free.md",
            linked.join(", ")
        )
        .into());
    }
    let executable = bundle.join(&target.gui);
    let found = excluded_code(&fs::read(&executable)?);
    if !found.is_empty() {
        return Err(format!(
            "{} has code of {}, which ArcForge Unpacker Free leaves out; {}",
            target.gui,
            found.join(", "),
            target.rebuild()
        )
        .into());
    }
    Ok(())
}

/// The packages the application links for `target` in its variant: the
/// normal dependencies of `arcforge`, with the variant's `cfg` applied.
pub(crate) fn dependency_graph(root: &Path, target: &Target) -> Result<BTreeSet<String>> {
    let mut command = crate::cargo(root);
    command.args([
        "metadata",
        "--locked",
        "--format-version",
        "1",
        "--filter-platform",
        &target.target,
    ]);
    target
        .variant
        .configure(root, Some(&target.target), &mut command)?;
    let output = command.output()?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    linked_packages(&serde_json::from_slice(&output.stdout)?, "arcforge")
}

fn linked_packages(metadata: &Value, root: &str) -> Result<BTreeSet<String>> {
    let names: BTreeMap<&str, &str> = metadata["packages"]
        .as_array()
        .ok_or("metadata has no packages")?
        .iter()
        .filter_map(|package| Some((package["id"].as_str()?, package["name"].as_str()?)))
        .collect();
    let nodes: BTreeMap<&str, &Value> = metadata["resolve"]["nodes"]
        .as_array()
        .ok_or("metadata has no dependency graph")?
        .iter()
        .filter_map(|node| Some((node["id"].as_str()?, node)))
        .collect();
    let start = names
        .iter()
        .find(|(_, name)| **name == root)
        .map(|(id, _)| *id)
        .ok_or_else(|| format!("metadata has no {root} package"))?;
    let mut seen = BTreeSet::new();
    let mut pending = vec![start];
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let dependencies = nodes.get(id).and_then(|node| node["deps"].as_array());
        for dependency in dependencies.into_iter().flatten() {
            let normal = dependency["dep_kinds"]
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|kind| kind["kind"].is_null()));
            if let (true, Some(package)) = (normal, dependency["pkg"].as_str()) {
                pending.push(package);
            }
        }
    }
    Ok(seen
        .into_iter()
        .filter_map(|id| names.get(id).map(|name| (*name).to_owned()))
        .collect())
}

/// The excluded crates and modules whose code is in `executable`, by the
/// mangled names of its symbols: `_4rars` after a crate's disambiguator
/// in Rust's v0 scheme, `ZN4rars` in the legacy one. A crate whose code was
/// all inlined still names its source files in panic messages.
fn excluded_code(executable: &[u8]) -> Vec<String> {
    let contains = |needle: &[u8]| executable.windows(needle.len()).any(|part| part == needle);
    let identifier = |name: &str| {
        let name = name.replace('-', "_");
        format!("{}{name}", name.len())
    };
    let mut found = Vec::new();
    for name in EXCLUDED {
        let mangled = identifier(if name == "md-5" { "md5" } else { name });
        let needles = [
            format!("_{mangled}"),
            format!("ZN{mangled}"),
            format!("/{name}-"),
        ];
        if needles.iter().any(|needle| contains(needle.as_bytes())) {
            found.push(name.to_owned());
        }
    }
    for (krate, module) in EXCLUDED_MODULES {
        let path = std::iter::once(krate)
            .chain(module.split("::"))
            .map(identifier)
            .collect::<String>();
        if contains(path.as_bytes()) {
            found.push(format!("{krate}::{module}"));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_and_source_paths_name_the_code_of_a_crate() {
        assert!(
            excluded_code(b"__RNvCs1a2B3_6ruzstd6decode\0_RNvCsX_4core3fmt")
                .contains(&"ruzstd".to_owned())
        );
        for (bytes, expected) in [
            (&b"__ZN4rars7archive4open17h0123456789abcdefE"[..], "rars"),
            (b"__RINvCsjo7G0sMO1QK_4rars22read_archive_signature", "rars"),
            (b"_RNvCs76bv6NuG1Gz_3aes5soft", "aes"),
            (
                b"/index.crates.io-1949cf8c6b5b557f/sevenz-rust2-0.27.0/src/lib.rs",
                "sevenz-rust2",
            ),
            (
                b"_RNvMNtCsA_3zip5writeINtB2_9ZipWriterpE6finish",
                "zip::write",
            ),
            (b"_RNvNtCsA_3zip9zipcrypto7decrypt", "zip::zipcrypto"),
            (
                b"_RNvMs_NtNtCsA_12hayro_syntax6crypto3aesINtB4_9AESCipherKj20_Kjf_E3newB8_",
                "hayro_syntax::crypto::aes",
            ),
        ] {
            assert_eq!(
                excluded_code(bytes),
                [expected],
                "{}",
                String::from_utf8_lossy(bytes)
            );
        }
        // Other crates and modules, and names that only start alike.
        for bytes in [
            &b"_RNvCsA_3zip4read8ZipArchive"[..],
            b"_RNvCsA_6flate25deflate",
            b"_RNvCsA_7aes_gcm3new",
            b"_RNvCsA_14rars_something",
            b"_RNvCsA_19brotli_decompressor6decode",
            b"_RNvNtCsA_12hayro_syntax6crypto3get",
            b"/registry/src/miniz_oxide-0.8.9/src/lib.rs",
        ] {
            assert!(
                excluded_code(bytes).is_empty(),
                "{}",
                String::from_utf8_lossy(bytes)
            );
        }
    }

    fn metadata() -> Value {
        serde_json::json!({
            "packages": [
                {"id": "app", "name": "arcforge"},
                {"id": "core", "name": "arcforge-core"},
                {"id": "zip", "name": "zip"},
                {"id": "rars", "name": "rars"},
                {"id": "test", "name": "tempfile"},
            ],
            "resolve": {"nodes": [
                {"id": "app", "deps": [{"pkg": "core", "dep_kinds": [{"kind": null}]}]},
                {"id": "core", "deps": [
                    {"pkg": "zip", "dep_kinds": [{"kind": null}]},
                    {"pkg": "test", "dep_kinds": [{"kind": "dev"}]},
                ]},
                {"id": "zip", "deps": []},
                {"id": "rars", "deps": []},
            ]},
        })
    }

    #[test]
    fn the_graph_is_what_the_application_links() -> Result<()> {
        assert_eq!(
            linked_packages(&metadata(), "arcforge")?,
            BTreeSet::from(["arcforge", "arcforge-core", "zip"].map(str::to_owned))
        );
        Ok(())
    }

    /// The workspace's own graph: the unpacker links none of the excluded
    /// packages, the full application links them all.
    #[test]
    fn the_unpacker_leaves_out_every_excluded_package() -> Result<()> {
        let root = crate::workspace_root()?;
        let manifest = super::super::Manifest::load(&root)?;
        let Some(target) = manifest
            .targets
            .iter()
            .find(|target| target.target == "aarch64-apple-darwin")
        else {
            return Err("no 64-bit Arm macOS target".into());
        };
        let full = dependency_graph(&root, target)?;
        let unpacker = dependency_graph(&root, &target.for_variant(Variant::UnpackerFree)?)?;
        for name in EXCLUDED {
            assert!(full.contains(name), "{name} in the full application");
            assert!(!unpacker.contains(name), "{name} in ArcForge Unpacker Free");
        }
        for name in ["zip", "flate2", "arcforge-core", "arcforge-ui-egui"] {
            assert!(unpacker.contains(name), "{name}");
        }
        Ok(())
    }
}
