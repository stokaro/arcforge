//! The C library package of a bundle (#397): what `verify-release`
//! requires of it, and `verify-library`, which builds a C and a Rust
//! program outside the workspace against it and runs them natively.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use super::unpack::{self, Directory, read_small};
use super::{Manifest, Target, build_info, remove_if_present, same_directory, same_file};
use crate::library::{
    C_PROGRAM, HEADER, LINKER_SCRIPT, pkg_config, required_files, static_libraries,
};
use crate::{Options, Result};

const EVIDENCE_SCHEMA: u64 = 1;
const EVIDENCE_CLASS: &str = "native-library-programs";
/// The target whose C program also runs under AddressSanitizer.
const SANITIZED: &str = "x86_64-unknown-linux-gnu";

/// Check a target's library package in `dist` against its checksum, the
/// committed sources and the bundle's build record; return it unpacked,
/// with its SHA-256.
pub(super) fn inspect(
    root: &Path,
    dist: &Path,
    target: &Target,
    build: &Value,
) -> Result<(Directory, String)> {
    let (Some(stem), Some(filename)) = (target.library_stem(), target.library_filename()) else {
        return Err(format!("{} has no library package", target.target).into());
    };
    let archive = dist.join(&filename);
    unpack::check_archive(&archive)?;
    let digest = crate::package::hash_file(&archive)?;
    let checksum = read_small(&dist.join(format!("{filename}.sha256")), 512)?;
    if checksum != format!("{digest}  {filename}\n").as_bytes() {
        return Err(format!("checksum mismatch for {filename}").into());
    }
    let directory = unpack::unpack(&archive, &target.archive, &stem)?;
    let delivered: Value = serde_json::from_slice(&read_small(
        &directory.0.join("BUILD-INFO.json"),
        64 * 1024,
    )?)?;
    if &delivered != build {
        return Err(format!(
            "source/version/target metadata mismatch for {filename}: {}",
            super::record_differences(&delivered, build)
        )
        .into());
    }
    let mut expected: BTreeSet<String> = required_files(&target.target).into_iter().collect();
    let mut delivered = BTreeSet::new();
    for path in crate::package::files(&directory.0)? {
        let relative = path
            .strip_prefix(&directory.0)?
            .iter()
            .map(|part| part.to_str().ok_or("non-UTF-8 name in the library package"))
            .collect::<std::result::Result<Vec<_>, _>>()?
            .join("/");
        if relative.starts_with("licenses/") || relative.starts_with(crate::library::XCFRAMEWORK) {
            expected.insert(relative.clone());
        }
        delivered.insert(relative);
    }
    if expected != delivered {
        return Err(format!(
            "{filename} holds the wrong files; missing: {:?}; unexpected: {:?}",
            expected.difference(&delivered).collect::<Vec<_>>(),
            delivered.difference(&expected).collect::<Vec<_>>()
        )
        .into());
    }
    same_file(&root.join(HEADER), &directory.0.join("include/arcforge.h"))?;
    same_file(
        &root.join("docs/library.md"),
        &directory.0.join("README.md"),
    )?;
    for filename in ["LICENSE", "NOTICE", "THIRD_PARTY_NOTICES.md"] {
        same_file(&root.join(filename), &directory.0.join(filename))?;
    }
    same_directory(&root.join("licenses"), &directory.0.join("licenses"))?;
    if target.target.contains("linux") {
        let lib = directory.0.join("lib");
        if fs::read_to_string(lib.join("libarcforge.so"))? != LINKER_SCRIPT
            || fs::read_to_string(lib.join("pkgconfig/arcforge.pc"))?
                != pkg_config(super::VERSION, &target.target)
        {
            return Err(format!("{filename}: libarcforge.so or arcforge.pc differs").into());
        }
    }
    Ok((directory, digest))
}

/// Check the library package and the native evidence of `target` in a
/// release.
pub(super) fn validate(root: &Path, dist: &Path, target: &Target, build: &Value) -> Result<()> {
    let Some(evidence_name) = target.library_evidence_filename() else {
        return Ok(());
    };
    let (_, digest) = inspect(root, dist, target, build)?;
    let evidence: Value =
        serde_json::from_slice(&read_small(&dist.join(evidence_name), 1024 * 1024)?)?;
    validate_evidence(&evidence, target, build, &digest)
}

fn validate_evidence(evidence: &Value, target: &Target, build: &Value, digest: &str) -> Result<()> {
    let filename = target.library_filename().unwrap_or_default();
    let programs = &evidence["programs"];
    let sanitized = target.target == SANITIZED;
    if evidence["schema_version"] != EVIDENCE_SCHEMA
        || evidence["evidence_class"] != EVIDENCE_CLASS
        || evidence["archive"] != filename
        || evidence["archive_sha256"] != digest
        || &evidence["build"] != build
        || !super::ran_as_target(evidence, target)
    {
        return Err(format!("stale/mismatched library evidence for {}", target.target).into());
    }
    let passed = |name: &str| programs[name]["passed"] == true;
    if !passed("c_shared")
        || !passed("c_static")
        || !passed("rust")
        || passed("c_address_sanitizer") != sanitized
        || programs["c_shared"]["checks"].as_u64().unwrap_or(0) == 0
        || evidence["capabilities_match_cli"] != true
    {
        return Err(format!("incomplete library evidence for {}", target.target).into());
    }
    Ok(())
}

/// `cargo xtask verify-library`: build the C program and a Rust program
/// outside the workspace against the target's packages, run them on this
/// machine and record the evidence beside the package.
pub fn verify(root: &Path, options: &Options) -> Result<()> {
    let manifest = Manifest::load(root)?;
    let host = crate::package::host_target(root)?;
    let requested = options.target.as_deref().unwrap_or(&host);
    let target = &manifest.target(requested)?.for_variant(options.variant())?;
    let Some(evidence_name) = target.library_evidence_filename() else {
        return Err(format!(
            "{requested} in the {} variant has no library package",
            target.variant.name()
        )
        .into());
    };
    let dist = options
        .directory
        .clone()
        .unwrap_or_else(|| target.variant.delivery_directory(root));
    let evidence_path = dist.join(&evidence_name);
    // A failing attempt must never leave an earlier success eligible for release.
    remove_if_present(&evidence_path)?;
    let Some(execution) = crate::package::execution(&host, &target.target) else {
        return Err(format!(
            "the library programs must run on {}; host is {host}",
            target.target
        )
        .into());
    };
    let (commit, dirty) = super::source_state(root)?;
    let build = build_info(&manifest, target, commit.as_deref(), dirty);
    let (library, digest) = inspect(root, &dist, target, &build)?;
    let (bundle, _) = super::inspect_package(root, &dist, target, &build)?;

    let work = Directory::new()?;
    // The programs join names to these paths with `/`, and the MSVC tools
    // read no path with the `\\?\` prefix that `fs::canonicalize` adds on
    // Windows.
    let (library, work_path) = (super::msi::plain(&library.0), super::msi::plain(&work.0));
    let mut programs = serde_json::Map::new();
    let checks = c_program(root, target, &host, &library, &work_path, Linkage::Shared)?;
    programs.insert("c_shared".into(), json!({"passed": true, "checks": checks}));
    let checks = c_program(root, target, &host, &library, &work_path, Linkage::Static)?;
    programs.insert("c_static".into(), json!({"passed": true, "checks": checks}));
    if target.target == SANITIZED {
        let checks = c_program(
            root,
            target,
            &host,
            &library,
            &work_path,
            Linkage::Sanitized,
        )?;
        programs.insert(
            "c_address_sanitizer".into(),
            json!({"passed": true, "checks": checks}),
        );
    }
    compare_capabilities(
        &bundle.0.join(target.cli()?),
        &work_path.join("shared/capabilities.json"),
    )?;
    rust_program(root, target, &work_path)?;
    programs.insert("rust".into(), json!({"passed": true}));

    let mut evidence = json!({
        "schema_version": EVIDENCE_SCHEMA,
        "evidence_class": EVIDENCE_CLASS,
        "archive": target.library_filename(),
        "archive_sha256": digest,
        "build": build,
        "host_target": host,
        "programs": programs,
        "capabilities_match_cli": true,
    });
    if let Some(translation) = execution.translation() {
        evidence["translation"] = json!(translation);
    }
    let temporary = evidence_path.with_extension("json.partial");
    remove_if_present(&temporary)?;
    fs::write(&temporary, serde_json::to_vec_pretty(&evidence)?)?;
    fs::rename(&temporary, &evidence_path)?;
    println!(
        "Verified library package: {}",
        target.library_filename().unwrap_or_default()
    );
    println!("Evidence: {}", evidence_path.display());
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Linkage {
    Shared,
    Static,
    /// Shared, with the C program under AddressSanitizer.
    Sanitized,
}

impl Linkage {
    fn name(self) -> &'static str {
        match self {
            Self::Shared => "shared",
            Self::Static => "static",
            Self::Sanitized => "sanitized",
        }
    }
}

/// Build the C program against the unpacked package in `library`, run it
/// in a new folder and return how many checks passed.
fn c_program(
    root: &Path,
    target: &Target,
    host: &str,
    library: &Path,
    work: &Path,
    linkage: Linkage,
) -> Result<usize> {
    let folder = work.join(linkage.name());
    fs::create_dir_all(folder.join("run"))?;
    let windows = target.target.contains("windows");
    let program = folder.join(if windows {
        "arcforge_test.exe"
    } else {
        "arcforge_test"
    });
    let mut build = cc::Build::new();
    build
        .target(&target.target)
        .host(host)
        .opt_level(0)
        .debug(linkage == Linkage::Sanitized)
        .cargo_metadata(false)
        .cargo_warnings(false)
        .warnings(false)
        // The Rust code is built with the static C runtime on Windows.
        .static_crt(true);
    let compiler = build.try_get_compiler()?;
    let mut command = compiler.to_command();
    if let Some(minimum) = &target.minimum_macos {
        command.env("MACOSX_DEPLOYMENT_TARGET", minimum);
    }
    let source = root.join(C_PROGRAM);
    let include = library.join("include");
    let lib = library.join("lib");
    if compiler.is_like_msvc() {
        command
            .args([
                "/nologo",
                "/W3",
                "/WX",
                "/std:c11",
                "/D_CRT_SECURE_NO_WARNINGS",
            ])
            .arg(format!("/I{}", include.display()))
            .arg(format!("/Fo{}\\", folder.display()))
            .arg(format!("/Fe{}", program.display()))
            .arg(&source)
            .arg("/link")
            .arg(format!("/LIBPATH:{}", lib.display()));
        match linkage {
            Linkage::Static => {
                command.arg(lib.join("libarcforge_static.lib"));
                command.args(static_libraries(&target.target));
            }
            _ => {
                command.arg(lib.join("libarcforge.lib"));
                crate::package::copy_file(
                    &library.join("bin/libarcforge.dll"),
                    &folder.join("libarcforge.dll"),
                )?;
            }
        }
    } else {
        command
            .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic"])
            .arg("-I")
            .arg(&include)
            .arg(&source)
            .arg("-o")
            .arg(&program);
        if linkage == Linkage::Sanitized {
            command.args(["-fsanitize=address", "-fno-omit-frame-pointer"]);
        }
        match linkage {
            Linkage::Static => {
                command.arg(lib.join("libarcforge.a"));
                command.args(static_libraries(&target.target));
            }
            _ if target.target.contains("apple") => {
                command
                    .arg(lib.join("libarcforge.0.dylib"))
                    .arg(format!("-Wl,-rpath,{}", lib.display()));
            }
            _ => {
                // Through pkg-config, as a program built on Linux would.
                let mut pkg = Command::new("pkg-config");
                pkg.args(["--cflags", "--libs", "arcforge"])
                    .env("PKG_CONFIG_PATH", lib.join("pkgconfig"));
                let flags = output(&mut pkg)?;
                command
                    .args(flags.split_whitespace())
                    .arg(format!("-Wl,-rpath,{}", lib.display()));
            }
        }
    }
    run(&mut command, "compile the C program")?;

    let mut test = Command::new(&program);
    test.arg(folder.join("run"))
        .arg(folder.join("capabilities.json"));
    if linkage == Linkage::Sanitized {
        test.env("ASAN_OPTIONS", "detect_leaks=1:halt_on_error=1");
    }
    let stdout = output(&mut test)?;
    let checks = stdout
        .lines()
        .filter(|line| line.starts_with("ok "))
        .count();
    if !stdout.lines().any(|line| line == "all checks passed") || checks == 0 {
        return Err(format!("the C program ({}) did not pass:\n{stdout}", linkage.name()).into());
    }
    println!(
        "C program, {} library: {checks} checks passed",
        linkage.name()
    );
    Ok(checks)
}

/// The library's capability report must be the `data` of the packaged
/// CLI's `formats --json`, from the same build.
fn compare_capabilities(cli: &Path, report: &Path) -> Result<()> {
    let library: Value = serde_json::from_slice(&read_small(report, 16 * 1024 * 1024)?)?;
    let application: Value =
        serde_json::from_str(&output(Command::new(cli).args(["formats", "--json"]))?)?;
    if application["kind"] != "formats" || application["data"] != library {
        return Err(format!(
            "the library's capability report differs from {}: {}",
            cli.display(),
            super::record_differences(&library, &application["data"])
        )
        .into());
    }
    println!("Capability report matches the packaged CLI");
    Ok(())
}

/// Build the facade's example as a program of its own, outside the
/// workspace, with the workspace's locked versions, and create, list, test
/// and extract an archive with it.
fn rust_program(root: &Path, target: &Target, work: &Path) -> Result<()> {
    let project = work.join("rust-program");
    fs::create_dir_all(project.join("src"))?;
    fs::copy(
        root.join("crates/sdk/examples/archive.rs"),
        project.join("src/main.rs"),
    )?;
    fs::copy(root.join("Cargo.lock"), project.join("Cargo.lock"))?;
    fs::copy(
        root.join("rust-toolchain.toml"),
        project.join("rust-toolchain.toml"),
    )?;
    fs::write(project.join("Cargo.toml"), rust_manifest(root)?)?;
    let metadata = crate::metadata(root, false)?;
    let target_dir = PathBuf::from(
        metadata["target_directory"]
            .as_str()
            .ok_or("metadata has no target_directory")?,
    )
    .join("library-program");
    let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    crate::cargo_env::without_cargo_run_vars(&mut cargo);
    cargo
        .current_dir(&project)
        .args(["build", "--target", &target.target])
        .env("CARGO_TARGET_DIR", &target_dir);
    run(&mut cargo, "build the Rust program")?;
    same_versions(
        &fs::read_to_string(root.join("Cargo.lock"))?,
        &fs::read_to_string(project.join("Cargo.lock"))?,
    )?;
    let program =
        target_dir
            .join(&target.target)
            .join("debug")
            .join(if target.target.contains("windows") {
                "arcforge-library-program.exe"
            } else {
                "arcforge-library-program"
            });
    let input = work.join("rust-input");
    fs::create_dir_all(input.join("docs"))?;
    fs::write(input.join("readme.txt"), b"hello from a Rust program\n")?;
    fs::write(input.join("docs/data.bin"), vec![7_u8; 100_000])?;
    let archive = work.join("rust.zip");
    let listing = {
        output(
            Command::new(&program)
                .arg("create")
                .arg(&archive)
                .arg(&input),
        )?;
        output(Command::new(&program).arg("list").arg(&archive))?
    };
    if !listing.contains("rust-input/readme.txt") || !listing.contains("rust-input/docs/data.bin") {
        return Err(format!("the Rust program listed the wrong entries:\n{listing}").into());
    }
    output(Command::new(&program).arg("test").arg(&archive))?;
    let extracted = work.join("rust-extracted");
    output(
        Command::new(&program)
            .arg("extract")
            .arg(&archive)
            .arg(&extracted),
    )?;
    if fs::read(extracted.join("rust-input/readme.txt"))? != b"hello from a Rust program\n" {
        return Err("the Rust program extracted the wrong data".into());
    }
    println!("Rust program outside the workspace created, listed, tested and extracted a ZIP");
    Ok(())
}

/// The manifest of the Rust program: the facade by path, as a Git
/// dependency on this revision would give it, and the workspace's patches.
fn rust_manifest(root: &Path) -> Result<String> {
    let workspace = fs::read_to_string(root.join("Cargo.toml"))?;
    let patches = section(&workspace, "[patch.crates-io]")
        .ok_or("Cargo.toml has no [patch.crates-io] section")?;
    let root_text = root
        .to_str()
        .ok_or("the workspace path is not UTF-8")?
        .replace('\\', "/");
    let patches = patches.replace("path = \"", &format!("path = \"{root_text}/"));
    Ok(format!(
        "[package]\n\
         name = \"arcforge-library-program\"\n\
         version = \"0.0.0\"\n\
         edition = \"2024\"\n\
         publish = false\n\
         \n\
         [dependencies]\n\
         arcforge-sdk = {{ path = \"{root_text}/crates/sdk\" }}\n\
         \n\
         {patches}\n\
         [workspace]\n"
    ))
}

/// A TOML section from its header to the next one, header included.
fn section(text: &str, header: &str) -> Option<String> {
    let start = text.find(&format!("\n{header}\n"))? + 1;
    let rest = &text[start..];
    let end = rest[header.len()..]
        .find("\n[")
        .map_or(rest.len(), |offset| offset + header.len() + 1);
    Some(rest[..end].to_owned())
}

/// Every locked package of the Rust program has the workspace's version.
fn same_versions(workspace: &str, program: &str) -> Result<()> {
    let packages = |lock: &str| -> BTreeSet<(String, String)> {
        lock.split("[[package]]")
            .skip(1)
            .filter_map(|block| {
                let field = |name: &str| {
                    block.lines().find_map(|line| {
                        line.strip_prefix(&format!("{name} = \""))
                            .and_then(|value| value.strip_suffix('"'))
                            .map(str::to_owned)
                    })
                };
                Some((field("name")?, field("version")?))
            })
            .collect()
    };
    let workspace = packages(workspace);
    let drifted: Vec<_> = packages(program)
        .into_iter()
        .filter(|(name, _)| name != "arcforge-library-program")
        .filter(|package| !workspace.contains(package))
        .collect();
    if !drifted.is_empty() {
        return Err(format!(
            "the Rust program resolved versions Cargo.lock does not pin: {drifted:?}"
        )
        .into());
    }
    Ok(())
}

fn run(command: &mut Command, what: &str) -> Result<()> {
    let status = command
        .status()
        .map_err(|error| format!("cannot {what}: {error}"))?;
    if !status.success() {
        return Err(format!("could not {what} ({status}): {command:?}").into());
    }
    Ok(())
}

/// The command's standard output; its error output goes to ours.
fn output(command: &mut Command) -> Result<String> {
    let result = command
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|error| format!("cannot run {command:?}: {error}"))?;
    let stdout = String::from_utf8_lossy(&result.stdout).into_owned();
    if !result.status.success() {
        return Err(format!("{command:?} failed ({}):\n{stdout}", result.status).into());
    }
    Ok(stdout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::binaries;

    #[test]
    fn the_rust_program_takes_the_workspace_patches_with_absolute_paths() -> Result<()> {
        let root = crate::workspace_root()?;
        let manifest = rust_manifest(&root)?;
        assert!(manifest.contains("[patch.crates-io]"), "{manifest}");
        assert!(!manifest.contains("path = \"vendor/"), "{manifest}");
        assert!(manifest.contains("/vendor/lzma-rust2\""), "{manifest}");
        assert!(manifest.trim_end().ends_with("[workspace]"), "{manifest}");
        Ok(())
    }

    #[test]
    fn a_version_the_workspace_does_not_lock_is_drift() {
        let lock = "[[package]]\nname = \"a\"\nversion = \"1.0.0\"\n";
        let program = "[[package]]\nname = \"a\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"arcforge-library-program\"\nversion = \"0.0.0\"\n";
        assert!(same_versions(lock, program).is_ok());
        let drifted = "[[package]]\nname = \"a\"\nversion = \"1.1.0\"\n";
        assert!(same_versions(lock, drifted).is_err());
    }

    #[test]
    fn the_package_layout_names_every_library_once() {
        for target in [
            "x86_64-unknown-linux-gnu",
            "aarch64-apple-darwin",
            "x86_64-pc-windows-msvc",
        ] {
            let files = required_files(target);
            let unique: BTreeSet<_> = files.iter().collect();
            assert_eq!(unique.len(), files.len(), "{target}");
            for (_, packaged) in binaries(target) {
                assert!(files.iter().any(|file| file == packaged), "{target}");
            }
        }
        assert!(pkg_config("1.2.3", "x86_64-unknown-linux-gnu").contains("Libs.private: -lgcc_s"));
    }
}
