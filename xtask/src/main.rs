//! Portable development commands for the ArcForge workspace.
//!
//! The workspace/xtask split follows ArtCraft; see THIRD_PARTY_NOTICES.md.

mod advisories;
mod baselines;
mod cargo_env;
mod crates_io;
mod forks;
mod gui_capture;
mod identities;
mod layers;
mod library;
mod licensing;
mod notices;
mod package;
mod rars_pin;
mod release;
mod skills;
mod variant;
mod winui;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "ArcForge workspace tooling

Usage: cargo xtask <command> [options]

  check    Check formatting, skills, dependency layers, notices, baselines, the C header, Clippy, tests and builds
  layers   Check workspace layering, headless core/CLI dependencies and the versions published libraries ask for
  notices  Verify license notice snapshot hashes match the committed inputs
  baselines  Check release/tested-baselines.json and its generated docs page
  baselines-sync  Regenerate docs/verification/tested-baselines.md from release/tested-baselines.json
  library-header  Write crates/ffi/include/arcforge.h, the C library's header, with cbindgen
  winui-sync  Write the hashes and the classes of the pinned Windows App SDK (needs network)
  winui-current  Compare the pinned Windows App SDK with the newest one and the end of its support (needs network)
  winui-runtime  Put the Windows App SDK runtime of a Windows target into a folder (needs network)
  rars-pin  Check the pinned rars commit against the stokaro/rars arcforge branch (needs Git and network)
  forks    List the changed copies of other crates that are behind upstream (needs network)
  advisories  Check Cargo.lock against the RustSec security notices (needs cargo-deny and network)
  crates-io  Package the crates that can go to crates.io now and list what the others wait for (needs network)
  skills   Verify scoped agent skills and generated Claude entry points
  skills-sync  Update generated Claude entry points from canonical skills
  build    Build the workspace with the committed dependency lockfile
  test     Run workspace tests (requires a runnable target)
  package  Build development bundles and SHA-256 checksums (optional macOS signing)
  package-deb  Build a development DEB from the inspected native Linux bundle
  package-rpm  Build a development RPM from the inspected native Linux bundle
  package-appimage  Build a development AppImage from the inspected native Linux bundle
  package-universal  Merge both macOS bundles into the universal one (macOS)
  package-store-installer-dev  Rehearse App Store installer creation and inspect its payload
  package-store-installer  Sign a store app and its installer; started by scripts/mas_package.py
  ci-matrix  Print native target/runner matrix from release/targets.json
  ci-universal-matrix  Print the runners that check the universal macOS bundle
  verify-package  Inspect and smoke-test an unpacked native development bundle
  verify-library  Build a C and a Rust program against the C library package and run them
  bench-package  Time the packaged CLI on a fixed corpus and write a report (report only)
  verify-dmg  Inspect a macOS development disk image and record native evidence (macOS)
  verify-release  Check the exact complete release assets and native evidence
  verify-msi  Install, upgrade and remove the Windows MSI on a disposable native machine
  gui-capture  Capture real workspace and first-use scenes with provenance (developer feature)
  type-capture  Compare list text with the platform's own list at the same scale (developer feature)

check/build/test: [--target TARGET] [--release] [--variant VARIANT]
package: [--target TARGET] [--release] [--sign-macos] [--variant VARIANT]
         (always uses release profile)
package-deb: [--target TARGET] [--directory BUNDLE_DIR] (default: dist; output: dist/debian)
package-rpm: [--target TARGET] [--directory BUNDLE_DIR] (default: dist; output: dist/rpm)
package-appimage: --appimage-inputs DIR [--target TARGET] [--directory BUNDLE_DIR]
                  (default: dist; output: dist/appimage)
verify-package: [--target TARGET] [--directory DIR] (default: the variant's folder)
                [--variant VARIANT] (app-store: inspects the sandboxed app and does not
                                     start it)
                [--zip-write-evidence NEW_DIR [--large-zip64]]
                [--sevenz-write-evidence NEW_DIR] [--sign-macos]
                [--conformance-evidence NEW_DIR] (independent readers for the
                                                  TAR, stream and RAR writes; needs Python)
verify-library: [--target TARGET] [--directory DIR] [--variant VARIANT] (after package;
                needs a C compiler, and pkg-config on Linux)
bench-package: --report NEW_DIR [--target TARGET] [--directory DIR] [--variant VARIANT]
verify-dmg: [--target TARGET] [--directory DIR] [--variant VARIANT] (after verify-package)
                --sign-macos the macOS packages are the full variant, without it the
                free one)
package-universal: [--directory DIR] [--variant VARIANT] [--sign-macos] (needs both macOS ZIPs of the same variant)
package-store-installer-dev: --variant app-store|unpacker-free --store-version X.Y.Z
                --store-build BUILD --report NEW_DIR [--directory BUNDLE_DIR] (macOS)
package-store-installer: the same and --store-signing FILE, which names the identities,
                their keychain and the provisioning profile
verify-release: --commit FULL_SHA [--directory DIR] [--sign-macos] (default: dist)
                [--conformance-reports DIR] (each target's TARGET.json from the provider
                                             conformance harness; required in CI)
verify-msi: --msi-evidence NEW_DIR [--target TARGET] [--directory DIR] (default: dist)
            [--opengl OPENGL32_DLL] (a software OpenGL 2.0 driver for the window checks;
                                     without it they use the machine's own driver)
            [--no-desktop] (no interactive desktop: skips the window checks, writes no evidence)
gui-capture: [--target TARGET] [--directory NEW_DIR] (requires a native display)
winui-runtime: --target TARGET --directory DIR
rars-pin: [--directory FORK_CLONE] (default: fetch the arcforge branch and upstream master)
type-capture: [--target TARGET] [--directory NEW_DIR] (requires a native display)
Other commands take no options.

package always uses the release profile. Cross-compilation requires an installed
target and its toolchain; test requires a native target or a configured runner.
VARIANT is full (the default), free (the macOS build on GitHub), app-store (the
sandboxed Mac App Store application) or unpacker-free (ArcForge Unpacker,
sandboxed too, which only opens and extracts ZIP and TAR in gzip); see
docs/decisions/build-variants.md. All but full are for macOS only. It is
never inferred, and the Cargo output and packages of each variant stay apart:
dist for full, dist-free, dist-app-store, dist-unpacker-free.
Development bundles are portable archives, not signed production installers. An
unsigned macOS package also writes an unsigned development disk image, and a
Windows package an unsigned MSI installer.";

#[derive(Debug, Default)]
struct Options {
    target: Option<String>,
    variant: Option<variant::Variant>,
    release: bool,
    directory: Option<PathBuf>,
    appimage_inputs: Option<PathBuf>,
    commit: Option<String>,
    zip_write_evidence: Option<PathBuf>,
    sevenz_write_evidence: Option<PathBuf>,
    conformance_evidence: Option<PathBuf>,
    conformance_reports: Option<PathBuf>,
    report: Option<PathBuf>,
    store_version: Option<String>,
    store_build: Option<String>,
    store_signing: Option<PathBuf>,
    large_zip64: bool,
    sign_macos: bool,
    without_universal: bool,
    msi_evidence: Option<PathBuf>,
    opengl: Option<PathBuf>,
    no_desktop: bool,
}

impl Options {
    fn variant(&self) -> variant::Variant {
        self.variant.unwrap_or_default()
    }
}

fn main() -> ExitCode {
    match execute() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask: {error}");
            ExitCode::FAILURE
        }
    }
}

fn execute() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let Some(command) = args.next() else {
        println!("{HELP}");
        return Ok(());
    };
    if command == "--help" || command == "-h" || command == "help" {
        println!("{HELP}");
        return Ok(());
    }
    let options = parse_options(args)?;
    validate_options(command.to_str().unwrap_or(""), &options)?;
    let root = workspace_root()?;
    match command.to_str() {
        Some("check") => {
            run(cargo(&root).args(["fmt", "--all", "--", "--check"]))?;
            skills::check(&root)?;
            layers::run(&root)?;
            crates_io::check_requirements(&root)?;
            licensing::run(&root)?;
            notices::run(&root)?;
            baselines::check(&root)?;
            identities::check(&root)?;
            library::check_header(&root)?;
            if options.variant().operations("clippy").is_some() {
                cargo_operation(&root, "clippy", &options)?;
            } else {
                let mut clippy = cargo(&root);
                clippy.args([
                    "clippy",
                    "--locked",
                    "--workspace",
                    "--all-targets",
                    "--all-features",
                ]);
                add_options(&root, &mut clippy, &options)?;
                clippy.args(["--", "-D", "warnings"]);
                run(&mut clippy)?;
                // As other programs build the libraries: the features of the
                // application are not united with theirs.
                let mut libraries = cargo(&root);
                libraries.args(["clippy", "--locked"]);
                libraries.args(["-p", "arcforge-sdk", "-p", library::PACKAGE]);
                add_options(&root, &mut libraries, &options)?;
                libraries.args(["--", "-D", "warnings"]);
                run(&mut libraries)?;
            }
            cargo_operation(&root, "test", &options)?;
            cargo_operation(&root, "build", &options)
        }
        Some("layers") => layers::run(&root)
            .and_then(|()| crates_io::check_requirements(&root))
            .and_then(|()| licensing::run(&root)),
        Some("notices") => notices::run(&root),
        Some("winui-sync") => winui::sync(&root),
        Some("winui-current") => winui::check_current(&root),
        Some("winui-runtime") => winui::stage(
            &root,
            options
                .target
                .as_deref()
                .ok_or("winui-runtime needs --target")?,
            options
                .directory
                .as_deref()
                .ok_or("winui-runtime needs --directory")?,
        ),
        Some("baselines") => baselines::check(&root),
        Some("baselines-sync") => baselines::sync(&root),
        Some("library-header") => library::write_header(&root),
        Some("rars-pin") => rars_pin::run(&root, options.directory.as_deref()),
        Some("crates-io") => crates_io::run(&root),
        Some("forks") => forks::run(&root),
        Some("advisories") => advisories::run(&root),
        Some("skills") => skills::check(&root),
        Some("skills-sync") => skills::sync(&root),
        Some(operation @ ("build" | "test")) => cargo_operation(&root, operation, &options),
        Some("package") => package::run(&root, &options),
        Some("package-deb") => release::debian::package(&root, &options),
        Some("package-rpm") => release::rpm::package(&root, &options),
        Some("package-appimage") => release::appimage::package(&root, &options),
        Some("package-universal") => package::universal::run(&root, &options),
        Some("package-store-installer-dev" | "package-store-installer") => {
            release::store_installer::package(&root, &options)
        }
        Some("ci-matrix") => release::matrix(&root),
        Some("ci-universal-matrix") => release::universal_matrix(&root),
        Some("verify-package") => release::verify_package(&root, &options),
        Some("verify-library") => release::verify_library(&root, &options),
        Some("bench-package") => release::bench::bench_package(&root, &options),
        Some("verify-dmg") => release::disk_image::verify(&root, &options),
        Some("verify-release") => release::verify_release(&root, &options),
        Some("verify-msi") => release::msi::verify_msi(&root, &options),
        Some("gui-capture") => gui_capture::run(&root, &options),
        Some("type-capture") => gui_capture::type_capture::run(&root, &options),
        _ => Err(format!("unknown command {:?}; use cargo xtask --help", command).into()),
    }
}

fn parse_options(args: impl Iterator<Item = OsString>) -> Result<Options> {
    let mut args = args;
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--release") => {
                if options.release {
                    return Err("--release may be supplied only once".into());
                }
                options.release = true;
            }
            Some("--sign-macos") => {
                if options.sign_macos {
                    return Err("--sign-macos may be supplied only once".into());
                }
                options.sign_macos = true;
            }
            Some("--without-universal") => {
                if options.without_universal {
                    return Err("--without-universal may be supplied only once".into());
                }
                options.without_universal = true;
            }
            Some("--directory") => {
                if options.directory.is_some() {
                    return Err("--directory may be supplied only once".into());
                }
                let path = args.next().ok_or("--directory requires a path")?;
                if path.is_empty() {
                    return Err("--directory requires a nonempty path".into());
                }
                options.directory = Some(PathBuf::from(path));
            }
            Some("--appimage-inputs") => {
                if options.appimage_inputs.is_some() {
                    return Err("--appimage-inputs may be supplied only once".into());
                }
                let path = args
                    .next()
                    .filter(|path| !path.is_empty() && !path.as_encoded_bytes().starts_with(b"--"))
                    .ok_or("--appimage-inputs requires a directory")?;
                options.appimage_inputs = Some(PathBuf::from(path));
            }
            Some("--zip-write-evidence") => {
                if options.zip_write_evidence.is_some() {
                    return Err("--zip-write-evidence may be supplied only once".into());
                }
                let path = args
                    .next()
                    .filter(|path| !path.is_empty() && !path.as_encoded_bytes().starts_with(b"--"))
                    .ok_or("--zip-write-evidence requires a new output directory")?;
                options.zip_write_evidence = Some(PathBuf::from(path));
            }
            Some("--sevenz-write-evidence") => {
                if options.sevenz_write_evidence.is_some() {
                    return Err("--sevenz-write-evidence may be supplied only once".into());
                }
                let path = args
                    .next()
                    .filter(|path| !path.is_empty() && !path.as_encoded_bytes().starts_with(b"--"))
                    .ok_or("--sevenz-write-evidence requires a new output directory")?;
                options.sevenz_write_evidence = Some(PathBuf::from(path));
            }
            Some("--conformance-reports") => {
                if options.conformance_reports.is_some() {
                    return Err("--conformance-reports may be supplied only once".into());
                }
                let path = args
                    .next()
                    .filter(|path| !path.is_empty() && !path.as_encoded_bytes().starts_with(b"--"))
                    .ok_or("--conformance-reports requires a directory")?;
                options.conformance_reports = Some(PathBuf::from(path));
            }
            Some("--store-signing") => {
                if options.store_signing.is_some() {
                    return Err("--store-signing may be supplied only once".into());
                }
                let path = args
                    .next()
                    .filter(|path| !path.is_empty() && !path.as_encoded_bytes().starts_with(b"--"))
                    .ok_or("--store-signing requires a file")?;
                options.store_signing = Some(PathBuf::from(path));
            }
            Some(flag @ ("--store-version" | "--store-build")) => {
                let slot = if flag == "--store-version" {
                    &mut options.store_version
                } else {
                    &mut options.store_build
                };
                if slot.is_some() {
                    return Err(format!("{flag} may be supplied only once").into());
                }
                let value = args
                    .next()
                    .and_then(|value| value.into_string().ok())
                    .ok_or_else(|| format!("{flag} requires a numeric version string"))?;
                *slot = Some(value);
            }
            Some("--report") => {
                if options.report.is_some() {
                    return Err("--report may be supplied only once".into());
                }
                let path = args
                    .next()
                    .filter(|path| !path.is_empty() && !path.as_encoded_bytes().starts_with(b"--"))
                    .ok_or("--report requires a new output directory")?;
                options.report = Some(PathBuf::from(path));
            }
            Some("--conformance-evidence") => {
                if options.conformance_evidence.is_some() {
                    return Err("--conformance-evidence may be supplied only once".into());
                }
                let path = args
                    .next()
                    .filter(|path| !path.is_empty() && !path.as_encoded_bytes().starts_with(b"--"))
                    .ok_or("--conformance-evidence requires a new output directory")?;
                options.conformance_evidence = Some(PathBuf::from(path));
            }
            Some(flag @ ("--msi-evidence" | "--opengl")) => {
                let slot = if flag == "--msi-evidence" {
                    &mut options.msi_evidence
                } else {
                    &mut options.opengl
                };
                if slot.is_some() {
                    return Err(format!("{flag} may be supplied only once").into());
                }
                let path = args
                    .next()
                    .filter(|path| !path.is_empty() && !path.as_encoded_bytes().starts_with(b"--"))
                    .ok_or_else(|| format!("{flag} requires a path"))?;
                *slot = Some(PathBuf::from(path));
            }
            Some("--no-desktop") => {
                if options.no_desktop {
                    return Err("--no-desktop may be supplied only once".into());
                }
                options.no_desktop = true;
            }
            Some("--large-zip64") => {
                if options.large_zip64 {
                    return Err("--large-zip64 may be supplied only once".into());
                }
                options.large_zip64 = true;
            }
            Some("--commit") => {
                if options.commit.is_some() {
                    return Err("--commit may be supplied only once".into());
                }
                let commit = args
                    .next()
                    .ok_or("--commit requires a full Git SHA")?
                    .into_string()
                    .map_err(|_| "commit must be valid UTF-8")?;
                if !release::valid_commit(&commit) {
                    return Err("--commit requires a full lowercase 40-character Git SHA".into());
                }
                options.commit = Some(commit);
            }
            Some("--variant") => {
                if options.variant.is_some() {
                    return Err("--variant may be supplied only once".into());
                }
                let name = args.next().ok_or("--variant requires a name")?;
                options.variant = Some(variant::Variant::parse(&name.to_string_lossy())?);
            }
            Some("--target") => {
                if options.target.is_some() {
                    return Err("--target may be supplied only once".into());
                }
                let target = args
                    .next()
                    .ok_or("--target requires a Rust target triple")?;
                let target = target
                    .into_string()
                    .map_err(|_| "target must be valid UTF-8")?;
                if target.is_empty()
                    || !target
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
                {
                    return Err("target must be a Rust target triple".into());
                }
                options.target = Some(target);
            }
            _ => return Err(format!("unrecognized argument {arg:?}").into()),
        }
    }
    Ok(options)
}

fn validate_options(command: &str, options: &Options) -> Result<()> {
    let supports_target = matches!(
        command,
        "check"
            | "build"
            | "test"
            | "package"
            | "package-deb"
            | "package-rpm"
            | "package-appimage"
            | "verify-package"
            | "verify-library"
            | "bench-package"
            | "verify-dmg"
            | "verify-msi"
            | "gui-capture"
            | "type-capture"
            | "winui-runtime"
    );
    let supports_release = matches!(command, "check" | "build" | "test" | "package");
    let supports_directory = matches!(
        command,
        "verify-package"
            | "verify-library"
            | "package-deb"
            | "package-rpm"
            | "package-appimage"
            | "package-universal"
            | "bench-package"
            | "verify-dmg"
            | "verify-release"
            | "verify-msi"
            | "gui-capture"
            | "type-capture"
            | "rars-pin"
            | "package-store-installer-dev"
            | "package-store-installer"
            | "winui-runtime"
    );
    let supports_variant = matches!(
        command,
        "check"
            | "build"
            | "test"
            | "package"
            | "package-universal"
            | "verify-package"
            | "verify-library"
            | "verify-dmg"
            | "bench-package"
            | "package-store-installer-dev"
            | "package-store-installer"
    );
    let store_installer = matches!(
        command,
        "package-store-installer-dev" | "package-store-installer"
    );
    if (options.target.is_some() && !supports_target)
        || (options.variant.is_some() && !supports_variant)
        || (options.release && !supports_release)
        || (options.directory.is_some() && !supports_directory)
        || (options.appimage_inputs.is_some() && command != "package-appimage")
        || (options.commit.is_some() && command != "verify-release")
        || (options.sign_macos
            && !matches!(
                command,
                "package" | "package-universal" | "verify-package" | "verify-release"
            ))
        || (options.without_universal && command != "verify-release")
        || ((options.zip_write_evidence.is_some()
            || options.sevenz_write_evidence.is_some()
            || options.conformance_evidence.is_some()
            || options.large_zip64)
            && command != "verify-package")
        || ((options.msi_evidence.is_some() || options.opengl.is_some() || options.no_desktop)
            && command != "verify-msi")
        || (options.report.is_some() && command != "bench-package" && !store_installer)
        || ((options.store_version.is_some() || options.store_build.is_some()) && !store_installer)
        || (options.store_signing.is_some() && command != "package-store-installer")
        || (options.conformance_reports.is_some() && command != "verify-release")
    {
        return Err(format!("unsupported option for {command}; use cargo xtask --help").into());
    }
    let variant = options.variant();
    if store_installer {
        release::store_installer::validate_options(command, options)?;
    }
    if options.sign_macos && variant != variant::Variant::Full {
        return Err(format!(
            "only the full variant is signed with a Developer ID, not {}",
            variant.name()
        )
        .into());
    }
    if variant.sandboxed()
        && (matches!(command, "verify-dmg" | "bench-package")
            || options.zip_write_evidence.is_some()
            || options.sevenz_write_evidence.is_some()
            || options.conformance_evidence.is_some())
    {
        return Err(format!(
            "the {} variant is sandboxed, so its code is not started to record evidence",
            variant.name()
        )
        .into());
    }
    if command == "verify-msi" && options.msi_evidence.is_none() {
        return Err("verify-msi requires --msi-evidence NEW_DIR".into());
    }
    if command == "bench-package" && options.report.is_none() {
        return Err("bench-package requires --report NEW_DIR".into());
    }
    if command == "verify-release"
        && options.conformance_reports.is_none()
        && reports_required(std::env::var("CI").ok().as_deref())
    {
        return Err("in CI, verify-release requires --conformance-reports DIR with every target's provider conformance report".into());
    }
    if command == "verify-release" && options.commit.is_none() {
        return Err("verify-release requires --commit FULL_SHA".into());
    }
    if options.sign_macos && options.without_universal {
        return Err(
            "a signed macOS release includes the universal bundle; drop --without-universal".into(),
        );
    }
    if options.large_zip64 && options.zip_write_evidence.is_none() {
        return Err("--large-zip64 requires --zip-write-evidence NEW_DIR".into());
    }
    Ok(())
}

/// Whether verify-release must check the provider conformance reports:
/// always in CI, where every native leg uploads one; optional locally.
fn reports_required(ci: Option<&str>) -> bool {
    ci.is_some_and(|value| value.eq_ignore_ascii_case("true"))
}

fn workspace_root() -> Result<PathBuf> {
    let directory = std::env::current_dir()?;
    let output = cargo(&directory)
        .args(["locate-project", "--workspace", "--message-format", "json"])
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "could not locate the Cargo workspace from {}: {}",
            directory.display(),
            String::from_utf8_lossy(&output.stderr).trim_end()
        )
        .into());
    }
    let project: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    project["root"]
        .as_str()
        .map(Path::new)
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .ok_or_else(|| "cargo locate-project did not report a workspace manifest path".into())
}

fn cargo(root: &Path) -> Command {
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.current_dir(root);
    cargo_env::without_cargo_run_vars(&mut command);
    command
}

fn add_options(root: &Path, command: &mut Command, options: &Options) -> Result<()> {
    if let Some(target) = &options.target {
        command.args(["--target", target]);
    }
    if options.release {
        command.arg("--release");
    }
    options
        .variant()
        .configure(root, options.target.as_deref(), command)
}

fn cargo_operation(root: &Path, operation: &str, options: &Options) -> Result<()> {
    let Some(operations) = options.variant().operations(operation) else {
        let mut command = cargo(root);
        command.args([operation, "--locked", "--workspace", "--all-features"]);
        add_options(root, &mut command, options)?;
        return run(&mut command);
    };
    for operation in operations {
        let mut command = cargo(root);
        command
            .args(&operation.arguments)
            .args(["--locked", "--all-features"]);
        add_options(root, &mut command, options)?;
        if !operation.after.is_empty() {
            command.arg("--").args(&operation.after);
        }
        run(&mut command)?;
    }
    Ok(())
}

fn run(command: &mut Command) -> Result<()> {
    eprintln!("$ {command:?}");
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("command failed with {status}: {command:?}").into())
    }
}

fn metadata(root: &Path, resolve_dependencies: bool) -> Result<serde_json::Value> {
    let mut command = cargo(root);
    command.args([
        "metadata",
        "--locked",
        "--format-version",
        "1",
        "--all-features",
    ]);
    if !resolve_dependencies {
        command.arg("--no-deps");
    }
    // Do not filter the platform: rules cover target-specific dependencies too.
    let output = command.output()?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conformance_reports_are_required_in_ci_only() {
        assert!(reports_required(Some("true")));
        assert!(!reports_required(None));
        assert!(!reports_required(Some("")));
        let reports = Options {
            conformance_reports: Some(PathBuf::from("reports")),
            ..Options::default()
        };
        assert!(validate_options("verify-package", &reports).is_err());
        assert!(validate_options("bench-package", &reports).is_err());
    }

    #[test]
    fn rejects_incomplete_or_ambiguous_targets() {
        for args in [
            vec!["--target"],
            vec!["--target", "../elsewhere"],
            vec!["--target", "x86_64-unknown-linux-gnu", "--target", "other"],
        ] {
            assert!(parse_options(args.into_iter().map(OsString::from)).is_err());
        }
    }

    #[test]
    fn the_variant_is_explicit_and_unambiguous() -> Result<()> {
        let parse = |args: &[&str]| parse_options(args.iter().map(OsString::from));
        for args in [
            &["--variant"][..],
            &["--variant", "store"],
            &["--variant", "full", "--variant", "app-store"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
        assert_eq!(parse(&[])?.variant(), variant::Variant::Full);
        let store = parse(&["--variant", "app-store"])?;
        assert_eq!(store.variant(), variant::Variant::AppStore);
        for command in ["check", "build", "test", "package", "verify-package"] {
            validate_options(command, &store)?;
        }
        let free = parse(&["--variant", "free"])?;
        for command in [
            "check",
            "build",
            "test",
            "package",
            "verify-package",
            "verify-dmg",
        ] {
            validate_options(command, &free)?;
        }
        let unpacker = parse(&["--variant", "unpacker-free"])?;
        for command in ["check", "build", "test", "package", "verify-package"] {
            validate_options(command, &unpacker)?;
        }
        for command in ["verify-dmg", "bench-package"] {
            let error = validate_options(command, &unpacker)
                .unwrap_err()
                .to_string();
            assert!(error.contains("is sandboxed"), "{error}");
        }
        // The release gate knows the variant of each target.
        for command in ["verify-release", "notices"] {
            let error = validate_options(command, &store).unwrap_err().to_string();
            assert!(error.contains("unsupported option"), "{error}");
        }
        let error = validate_options("verify-dmg", &store)
            .unwrap_err()
            .to_string();
        assert!(error.contains("is sandboxed"), "{error}");
        let signed = parse(&["--variant", "free", "--sign-macos"])?;
        let error = validate_options("package", &signed)
            .unwrap_err()
            .to_string();
        assert!(error.contains("only the full variant is signed"), "{error}");
        for extra in [
            &["--sign-macos"][..],
            &["--zip-write-evidence", "new"],
            &["--sevenz-write-evidence", "new"],
            &["--conformance-evidence", "new"],
        ] {
            let args = [&["--variant", "app-store"], extra].concat();
            assert!(
                validate_options("verify-package", &parse(&args)?).is_err(),
                "{extra:?}"
            );
            let args = [&["--variant", "full"], extra].concat();
            validate_options("verify-package", &parse(&args)?)?;
        }
        Ok(())
    }

    #[test]
    fn the_store_installer_requires_store_identity_and_explicit_version_and_build() -> Result<()> {
        let parse = |arguments: &[&str]| parse_options(arguments.iter().map(OsString::from));
        let values = [
            "--store-version",
            "1.4.0",
            "--store-build",
            "23.1",
            "--report",
            "new",
        ];
        let args = [&["--variant", "app-store"][..], &values].concat();
        let options = parse(&args)?;
        validate_options("package-store-installer-dev", &options)?;
        assert!(validate_options("package", &options).is_err());
        // The rehearsal takes no identities, and the signed package needs them.
        let error = validate_options("package-store-installer", &options).unwrap_err();
        assert!(error.to_string().contains("--store-signing"), "{error}");
        let signed = parse(&[&args[..], &["--store-signing", "signing.json"]].concat())?;
        validate_options("package-store-installer", &signed)?;
        for command in ["package-store-installer-dev", "package"] {
            assert!(validate_options(command, &signed).is_err(), "{command}");
        }
        for variant in ["full", "free"] {
            let args = [&["--variant", variant][..], &values].concat();
            assert!(validate_options("package-store-installer-dev", &parse(&args)?).is_err());
        }
        for args in [
            vec!["--variant", "unpacker-free"],
            vec![
                "--variant",
                "app-store",
                "--store-version",
                "1.0.0",
                "--report",
                "new",
            ],
            vec![
                "--variant",
                "app-store",
                "--store-version",
                "1.0.0",
                "--store-build",
                "23",
            ],
            vec![
                "--variant",
                "app-store",
                "--store-version",
                "1.0.0-dev",
                "--store-build",
                "23",
                "--report",
                "new",
            ],
        ] {
            assert!(
                parse(&args)
                    .and_then(|options| validate_options("package-store-installer-dev", &options))
                    .is_err(),
                "{args:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn release_flags_are_unambiguous_and_command_specific() -> Result<()> {
        for args in [
            vec!["--commit"],
            vec!["--commit", "HEAD"],
            vec!["--directory"],
            vec!["--directory", ""],
            vec!["--zip-write-evidence", "--large-zip64"],
            vec!["--large-zip64", "--large-zip64"],
            vec!["--release", "--release"],
            vec!["--sign-macos", "--sign-macos"],
            vec!["--without-universal", "--without-universal"],
        ] {
            assert!(parse_options(args.into_iter().map(OsString::from)).is_err());
        }
        let options = parse_options(
            ["--target", "x86_64-unknown-linux-gnu"]
                .into_iter()
                .map(OsString::from),
        )?;
        assert!(validate_options("verify-package", &options).is_ok());
        assert!(validate_options("gui-capture", &options).is_ok());
        assert!(validate_options("verify-dmg", &options).is_ok());
        assert!(validate_options("verify-release", &options).is_err());
        assert!(validate_options("ci-matrix", &options).is_err());
        assert!(validate_options("verify-release", &Options::default()).is_err());
        let signing = parse_options(["--sign-macos"].into_iter().map(OsString::from))?;
        assert!(validate_options("package", &signing).is_ok());
        assert!(validate_options("verify-package", &signing).is_ok());
        assert!(validate_options("check", &signing).is_err());
        assert!(validate_options("package-universal", &signing).is_ok());
        assert!(validate_options("package-universal", &options).is_err());
        assert!(validate_options("ci-universal-matrix", &options).is_err());
        // A release that includes the signed macOS bundles includes the
        // universal one.
        let mut without = Options {
            commit: Some("0".repeat(40)),
            conformance_reports: Some("reports".into()),
            without_universal: true,
            ..Options::default()
        };
        assert!(validate_options("verify-release", &without).is_ok());
        without.sign_macos = true;
        assert!(validate_options("verify-release", &without).is_err());
        let without = parse_options(["--without-universal"].into_iter().map(OsString::from))?;
        assert!(validate_options("package-universal", &without).is_err());
        // A development disk image is unsigned by definition.
        assert!(validate_options("verify-dmg", &signing).is_err());
        let large_only = parse_options(["--large-zip64"].into_iter().map(OsString::from))?;
        assert!(validate_options("verify-package", &large_only).is_err());
        let zip_writes = parse_options(
            ["--zip-write-evidence", "zip-conformance", "--large-zip64"]
                .into_iter()
                .map(OsString::from),
        )?;
        assert!(validate_options("verify-package", &zip_writes).is_ok());
        assert!(validate_options("verify-release", &zip_writes).is_err());
        let msi = parse_options(
            [
                "--msi-evidence",
                "msi",
                "--opengl",
                "opengl32.dll",
                "--no-desktop",
            ]
            .into_iter()
            .map(OsString::from),
        )?;
        assert!(validate_options("verify-msi", &msi).is_ok());
        assert!(validate_options("verify-package", &msi).is_err());
        assert!(validate_options("verify-msi", &Options::default()).is_err());
        for args in [
            vec!["--msi-evidence"],
            vec!["--msi-evidence", "--no-desktop"],
            vec!["--opengl", "a.dll", "--opengl", "b.dll"],
            vec!["--no-desktop", "--no-desktop"],
        ] {
            assert!(parse_options(args.into_iter().map(OsString::from)).is_err());
        }
        assert!(
            validate_options(
                "gui-capture",
                &Options {
                    directory: Some("new-native-captures".into()),
                    ..Options::default()
                }
            )
            .is_ok()
        );
        assert!(
            validate_options(
                "gui-capture",
                &Options {
                    release: true,
                    ..Options::default()
                }
            )
            .is_err()
        );
        Ok(())
    }
}
