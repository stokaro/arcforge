//! ArcForge Unpacker leaves code out when it is compiled, not behind a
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

/// The packages ArcForge Unpacker must not link: the RAR and 7-Zip
/// providers, the Apple, bzip2, xz, LZMA, LZ4 and Zstandard codecs, the cabinet
/// codecs, the reader and writer of ASAR archives, the ciphers and key
/// derivation of encrypted archives, and the SHA-3 backend used only by RPM.
pub(crate) const EXCLUDED: [&str; 26] = [
    "arcforge-rars",
    "sevenz-rust2",
    "ferrosys-lzfse",
    "lz4_flex",
    "arcforge-lzma-rust2",
    "lzma-rust2",
    "bzip2",
    "libbz2-rs-sys",
    "ruzstd",
    "twox-hash",
    "zstd-codec",
    "aes",
    "cipher",
    "hmac",
    "sha1",
    "blake2s_simd",
    "deflate64",
    "ppmd-rust",
    "lzxd",
    "delharc",
    "arcforge-quantum",
    "arcforge-asar",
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

/// The cipher modules of the archive formats that the paid Mac App Store
/// page names: encrypted ZIP, 7z and RAR archives open and are made with a
/// password. The page and the export questionnaire rest on this, so the
/// package must have their code. Each is a module that only the cipher
/// feature compiles: the RAR 5 and RAR 3 ciphers of `rars` (its
/// `encryption` feature), 7zAES of `sevenz-rust2` (`aes256`), which writes
/// it, and of ArcForge, which reads it, and WinZip
/// AES and the legacy cipher of `zip`. A crate name alone would match any
/// reader code of the crate, and `aes` and `hmac` are linked by other
/// crates too.
const STORE_KEEPS: [(&str, &str); 6] = [
    ("rars", "crypto::rar50::implementation"),
    ("rars", "crypto::rar30::implementation"),
    ("sevenz-rust2", "encryption::aes"),
    ("arcforge-core", "archive::sevenz::aes"),
    ("zip", "aes"),
    ("zip", "zipcrypto"),
];

/// Text that only code of the direct downloads holds: the installer of the
/// command-line tool with its administrator question, the Spotlight
/// importer, and the server and disk images of archive folders. The store
/// editions offer none of it, and App Review forbids most of it (guidelines
/// 2.4.5 (ii), (iii) and (v)), so its code must not be in them.
const DIRECT_DOWNLOADS_ONLY: [&str; 5] = [
    "with administrator privileges",
    "/usr/local/bin",
    "/usr/bin/mdimport",
    "/usr/bin/hdiutil",
    "--archive-folder-helper",
];

/// Fails when a store application has code of [`DIRECT_DOWNLOADS_ONLY`].
fn check_direct_code(executable: &[u8], target: &Target) -> Result<()> {
    let found: Vec<_> = DIRECT_DOWNLOADS_ONLY
        .into_iter()
        .filter(|text| {
            executable
                .windows(text.len())
                .any(|part| part == text.as_bytes())
        })
        .collect();
    if found.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} has code that only the direct downloads use: {}; {}",
        target.gui,
        found.join(", "),
        target.rebuild()
    )
    .into())
}

pub(crate) fn check(root: &Path, bundle: &Path, target: &Target) -> Result<()> {
    if target.variant.sandboxed() {
        check_direct_code(&fs::read(bundle.join(&target.gui))?, target)?;
    }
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
                "ArcForge Unpacker depends on {} for {triple}, which it leaves out; see docs/unpacker.md",
                linked.join(", ")
            )
            .into());
        }
    }
    let executable = bundle.join(&target.gui);
    let found = excluded_code(&fs::read(&executable)?);
    if !found.is_empty() {
        return Err(format!(
            "{} has code of {}, which ArcForge Unpacker leaves out; {}",
            target.gui,
            found.join(", "),
            target.rebuild()
        )
        .into());
    }
    Ok(())
}

/// Fails unless `executable`, the paid Mac App Store application, has the
/// code of every cipher module in [`STORE_KEEPS`].
fn check_store_ciphers(executable: &[u8], name: &str) -> Result<()> {
    let found = code_of(executable, &[], &STORE_KEEPS);
    let missing: Vec<String> = STORE_KEEPS
        .iter()
        .map(|(krate, module)| format!("{krate}::{module}"))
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

/// The library name a package's symbols carry: ArcForge's builds of
/// upstream crates are published as `arcforge-<name>` and keep upstream's
/// library name.
fn library(package: &str) -> &str {
    match package {
        "md-5" => "md5",
        "arcforge-rars" => "rars",
        "arcforge-lzma-rust2" => "lzma-rust2",
        "arcforge-zip" => "zip",
        other => other,
    }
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
        let mangled = identifier(library(name));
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
            (
                &b"__ZN4rars7archive4open17h0123456789abcdefE"[..],
                "arcforge-rars",
            ),
            (
                b"__RINvCsjo7G0sMO1QK_4rars22read_archive_signature",
                "arcforge-rars",
            ),
            (b"_RNvCs76bv6NuG1Gz_3aes5soft", "aes"),
            (
                b"/index.crates.io-1949cf8c6b5b557f/sevenz-rust2-0.30.0/src/lib.rs",
                "sevenz-rust2",
            ),
            (b"_RNvNtCsA_12sevenz_rust25block6decode", "sevenz-rust2"),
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
        // Symbols as the App Store build has them: legacy and v0 mangling.
        let ciphers = [
            (
                "rars::crypto::rar50::implementation",
                "_ZN4rars6crypto5rar5014implementation4keys",
            ),
            (
                "rars::crypto::rar30::implementation",
                "_RNvNtNtNtCsA_4rars6crypto5rar3014implementation3key",
            ),
            (
                "sevenz-rust2::encryption::aes",
                "_RNvNtNtCsA_12sevenz_rust210encryption3aes3new",
            ),
            (
                "arcforge-core::archive::sevenz::aes",
                "_RNvNtNtNtCsA_13arcforge_core7archive6sevenz3aes6derive",
            ),
            ("zip::aes", "_RNvNtCsA_3zip3aes6Reader"),
            ("zip::zipcrypto", "_RNvNtCsA_3zip9zipcrypto7decrypt"),
        ];
        // Reader code of the same crates, and the AES and HMAC crates that
        // others link, are not their ciphers.
        let readers = "_RNvNtCsA_4rars6header4read _RNvNtCsA_12sevenz_rust26reader4open \
            _RNvCsA_3aes4soft _RNvCsA_4hmac3new _RNvNtCsA_4rars6crypto5rar13decrypt";
        let every = ciphers
            .iter()
            .map(|(_, symbol)| *symbol)
            .chain([readers])
            .collect::<Vec<_>>()
            .join(" ");
        check_store_ciphers(every.as_bytes(), "ArcForge").expect("every cipher is there");
        let error = check_store_ciphers(readers.as_bytes(), "ArcForge")
            .expect_err("no cipher is there")
            .to_string();
        for (module, _) in ciphers {
            assert!(error.contains(module), "{module}: {error}");
        }
        for (missing, left_out) in ciphers {
            let without = every.replace(left_out, "");
            let error = check_store_ciphers(without.as_bytes(), "ArcForge")
                .expect_err(missing)
                .to_string();
            for (module, _) in ciphers {
                assert_eq!(
                    error.contains(module),
                    module == missing,
                    "{module}: {error}"
                );
            }
        }
    }

    #[test]
    fn a_store_application_without_direct_download_code_passes_and_each_trace_fails() -> Result<()>
    {
        let manifest = super::super::Manifest::load(&crate::workspace_root()?)?;
        let target = manifest
            .targets
            .iter()
            .find(|target| target.target == "aarch64-apple-darwin")
            .ok_or("no 64-bit Arm macOS target")?;
        for variant in [Variant::AppStore, Variant::UnpackerFree] {
            let target = target.for_variant(variant)?;
            check_direct_code(b"/usr/bin/open -R /usr/lib/libobjc.A.dylib", &target)?;
            for text in DIRECT_DOWNLOADS_ONLY {
                let executable = format!("\0before {text} after\0");
                let error = check_direct_code(executable.as_bytes(), &target)
                    .expect_err(text)
                    .to_string();
                assert!(
                    error.contains(text) && error.contains(variant.name()),
                    "{error}"
                );
            }
        }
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
        let full = dependency_graph(&root, target.variant, &target.target)?;
        let unpacker = dependency_graph(&root, Variant::UnpackerFree, &target.target)?;
        for name in EXCLUDED {
            assert!(full.contains(name), "{name} in the full application");
            assert!(!unpacker.contains(name), "{name} in ArcForge Unpacker");
        }
        for name in [
            "arcforge-zip",
            "flate2",
            "arcforge-core",
            "arcforge-ui-egui",
        ] {
            assert!(unpacker.contains(name), "{name}");
        }
        Ok(())
    }
}
