//! The C library of crates/ffi (#397): its header, written by cbindgen,
//! and the library package `cargo xtask package` writes beside a bundle.
//! `release::library` inspects the package and runs programs against it.

use std::fs;
use std::path::Path;

use crate::Result;
use crate::release::Target;

/// The committed header, relative to the workspace root.
pub(crate) const HEADER: &str = "crates/ffi/include/arcforge.h";
/// The Cargo package of the C library.
pub(crate) const PACKAGE: &str = "arcforge-ffi";
/// The C program `verify-library` builds against a package.
pub(crate) const C_PROGRAM: &str = "crates/ffi/tests/c/arcforge_test.c";
/// The XCFramework of the static library, for Xcode and Swift packages.
pub(crate) const XCFRAMEWORK: &str = "ArcForge.xcframework";
/// A Clang module, so Swift can import the header from the XCFramework.
const MODULE_MAP: &str = "module ArcForge {\n    header \"arcforge.h\"\n    export *\n}\n";

/// The header cbindgen writes from the crate's sources and settings.
fn generate(root: &Path) -> Result<String> {
    let crate_dir = root.join("crates/ffi");
    let config = cbindgen::Config::from_file(crate_dir.join("cbindgen.toml"))
        .map_err(|error| format!("crates/ffi/cbindgen.toml: {error}"))?;
    let bindings = cbindgen::Builder::new()
        .with_config(config)
        .with_src(crate_dir.join("src/lib.rs"))
        .generate()
        .map_err(|error| format!("cbindgen could not read crates/ffi: {error}"))?;
    let mut bytes = Vec::new();
    bindings.write(&mut bytes);
    Ok(String::from_utf8(bytes)?)
}

/// `cargo xtask library-header`: write the header.
pub(crate) fn write_header(root: &Path) -> Result<()> {
    let header = generate(root)?;
    let path = root.join(HEADER);
    fs::write(&path, header)?;
    println!("wrote {}", path.display());
    Ok(())
}

/// Part of `cargo xtask check`: the committed header is what cbindgen
/// writes from the committed sources.
pub(crate) fn check_header(root: &Path) -> Result<()> {
    let expected = generate(root)?;
    let committed = fs::read_to_string(root.join(HEADER))
        .map_err(|error| format!("{HEADER}: {error}; run cargo xtask library-header"))?;
    if committed.replace("\r\n", "\n") != expected {
        return Err(format!(
            "{HEADER} does not match crates/ffi; run cargo xtask library-header and commit it"
        )
        .into());
    }
    println!("library header matches crates/ffi");
    Ok(())
}

/// The libraries Cargo writes for `target` and where the package puts
/// them. The soname and install name, set in crates/ffi/build.rs, name the
/// packaged file, not Cargo's.
pub(crate) fn binaries(target: &str) -> &'static [(&'static str, &'static str)] {
    if target.contains("windows") {
        &[
            ("libarcforge.dll", "bin/libarcforge.dll"),
            // The import library records the DLL's name, libarcforge.dll.
            ("libarcforge.dll.lib", "lib/libarcforge.lib"),
            ("libarcforge.lib", "lib/libarcforge_static.lib"),
        ]
    } else if target.contains("apple") {
        &[
            ("liblibarcforge.dylib", "lib/libarcforge.0.dylib"),
            ("liblibarcforge.a", "lib/libarcforge.a"),
        ]
    } else {
        &[
            ("liblibarcforge.so", "lib/libarcforge.so.0"),
            ("liblibarcforge.a", "lib/libarcforge.a"),
        ]
    }
}

/// The import library of the `windows-targets` 0.52 crates, which
/// `cap-std` reaches through `windows-sys` 0.59. Its functions are linked by
/// this name, which no Windows SDK has, so the package carries the file.
pub(crate) const WINDOWS_IMPORT_LIBRARY: &str = "windows.0.52.0.lib";

/// What a program links besides the static library, as rustc's
/// `--print native-static-libs` reports it. `verify-library` links the C
/// program statically with exactly these, so a new requirement fails there.
/// The static C runtime, `libcmt`, is the default of a `/MT` program.
pub(crate) fn static_libraries(target: &str) -> &'static [&'static str] {
    if target.contains("windows") {
        &[
            WINDOWS_IMPORT_LIBRARY,
            "kernel32.lib",
            "ntdll.lib",
            "userenv.lib",
            "ws2_32.lib",
            "dbghelp.lib",
            "synchronization.lib",
        ]
    } else if target.contains("apple") {
        &[
            "-framework",
            "Security",
            "-framework",
            "CoreFoundation",
            "-framework",
            "Foundation",
            "-lobjc",
            "-liconv",
            "-lSystem",
            "-lc",
            "-lm",
        ]
    } else {
        &[
            "-lgcc_s",
            "-lutil",
            "-lrt",
            "-lpthread",
            "-lm",
            "-ldl",
            "-lc",
        ]
    }
}

/// Every file a library package of `target` holds, beside its notices.
pub(crate) fn required_files(target: &str) -> Vec<String> {
    let mut files: Vec<String> = [
        "include/arcforge.h",
        "README.md",
        "LICENSE",
        "NOTICE",
        "THIRD_PARTY_NOTICES.md",
        "DEPENDENCIES.json",
        "BUILD-INFO.json",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    files.extend(binaries(target).iter().map(|(_, path)| (*path).to_owned()));
    if target.contains("linux") {
        files.push("lib/libarcforge.so".to_owned());
        files.push("lib/pkgconfig/arcforge.pc".to_owned());
    }
    if target.contains("apple") {
        files.push(format!("{XCFRAMEWORK}/Info.plist"));
    }
    if target.contains("windows") {
        files.push(format!("lib/{WINDOWS_IMPORT_LIBRARY}"));
    }
    files
}

/// The import library [`WINDOWS_IMPORT_LIBRARY`] of `target`, from the
/// `windows_*_msvc` crate in the locked dependency graph.
fn windows_import_library(root: &Path, target: &str) -> Result<std::path::PathBuf> {
    let crate_name = if target.starts_with("aarch64") {
        "windows_aarch64_msvc"
    } else {
        "windows_x86_64_msvc"
    };
    let metadata = crate::metadata(root, true)?;
    let mut found = Vec::new();
    for package in metadata["packages"].as_array().into_iter().flatten() {
        if package["name"] != crate_name {
            continue;
        }
        let manifest = package["manifest_path"]
            .as_str()
            .ok_or("cargo metadata gave a package without a manifest path")?;
        let candidate = Path::new(manifest)
            .with_file_name("lib")
            .join(WINDOWS_IMPORT_LIBRARY);
        if candidate.is_file() {
            found.push(candidate);
        }
    }
    match found.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(format!("no {crate_name} package holds lib/{WINDOWS_IMPORT_LIBRARY}").into()),
        _ => Err(format!("several {crate_name} packages hold {WINDOWS_IMPORT_LIBRARY}").into()),
    }
}

/// The functions the header declares: each identifier that a `(` follows,
/// outside comments and typedefs, such as the callback's.
pub(crate) fn exports(header: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in header.lines() {
        let line = line.trim_start();
        if line.starts_with("//") || line.starts_with('*') || line.starts_with("typedef") {
            continue;
        }
        let mut rest = line;
        while let Some(start) = rest.find("arcforge_") {
            let tail = &rest[start..];
            let end = tail
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(tail.len());
            if tail[end..].starts_with('(') {
                names.push(tail[..end].to_owned());
            }
            rest = &tail[end..];
        }
    }
    names.sort();
    names.dedup();
    names
}

/// `-larcforge` finds this GNU ld script and links the versioned library
/// it names, as glibc's libc.so does: the package holds no symbolic links.
pub(crate) const LINKER_SCRIPT: &str = "/* GNU ld script: -larcforge links the library by its versioned name. */\nINPUT(libarcforge.so.0)\n";

/// The pkg-config file, relative to its own folder so that the package
/// works wherever it is unpacked.
pub(crate) fn pkg_config(version: &str, target: &str) -> String {
    format!(
        "prefix=${{pcfiledir}}/../..\n\
         libdir=${{prefix}}/lib\n\
         includedir=${{prefix}}/include\n\
         \n\
         Name: arcforge\n\
         Description: ArcForge archive operations: list, test, extract, create and edit archives\n\
         Version: {version}\n\
         Libs: -L${{libdir}} -larcforge\n\
         Libs.private: {}\n\
         Cflags: -I${{includedir}}\n",
        static_libraries(target).join(" ")
    )
}

/// Stage the library package of `delivery` in `work` and write it into
/// `dist` with its checksum: the libraries from the Cargo output in
/// `binary_dir`, and the build records of the bundle staged in `bundle`.
pub(crate) fn package(
    root: &Path,
    delivery: &Target,
    binary_dir: &Path,
    bundle: &Path,
    work: &Path,
    dist: &Path,
) -> Result<()> {
    let (Some(stem), Some(filename)) = (delivery.library_stem(), delivery.library_filename())
    else {
        return Ok(());
    };
    let target = &delivery.target;
    let staging = work.join(&stem);
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    fs::create_dir_all(&staging)?;
    for (built, packaged) in binaries(target) {
        crate::package::copy_file(&binary_dir.join(built), &staging.join(packaged))?;
    }
    // The shared library: the target's machine code, complete, and on
    // Windows with every function of the header and the static C runtime.
    let (_, shared) = binaries(target)[0];
    let shared = staging.join(shared);
    crate::package::verify_binary(&shared, target)?;
    crate::package::verify_complete(&shared, target)?;
    if target.contains("linux") {
        let soname = crate::package::elf_soname(&fs::read(&shared)?)?;
        if soname.as_deref() != Some("libarcforge.so.0") {
            return Err(format!("libarcforge.so.0 records the soname {soname:?}").into());
        }
    }
    if target.contains("windows") {
        let exports = exports(&fs::read_to_string(root.join(HEADER))?);
        let exports: Vec<&str> = exports.iter().map(String::as_str).collect();
        crate::package::verify_library(&shared, target, &exports)?;
        crate::package::copy_file(
            &windows_import_library(root, target)?,
            &staging.join("lib").join(WINDOWS_IMPORT_LIBRARY),
        )?;
    }
    crate::package::copy_file(&root.join(HEADER), &staging.join("include/arcforge.h"))?;
    crate::package::copy_file(&root.join("docs/library.md"), &staging.join("README.md"))?;
    for filename in ["LICENSE", "NOTICE", "THIRD_PARTY_NOTICES.md"] {
        crate::package::copy_file(&root.join(filename), &staging.join(filename))?;
    }
    crate::package::copy_directory(&root.join("licenses"), &staging.join("licenses"))?;
    for filename in ["DEPENDENCIES.json", "BUILD-INFO.json"] {
        crate::package::copy_file(&bundle.join(filename), &staging.join(filename))?;
    }
    if target.contains("linux") {
        fs::write(staging.join("lib/libarcforge.so"), LINKER_SCRIPT)?;
        let pkgconfig = staging.join("lib/pkgconfig");
        fs::create_dir_all(&pkgconfig)?;
        fs::write(
            pkgconfig.join("arcforge.pc"),
            pkg_config(crate::release::VERSION, target),
        )?;
    }
    if target.contains("apple") {
        xcframework(&staging, work)?;
    }
    for file in required_files(target) {
        if !staging.join(&file).is_file() {
            return Err(format!("the library package has no {file}").into());
        }
    }

    fs::create_dir_all(dist)?;
    let archive = dist.join(&filename);
    let partial = dist.join(format!("{filename}.partial"));
    crate::release::remove_if_present(&partial)?;
    if delivery.archive == "tar.gz" {
        crate::package::write_tar(&staging, &stem, &partial)?;
    } else {
        crate::package::write_zip(&staging, &stem, &partial)?;
    }
    crate::release::remove_if_present(&archive)?;
    fs::rename(&partial, &archive)?;
    crate::package::write_checksum(&archive)
}

/// Write the XCFramework of the staged static library with xcodebuild.
fn xcframework(staging: &Path, work: &Path) -> Result<()> {
    let headers = work.join("xcframework-headers");
    if headers.exists() {
        fs::remove_dir_all(&headers)?;
    }
    fs::create_dir_all(&headers)?;
    crate::package::copy_file(
        &staging.join("include/arcforge.h"),
        &headers.join("arcforge.h"),
    )?;
    fs::write(headers.join("module.modulemap"), MODULE_MAP)?;
    let mut command = std::process::Command::new("xcodebuild");
    command
        .arg("-create-xcframework")
        .arg("-library")
        .arg(staging.join("lib/libarcforge.a"))
        .arg("-headers")
        .arg(&headers)
        .arg("-output")
        .arg(staging.join(XCFRAMEWORK));
    crate::run(&mut command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_declares_the_exported_functions() -> Result<()> {
        let root = crate::workspace_root()?;
        let names = exports(&fs::read_to_string(root.join(HEADER))?);
        for name in [
            "arcforge_version",
            "arcforge_job_new",
            "arcforge_job_set_progress",
            "arcforge_archive_open",
            "arcforge_archive_folder",
            "arcforge_archive_reads",
            "arcforge_reads_free",
            "arcforge_reads_open",
            "arcforge_member_read_at",
            "arcforge_member_free",
            "arcforge_member_size",
            "arcforge_archive_cache",
            "arcforge_cache_prepare",
            "arcforge_cache_read_at",
            "arcforge_cache_clear",
            "arcforge_cache_files",
            "arcforge_cache_bytes",
            "arcforge_cache_free",
            "arcforge_folder_free",
            "arcforge_folder_get",
            "arcforge_folder_child",
            "arcforge_folder_lookup",
            "arcforge_folder_for_entry",
            "arcforge_folder_omission_count",
            "arcforge_folder_omission_at",
            "arcforge_archive_extract",
            "arcforge_create",
            "arcforge_string_free",
        ] {
            assert!(names.iter().any(|found| found == name), "{name}: {names:?}");
        }
        assert!(!names.iter().any(|name| name == "arcforge_progress_fn"));
        let source = fs::read_to_string(root.join("crates/ffi/src/abi.rs"))?;
        assert_eq!(
            names.len(),
            source.matches("#[unsafe(no_mangle)]").count(),
            "{names:?}"
        );
        Ok(())
    }
}
