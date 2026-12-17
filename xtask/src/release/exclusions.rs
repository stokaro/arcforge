//! ArcForge Unpacker Free leaves code out when it is compiled, not behind a
//! switch (#643): the RAR and 7-Zip readers, the codecs that only they and
//! the writers use, and the ciphers of archives and PDF files. This check reads the
//! application's dependency graph and its packaged executable and fails on
//! any of them. Other variants have them all, and the paid Mac App Store
//! build is checked for the ciphers its store page names (#637, #638).

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use super::Target;
use crate::Result;
use crate::variant::Variant;

/// The packages ArcForge Unpacker Free must not link: the RAR and 7-Zip
/// providers, the Apple, bzip2, xz, LZMA and Zstandard codecs, and the ciphers and
/// key derivation of encrypted archives, and the SHA-3 backend used only by RPM.
pub(crate) const EXCLUDED: [&str; 21] = [
    "rars",
    "sevenz-rust2",
    "ferrosys-lzfse",
    "lz4_flex",
    "lzma-rust2",
    "bzip2",
    "libbz2-rs-sys",
    "ruzstd",
    "zstd-codec",
    "aes",
    "cipher",
    "hmac",
    "sha1",
    "blake2s_simd",
    "deflate64",
    "ppmd-rust",
    "lzxd",
    "sha3",
    "keccak",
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

/// The archive ciphers that the paid Mac App Store page names: encrypted
/// ZIP, 7z and RAR archives open and are made with a password. The RAR and
/// 7z readers carry their AES code, and WinZip AES needs `aes` and `hmac`.
/// The page and the export questionnaire rest on this, so the package must
/// have their code.
const STORE_KEEPS: [&str; 4] = ["rars", "sevenz-rust2", "aes", "hmac"];

/// The ZIP cipher modules of the paid Mac App Store build: WinZip AES and
/// the legacy cipher, which an encrypted ZIP may use.
const STORE_KEEPS_MODULES: [(&str, &str); 2] = [("zip", "aes"), ("zip", "zipcrypto")];

pub(crate) fn check(root: &Path, bundle: &Path, target: &Target) -> Result<()> {
    if target.variant == Variant::AppStore {
        return check_store_ciphers(&fs::read(bundle.join(&target.gui))?, &target.gui);
    }
    if target.variant != Variant::UnpackerFree {
        return Ok(());
    }
    for triple in target.evidence_hosts() {
        let graph = dependency_graph(root, target.variant, triple)?;
        let linked: Vec<&str> = EXCLUDED
            .into_iter()
            .filter(|name| graph.contains(*name))
            .collect();
        if !linked.is_empty() {
            return Err(format!(
                "ArcForge Unpacker Free depends on {} for {triple}, which it leaves out; see docs/unpacker-free.md",
                linked.join(", ")
            )
            .into());
        }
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

/// Fails unless `executable`, the paid Mac App Store application, has the
/// code of every cipher in [`STORE_KEEPS`] and [`STORE_KEEPS_MODULES`].
fn check_store_ciphers(executable: &[u8], name: &str) -> Result<()> {
    let found = code_of(executable, &STORE_KEEPS, &STORE_KEEPS_MODULES);
    let missing: Vec<String> = STORE_KEEPS
        .iter()
        .map(|name| (*name).to_owned())
        .chain(
            STORE_KEEPS_MODULES
                .iter()
                .map(|(krate, module)| format!("{krate}::{module}")),
        )
        .filter(|name| !found.contains(name))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{name} has no code of {}, which the Mac App Store page and appstore/audit.md say it has",
            missing.join(", ")
        )
        .into())
    }
}

/// The packages the application links for `target` in its variant: the
/// normal dependencies of `arcforge`, with the variant's `cfg` applied.
fn dependency_graph(root: &Path, variant: Variant, triple: &str) -> Result<BTreeSet<String>> {
    let mut command = crate::cargo(root);
    // Cargo metadata resolves features for the entire workspace, including
    // features enabled by xtask, the CLI, and test-only dependencies.
    command.args([
        "tree",
        "--locked",
        "--target",
        triple,
        "--package",
        "arcforge",
        "--edges",
        "normal",
        "--prefix",
        "none",
        "--format",
        "{p}",
    ]);
    variant.configure(root, Some(triple), &mut command)?;
    let output = command.output()?;
    if !output.status.success() {
        return Err(format!(
            "cargo tree failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let packages: BTreeSet<_> = std::str::from_utf8(&output.stdout)?
        .lines()
        .filter_map(|line| line.split_whitespace().next().map(str::to_owned))
        .collect();
    if !packages.contains("arcforge") {
        return Err("cargo tree omitted the ArcForge application".into());
    }
    Ok(packages)
}

/// The excluded crates and modules whose code is in `executable`, by the
/// mangled names of its symbols: `_4rars` after a crate's disambiguator
/// in Rust's v0 scheme, `ZN4rars` in the legacy one. A crate whose code was
/// all inlined still names its source files in panic messages.
fn excluded_code(executable: &[u8]) -> Vec<String> {
    code_of(executable, &EXCLUDED, &EXCLUDED_MODULES)
}

/// Which of the crates `names` and the modules `modules` have code in
/// `executable`, as [`excluded_code`] finds it.
fn code_of(executable: &[u8], names: &[&str], modules: &[(&str, &str)]) -> Vec<String> {
    let contains = |needle: &[u8]| executable.windows(needle.len()).any(|part| part == needle);
    let identifier = |name: &str| {
        let name = name.replace('-', "_");
        format!("{}{name}", name.len())
    };
    let mut found = Vec::new();
    for &name in names {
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
    for &(krate, module) in modules {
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

    #[test]
    fn the_store_build_must_keep_the_ciphers_its_page_names() {
        let every = b"_RNvCsA_4rars5crypt _RNvCsA_12sevenz_rust23aes _RNvCsA_3aes4soft \
            _RNvCsA_4hmac3new _RNvNtCsA_3zip3aes6Reader _RNvNtCsA_3zip9zipcrypto7decrypt";
        check_store_ciphers(every, "ArcForge").expect("every cipher is there");
        let without_zip_aes = String::from_utf8_lossy(every).replace("3zip3aes", "3zip4read");
        let error = check_store_ciphers(without_zip_aes.as_bytes(), "ArcForge")
            .expect_err("ZIP AES is missing")
            .to_string();
        assert!(error.contains("zip::aes"), "{error}");
        assert!(!error.contains("rars"), "{error}");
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
        let full = dependency_graph(&root, target.variant, &target.target)?;
        let unpacker = dependency_graph(&root, Variant::UnpackerFree, &target.target)?;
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
