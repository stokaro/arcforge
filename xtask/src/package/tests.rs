use super::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after Unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "arcforge-package-test-{}-{timestamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).expect("create isolated test directory");
        Self(path)
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn bundles_preserve_names_bytes_permissions_and_repeatable_archives() -> Result<()> {
    let directory = TestDirectory::new();
    let staging = directory.0.join("stage");
    fs::create_dir_all(staging.join("folder"))?;
    fs::write(staging.join("folder/žluťoučký.txt"), b"archive payload")?;
    fs::write(staging.join("afc"), b"executable payload")?;
    fs::write(staging.join("empty.txt"), b"")?;
    let service_menus = [
        DOLPHIN_SERVICE_MENU,
        DOLPHIN_ARCHIVE_MENU,
        DOLPHIN_FOLDER_MENU,
    ];
    for service in service_menus {
        let destination = staging.join(service);
        fs::create_dir_all(destination.parent().unwrap())?;
        fs::write(destination, b"[Desktop Entry]\nType=Service\n")?;
    }
    let first = directory.0.join("first.zip");
    let second = directory.0.join("second.zip");
    write_zip(&staging, "bundle", &first)?;
    write_zip(&staging, "bundle", &second)?;
    assert_eq!(hash_file(&first)?, hash_file(&second)?);
    let mut zip = zip::ZipArchive::new(File::open(first)?)?;
    assert_eq!(zip.len(), 6);
    for index in 0..zip.len() {
        let entry = zip.by_index(index)?;
        assert_eq!(entry.system(), zip::System::Unix);
        assert_eq!(entry.compression(), zip::CompressionMethod::Stored);
        assert_eq!(entry.last_modified(), Some(zip::DateTime::default()));
    }
    assert_eq!(zip.by_name("bundle/empty.txt")?.size(), 0);
    assert_eq!(
        zip.by_name("bundle/folder/žluťoučký.txt")?
            .unix_mode()
            .map(|mode| mode & 0o777),
        Some(0o644)
    );
    let mut content = String::new();
    zip.by_name("bundle/folder/žluťoučký.txt")?
        .read_to_string(&mut content)?;
    assert_eq!(content, "archive payload");
    assert_eq!(
        zip.by_name("bundle/afc")?
            .unix_mode()
            .map(|mode| mode & 0o777),
        Some(0o755)
    );
    for service in service_menus {
        assert_eq!(
            zip.by_name(&format!("bundle/{service}"))?
                .unix_mode()
                .map(|mode| mode & 0o777),
            Some(0o755)
        );
    }

    let first = directory.0.join("first.tar.gz");
    let second = directory.0.join("second.tar.gz");
    write_tar(&staging, "bundle", &first)?;
    write_tar(&staging, "bundle", &second)?;
    assert_eq!(hash_file(&first)?, hash_file(&second)?);
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(File::open(first)?));
    let mut contents = BTreeMap::new();
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.to_string_lossy().into_owned();
        let mut bytes = String::new();
        entry.read_to_string(&mut bytes)?;
        contents.insert(path, (bytes, entry.header().mode()?));
    }
    assert_eq!(contents["bundle/folder/žluťoučký.txt"].0, "archive payload");
    assert_eq!(contents["bundle/afc"].1, 0o755);
    for service in service_menus {
        assert_eq!(contents[&format!("bundle/{service}")].1, 0o755);
    }
    Ok(())
}

#[test]
fn executable_machine_check_rejects_mislabeled_target_artifacts() -> Result<()> {
    let directory = TestDirectory::new();
    let path = directory.0.join("binary");
    let manifest = crate::release::Manifest::load(&crate::workspace_root()?)?;
    for delivery in &manifest.targets {
        let target = &delivery.target;
        let arm = target.starts_with("aarch64");
        let mut bytes = [0_u8; 128];
        if target.contains("linux") {
            bytes[..6].copy_from_slice(b"\x7fELF\x02\x01");
            bytes[18..20].copy_from_slice(&(if arm { 183_u16 } else { 62_u16 }).to_le_bytes());
        } else if target.contains("apple") {
            bytes[..4].copy_from_slice(&[0xcf, 0xfa, 0xed, 0xfe]);
            bytes[4..8].copy_from_slice(
                &(if arm {
                    0x0100_000c_u32
                } else {
                    0x0100_0007_u32
                })
                .to_le_bytes(),
            );
            // CPU_SUBTYPE_X86_64_ALL; CPU_SUBTYPE_ARM64_ALL is zero.
            bytes[8] = if arm { 0 } else { 3 };
        } else {
            bytes[..2].copy_from_slice(b"MZ");
            bytes[60..64].copy_from_slice(&64_u32.to_le_bytes());
            bytes[64..68].copy_from_slice(b"PE\0\0");
            bytes[68..70]
                .copy_from_slice(&(if arm { 0xaa64_u16 } else { 0x8664_u16 }).to_le_bytes());
        }
        fs::write(&path, bytes)?;
        verify_binary(&path, target)?;
        let wrong = if arm {
            target.replacen("aarch64", "x86_64", 1)
        } else {
            target.replacen("x86_64", "aarch64", 1)
        };
        assert!(verify_binary(&path, &wrong).is_err());
    }
    fs::write(&path, b"truncated")?;
    assert!(verify_binary(&path, &manifest.targets[0].target).is_err());
    Ok(())
}

/// A macOS executable with one LC_BUILD_VERSION command.
fn mach_o(cpu: u32, minimum: u32, sdk: u32, libraries: &[&str]) -> Vec<u8> {
    let mut commands = vec![macho_build_version(minimum, sdk)];
    commands.extend(libraries.iter().map(|name| macho_load(name)));
    macho_fixture(cpu, &commands)
}

fn macho_fixture(cpu: u32, commands: &[Vec<u8>]) -> Vec<u8> {
    let size: usize = commands.iter().map(Vec::len).sum();
    let mut bytes = vec![0_u8; 32];
    bytes[..4].copy_from_slice(b"\xcf\xfa\xed\xfe");
    bytes[4..8].copy_from_slice(&cpu.to_le_bytes());
    bytes[8] = if cpu == macho::CPU_X86_64 { 3 } else { 0 };
    bytes[16..20].copy_from_slice(&(commands.len() as u32).to_le_bytes());
    bytes[20..24].copy_from_slice(&(size as u32).to_le_bytes());
    commands
        .iter()
        .for_each(|command| bytes.extend_from_slice(command));
    // The architecture check reads a 64-byte header.
    bytes.resize(bytes.len().max(64), 0);
    bytes
}

fn macho_build_version(minimum: u32, sdk: u32) -> Vec<u8> {
    // LC_BUILD_VERSION, its size, PLATFORM_MACOS, no tools.
    [0x32_u32, 24, 1, minimum, sdk, 0]
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .collect()
}

fn macho_load(name: &str) -> Vec<u8> {
    let size = (24 + name.len() + 1).next_multiple_of(8);
    let mut command: Vec<u8> = [0xc_u32, size as u32, 24, 2, 0x10000, 0x10000]
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .collect();
    command.extend_from_slice(name.as_bytes());
    command.resize(size, 0);
    command
}

const MACOS_11: u32 = 0x000b_0000;
const SDK_26: u32 = 0x001a_0000;

#[test]
fn macos_gui_bundle_requires_the_sdk_that_enables_liquid_glass() -> Result<()> {
    let manifest = crate::release::Manifest::load(&crate::workspace_root()?)?;
    let directory = TestDirectory::new();
    let gui = directory.0.join("arcforge");
    let cli = directory.0.join("afc");
    for (name, cpu) in [
        ("aarch64-apple-darwin", 0x0100_000c_u32),
        ("x86_64-apple-darwin", 0x0100_0007_u32),
    ] {
        let target = manifest.target(name)?;
        assert_eq!(target.minimum_macos()?, "11.0");
        let older_sdk = mach_o(cpu, MACOS_11, 0x000f_0500, &["/usr/lib/libSystem.B.dylib"]);
        fs::write(&gui, &older_sdk)?;
        verify_binary(&gui, name)?;
        let error = verify_packaged_binary(&gui, target).expect_err("legacy toolbar SDK accepted");
        assert!(error.to_string().contains("macOS SDK 26"), "{error}");
        // Only the GUI needs the current SDK.
        fs::write(&cli, &older_sdk)?;
        verify_packaged_binary(&cli, target)?;

        fs::write(&gui, mach_o(cpu, MACOS_11, SDK_26, &[]))?;
        verify_packaged_binary(&gui, target)?;

        let mut overlong = mach_o(cpu, MACOS_11, SDK_26, &[]);
        overlong[36..40].copy_from_slice(&28_u32.to_le_bytes());
        fs::write(&gui, overlong)?;
        assert!(verify_packaged_binary(&gui, target).is_err());
    }
    Ok(())
}

#[test]
fn macos_executables_run_on_exactly_the_published_minimum() -> Result<()> {
    let manifest = crate::release::Manifest::load(&crate::workspace_root()?)?;
    let target = manifest.target("aarch64-apple-darwin")?;
    let directory = TestDirectory::new();
    let cli = directory.0.join("afc");
    let system = [
        "/usr/lib/libSystem.B.dylib",
        "/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit",
    ];
    fs::write(&cli, mach_o(0x0100_000c, MACOS_11, SDK_26, &system))?;
    verify_packaged_binary(&cli, target)?;
    // A newer deployment target would refuse to start on the published
    // minimum; an older one means the build ignored the manifest.
    for minimum in [0x000c_0000_u32, 0x000a_0c00] {
        fs::write(&cli, mach_o(0x0100_000c, minimum, SDK_26, &system))?;
        let error = verify_packaged_binary(&cli, target).expect_err("other minimum accepted");
        assert!(
            error.to_string().contains("MACOSX_DEPLOYMENT_TARGET=11.0"),
            "{error}"
        );
    }
    // The Shortcuts extension runs on macOS 15 and later, the app on 11.
    let shortcuts = directory.0.join(super::shortcuts::EXECUTABLE);
    let macos_15 = mach_o(0x0100_000c, 0x000f_0000, SDK_26, &system);
    fs::write(&shortcuts, &macos_15)?;
    verify_packaged_binary(&shortcuts, target)?;
    fs::write(&cli, &macos_15)?;
    assert!(verify_packaged_binary(&cli, target).is_err());
    fs::write(&shortcuts, mach_o(0x0100_000c, MACOS_11, SDK_26, &system))?;
    let error = verify_packaged_binary(&shortcuts, target).expect_err("macOS 11 accepted");
    assert!(
        error.to_string().contains("MACOSX_DEPLOYMENT_TARGET=15.0"),
        "{error}"
    );
    // A library a clean Mac lacks.
    fs::write(
        &cli,
        mach_o(
            0x0100_000c,
            MACOS_11,
            SDK_26,
            &[
                "/usr/lib/libSystem.B.dylib",
                "/opt/homebrew/lib/liblzma.5.dylib",
            ],
        ),
    )?;
    let error = verify_packaged_binary(&cli, target).expect_err("foreign library accepted");
    assert!(
        error
            .to_string()
            .contains("/opt/homebrew/lib/liblzma.5.dylib")
    );
    // No deployment target at all.
    fs::write(
        &cli,
        macho_fixture(0x0100_000c, &[macho_load("/usr/lib/libSystem.B.dylib")]),
    )?;
    assert!(verify_packaged_binary(&cli, target).is_err());
    // Other platforms have no minimum macOS.
    let linux = directory.0.join("arcforge-linux");
    fs::write(&linux, mach_o(0x0100_000c, 0x000c_0000, 0, &[]))?;
    assert!(verify_packaged_binary(&linux, manifest.target("x86_64-unknown-linux-gnu")?).is_err());
    Ok(())
}

#[test]
fn macos_gui_bundle_reads_sdk_from_the_intel_minimum_version_command() -> Result<()> {
    let manifest = crate::release::Manifest::load(&crate::workspace_root()?)?;
    let target = manifest.target("x86_64-apple-darwin")?;
    let directory = TestDirectory::new();
    let gui = directory.0.join("arcforge");
    let version_min = |minimum: u32, sdk: u32, size: u32| {
        // LC_VERSION_MIN_MACOSX.
        let command: Vec<u8> = [0x24_u32, size, minimum, sdk]
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .take(size as usize)
            .collect();
        macho_fixture(0x0100_0007, &[command])
    };
    fs::write(&gui, version_min(MACOS_11, 0x001a_0200, 16))?;
    verify_packaged_binary(&gui, target)?;

    fs::write(&gui, version_min(MACOS_11, 0x000f_0500, 16))?;
    let error = verify_packaged_binary(&gui, target).expect_err("older toolbar SDK accepted");
    assert!(
        error
            .to_string()
            .contains("was linked with macOS SDK 15.5."),
        "{error}"
    );

    fs::write(&gui, version_min(MACOS_11, 0x001a_0200, 12))?;
    let error = verify_packaged_binary(&gui, target).expect_err("missing SDK field accepted");
    assert!(
        error
            .to_string()
            .contains("invalid Mach-O load command table")
    );
    Ok(())
}

#[test]
fn windows_gui_bundle_requires_a_graphical_subsystem() -> Result<()> {
    let directory = TestDirectory::new();
    let gui = directory.0.join("arcforge.exe");
    let cli = directory.0.join("afc.exe");
    let target = "x86_64-pc-windows-msvc";
    // The headers end with NumberOfRvaAndSizes, zero: no imports.
    let mut bytes = [0_u8; 200];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60..64].copy_from_slice(&64_u32.to_le_bytes());
    bytes[64..70].copy_from_slice(b"PE\0\0\x64\x86");
    bytes[88..90].copy_from_slice(&[0x0b, 0x02]);
    bytes[156] = 3;
    fs::write(&gui, bytes)?;
    fs::write(&cli, bytes)?;
    assert!(verify_binary(&gui, target).is_err());
    verify_binary(&cli, target)?;
    bytes[156] = 2;
    fs::write(&gui, bytes)?;
    fs::write(&cli, bytes)?;
    verify_binary(&gui, target)?;
    assert!(verify_binary(&cli, target).is_err());
    let manifest = crate::release::Manifest::load(&crate::workspace_root()?)?;
    verify_packaged_binary(&gui, manifest.target(target)?)?;
    Ok(())
}

#[test]
fn windows_binaries_must_not_load_the_c_runtime_from_a_dll() -> Result<()> {
    let directory = TestDirectory::new();
    let path = directory.0.join("arcforge_preview.dll");
    let exports = ["DllGetClassObject"];
    let system = [
        "KERNEL32.dll",
        "ntdll.dll",
        "api-ms-win-core-synch-l1-2-0.dll",
    ];
    fs::write(&path, image_fixture(false, &exports, &system, true))?;
    assert_eq!(pe_imports(&fs::read(&path)?)?, system);
    verify_library(&path, "x86_64-pc-windows-msvc", &exports)?;
    for runtime in [
        "VCRUNTIME140.dll",
        "vcruntime140_1.dll",
        "MSVCP140.dll",
        "ucrtbase.dll",
        "api-ms-win-crt-runtime-l1-1-0.dll",
    ] {
        let imports = ["KERNEL32.dll", runtime];
        fs::write(&path, image_fixture(true, &exports, &imports, true))?;
        let error = verify_library(&path, "aarch64-pc-windows-msvc", &exports)
            .expect_err("a dynamic C runtime was accepted");
        assert!(error.to_string().contains(runtime), "{error}");
        assert!(error.to_string().contains("Redistributable"), "{error}");
        let error = verify_static_runtime(&image_fixture(false, &[], &imports, false), &path)
            .expect_err("an executable with a dynamic C runtime was accepted");
        assert!(error.to_string().contains(runtime), "{error}");
    }
    let mut truncated = image_fixture(false, &[], &system, false);
    truncated.truncate(0x220);
    assert!(pe_imports(&truncated).is_err());
    Ok(())
}

#[test]
fn libraries_need_the_target_machine_the_dll_flag_and_every_export() -> Result<()> {
    let directory = TestDirectory::new();
    let exports = ["DllCanUnloadNow", "DllGetClassObject"];
    let path = directory.0.join("arcforge_preview.dll");
    fs::write(&path, library_fixture(false, &exports, true))?;
    assert_eq!(
        pe_exports(&fs::read(&path)?)?,
        ["DllCanUnloadNow", "DllGetClassObject"]
    );
    verify_library(&path, "x86_64-pc-windows-msvc", &exports)?;
    let missing = verify_library(&path, "x86_64-pc-windows-msvc", &["DllRegisterServer"])
        .unwrap_err()
        .to_string();
    assert!(missing.contains("DllRegisterServer"), "{missing}");
    assert!(verify_library(&path, "aarch64-pc-windows-msvc", &exports).is_err());

    fs::write(&path, library_fixture(true, &exports, true))?;
    verify_library(&path, "aarch64-pc-windows-msvc", &exports)?;

    fs::write(&path, library_fixture(false, &exports, false))?;
    let executable = verify_library(&path, "x86_64-pc-windows-msvc", &exports)
        .unwrap_err()
        .to_string();
    assert!(executable.contains("not a DLL"), "{executable}");

    let mut truncated = library_fixture(false, &exports, true);
    truncated.truncate(0x210);
    assert!(pe_exports(&truncated).is_err());
    Ok(())
}

#[test]
fn the_bundle_text_names_the_preview_handler_and_the_edition() -> Result<()> {
    let manifest = crate::release::Manifest::load(&crate::workspace_root()?)?;
    let windows = development_bundle_text("0.1.0", manifest.target("aarch64-pc-windows-msvc")?);
    assert!(
        windows.contains("regsvr32 arcforge_preview.dll"),
        "{windows}"
    );
    assert!(
        windows.contains("regsvr32 /u arcforge_preview.dll"),
        "{windows}"
    );
    assert!(windows.contains("No file associations, shell extensions"));
    let linux = development_bundle_text("0.1.0", manifest.target("x86_64-unknown-linux-gnu")?);
    assert!(!linux.contains("arcforge_preview.dll"));
    let target = manifest.target("aarch64-apple-darwin")?;
    let macos = development_bundle_text("0.1.0", target);
    assert!(macos.contains("Open With"), "{macos}");
    assert!(
        macos.contains("without replacing any default app"),
        "{macos}"
    );
    assert!(!macos.contains("No file associations"), "{macos}");
    assert!(macos.contains("Shortcuts offers ArcForge's"), "{macos}");
    assert!(!linux.contains("Shortcuts") && !windows.contains("Shortcuts"));
    let free = development_bundle_text("0.1.0", &target.for_variant(Variant::Free)?);
    assert!(free.starts_with("ArcForge 0.1.0, free edition\n"), "{free}");
    assert!(!macos.contains("edition") && !windows.contains("edition"));
    Ok(())
}

#[test]
fn a_truncated_executable_is_rejected_on_every_format() -> Result<()> {
    let directory = TestDirectory::new();
    let path = directory.0.join("binary");
    // ELF: a section header table at 4096, 10 entries of 64 bytes.
    let mut elf = vec![0_u8; 4096 + 640];
    elf[..6].copy_from_slice(b"\x7fELF\x02\x01");
    elf[18..20].copy_from_slice(&62_u16.to_le_bytes());
    elf[0x28..0x30].copy_from_slice(&4096_u64.to_le_bytes());
    elf[0x3a..0x3c].copy_from_slice(&64_u16.to_le_bytes());
    elf[0x3c..0x3e].copy_from_slice(&10_u16.to_le_bytes());
    // Mach-O: one LC_SEGMENT_64 covering 8 KiB.
    let mut segment = vec![0_u8; 72];
    segment[..4].copy_from_slice(&0x19_u32.to_le_bytes());
    segment[4..8].copy_from_slice(&72_u32.to_le_bytes());
    segment[48..56].copy_from_slice(&8192_u64.to_le_bytes());
    let mut macho = macho_fixture(0x0100_0007, &[segment]);
    macho.resize(8192, 0);
    // PE32+: one section whose data ends at 0x1400.
    let mut pe = vec![0_u8; 0x1400];
    pe[..2].copy_from_slice(b"MZ");
    pe[60..64].copy_from_slice(&64_u32.to_le_bytes());
    pe[64..70].copy_from_slice(b"PE\0\0\x64\x86");
    pe[70..72].copy_from_slice(&1_u16.to_le_bytes());
    pe[84..86].copy_from_slice(&240_u16.to_le_bytes());
    pe[88..90].copy_from_slice(&[0x0b, 0x02]);
    let section = 88 + 240;
    pe[section + 16..section + 20].copy_from_slice(&0x1000_u32.to_le_bytes());
    pe[section + 20..section + 24].copy_from_slice(&0x400_u32.to_le_bytes());
    for (target, bytes) in [
        ("x86_64-unknown-linux-gnu", elf),
        ("x86_64-apple-darwin", macho),
        ("x86_64-pc-windows-msvc", pe),
    ] {
        fs::write(&path, &bytes)?;
        verify_complete(&path, target)?;
        fs::write(&path, &bytes[..bytes.len() - 1])?;
        let error = verify_complete(&path, target).expect_err("a truncated image passed");
        assert!(
            error.to_string().contains("is truncated"),
            "{target}: {error}"
        );
    }
    Ok(())
}

/// A 64-bit ELF with one PT_LOAD over the whole file and a PT_DYNAMIC
/// that names `needed` and, as DT_RUNPATH, `search`.
fn elf_with_libraries(needed: &[&str], search: &[&str]) -> Vec<u8> {
    let mut strings = vec![0_u8];
    let mut entries: Vec<(u64, u64)> = Vec::new();
    for (tag, names) in [(1_u64, needed), (29, search)] {
        for name in names {
            entries.push((tag, strings.len() as u64));
            strings.extend_from_slice(name.as_bytes());
            strings.push(0);
        }
    }
    let strings_at = 64 + 2 * 56;
    let dynamic_at = (strings_at + strings.len()).next_multiple_of(8);
    entries.push((5, strings_at as u64));
    entries.push((0, 0));
    let mut bytes = vec![0_u8; dynamic_at + entries.len() * 16];
    bytes[..6].copy_from_slice(b"\x7fELF\x02\x01");
    bytes[18..20].copy_from_slice(&62_u16.to_le_bytes());
    bytes[0x20..0x28].copy_from_slice(&64_u64.to_le_bytes());
    bytes[0x36..0x38].copy_from_slice(&56_u16.to_le_bytes());
    bytes[0x38..0x3a].copy_from_slice(&2_u16.to_le_bytes());
    let length = bytes.len() as u64;
    for (index, (kind, file, size)) in [
        (1_u32, 0_u64, length),
        (2, dynamic_at as u64, (entries.len() * 16) as u64),
    ]
    .into_iter()
    .enumerate()
    {
        let header = 64 + index * 56;
        bytes[header..header + 4].copy_from_slice(&kind.to_le_bytes());
        bytes[header + 8..header + 16].copy_from_slice(&file.to_le_bytes());
        bytes[header + 16..header + 24].copy_from_slice(&file.to_le_bytes());
        bytes[header + 32..header + 40].copy_from_slice(&size.to_le_bytes());
    }
    bytes[strings_at..strings_at + strings.len()].copy_from_slice(&strings);
    for (index, (tag, value)) in entries.iter().enumerate() {
        let at = dynamic_at + index * 16;
        bytes[at..at + 8].copy_from_slice(&tag.to_le_bytes());
        bytes[at + 8..at + 16].copy_from_slice(&value.to_le_bytes());
    }
    bytes
}

#[test]
fn linux_executables_load_only_the_documented_runtime() -> Result<()> {
    let directory = TestDirectory::new();
    let cli = directory.0.join("afc");
    let helper = directory.0.join("arcforge-alert-gtk");
    let glibc = [
        "libgcc_s.so.1",
        "libm.so.6",
        "libc.so.6",
        "ld-linux-x86-64.so.2",
    ];
    fs::write(&cli, elf_with_libraries(&glibc, &[]))?;
    assert_eq!(elf_dynamic(&fs::read(&cli)?)?.0, glibc);
    verify_linux_libraries(&cli)?;
    // GTK is the helper's documented prerequisite, not the CLI's.
    let gtk = ["libgtk-4.so.1", "libadwaita-1.so.0", "libc.so.6"];
    fs::write(&helper, elf_with_libraries(&gtk, &[]))?;
    verify_linux_libraries(&helper)?;
    fs::write(&cli, elf_with_libraries(&gtk, &[]))?;
    let error = verify_linux_libraries(&cli).expect_err("GTK accepted for the CLI");
    assert!(error.to_string().contains("loads libgtk-4.so.1"), "{error}");
    fs::write(
        &cli,
        elf_with_libraries(&["libzstd.so.1", "libc.so.6"], &[]),
    )?;
    let error = verify_linux_libraries(&cli).expect_err("an undocumented library accepted");
    assert!(error.to_string().contains("loads libzstd.so.1"), "{error}");
    fs::write(&cli, elf_with_libraries(&glibc, &["/home/runner/work/lib"]))?;
    let error = verify_linux_libraries(&cli).expect_err("a build-time search path accepted");
    assert!(
        error.to_string().contains("searches /home/runner/work/lib"),
        "{error}"
    );
    Ok(())
}

#[test]
fn every_arcforge_edition_registers_only_arcforge_finder_actions() {
    for variant in [Variant::Full, Variant::Free, Variant::AppStore] {
        let plist = macos_bundle_info_plist(variant, "11.0");
        let (_, services) = plist
            .split_once("<key>NSServices</key>")
            .expect("Finder services");
        for (title, token) in [
            ("Compress with ArcForge", "compress"),
            ("Extract with ArcForge", "extract"),
            ("Test with ArcForge", "test"),
        ] {
            assert!(services.contains(title), "{title}");
            assert!(services.contains(&format!("<key>NSUserData</key><string>{token}</string>")));
        }
        assert_eq!(
            services
                .matches("<string>com.apple.finder</string>")
                .count(),
            3
        );
        assert!(services.contains("<string>public.directory</string>"));
        assert!(services.contains("<string>public.zip-archive</string>"));
        // Extract and Test, for every archive that ArcForge opens.
        assert_eq!(
            services
                .matches("<string>com.rarlab.rar-archive</string>")
                .count(),
            2
        );
        assert!(plist.contains("<key>LSHandlerRank</key><string>Alternate</string>"));
    }
    assert!(
        !macos_bundle_info_plist(Variant::UnpackerFree, "11.0").contains("<key>NSServices</key>")
    );
}

/// App Review lets the Mac App Store alone update its editions and forbids
/// code that comes later (guidelines 2.4.5 (iv), (vii) and 2.5.2). An updater
/// such as Sparkle needs its feed keys and a network entitlement, and a
/// plugin host needs library validation off; neither may reach the store
/// packages (#635).
#[test]
fn store_packages_have_no_updater_and_cannot_load_outside_code() {
    for variant in [Variant::AppStore, Variant::UnpackerFree] {
        let plist = macos_bundle_info_plist(variant, "11.0");
        for key in [
            "SUFeedURL",
            "SUPublicEDKey",
            "SUEnableAutomaticChecks",
            "SUScheduledCheckInterval",
        ] {
            assert!(
                !plist.contains(&format!("<key>{key}</key>")),
                "{variant:?} {key}"
            );
        }
    }
    let root = crate::workspace_root().expect("workspace root");
    let mut checked = 0;
    for entry in fs::read_dir(root.join("release/app-store")).expect("store entitlements") {
        let path = entry.expect("entry").path();
        if path
            .extension()
            .is_none_or(|extension| extension != "entitlements")
        {
            continue;
        }
        let entitlements = fs::read_to_string(&path).expect("entitlements text");
        for forbidden in [
            "com.apple.security.network.client",
            "com.apple.security.network.server",
            "com.apple.security.cs.disable-library-validation",
            "com.apple.security.cs.allow-unsigned-executable-memory",
            "com.apple.security.cs.allow-jit",
            "com.apple.security.temporary-exception",
        ] {
            assert!(
                !entitlements.contains(forbidden),
                "{} {forbidden}",
                path.display()
            );
        }
        checked += 1;
    }
    assert!(checked >= 3, "found {checked} entitlement files");
}

#[test]
fn document_icons_follow_the_linux_launcher_and_include_fixed_sizes() {
    let launcher = include_str!("../../../assets/brand/org.stokaro.arcforge.desktop");
    let types = launcher
        .lines()
        .find_map(|line| line.strip_prefix("MimeType="))
        .unwrap();
    // APK has a type on Linux. ArcForge names one for XAPK, APKS and APKM.
    assert!(types.contains(";application/vnd.android.package-archive;"));
    assert!(types.contains(";application/x-android-package-set;"));
    let named = include_str!("../../../assets/brand/org.stokaro.arcforge.mime.xml");
    assert!(named.contains("<mime-type type=\"application/x-android-package-set\">"));
    for extension in ["xapk", "apks", "apkm"] {
        assert!(named.contains(&format!("<glob pattern=\"*.{extension}\"/>")));
    }
    assert!(!named.contains("\"*.apk\""), "the system has it");
    let files = application_icon_files("linux", Variant::Full);
    let exists = |suffix: &str| files.iter().any(|(_, path)| path.ends_with(suffix));
    assert!(exists(
        "share/applications/org.stokaro.arcforge.folder.desktop"
    ));
    // Packages and disc images mainly belong to other programs, so they keep
    // the icon that the desktop has for them.
    let desktop_icons = [
        "application/vnd.android.package-archive",
        "application/x-android-package-set",
        "application/vnd.debian.binary-package",
        "application/x-rpm",
        "application/x-source-rpm",
        "application/vnd.efi.iso",
        "application/x-cd-image",
        "application/x-apple-diskimage",
    ];
    for mime in types.split_terminator(';') {
        let name = mime.replace('/', "-");
        let own = !desktop_icons.contains(&mime);
        assert_eq!(
            exists(&format!("/scalable/mimetypes/{name}.svg")),
            own,
            "{mime}"
        );
        assert_eq!(
            exists(&format!("/16x16/mimetypes/{name}.png")),
            own,
            "{mime}"
        );
    }
    for size in [16, 24, 32, 48, 64, 128, 256, 512] {
        assert!(
            exists(&format!(
                "/hicolor/{size}x{size}/apps/org.stokaro.arcforge.png"
            )),
            "{size}"
        );
    }
}

/// Every type has Extract and Test, and only those that ArcForge can serve as
/// a folder have Open as Folder (#972).
#[test]
fn linux_file_manager_entries_name_the_same_types() {
    let types = |entry: &str| {
        let line = entry
            .lines()
            .find_map(|line| line.strip_prefix("MimeType="))
            .expect("a list of types");
        let list = line
            .split_terminator(';')
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let unique = list.iter().collect::<std::collections::BTreeSet<_>>();
        assert_eq!(unique.len(), list.len(), "a type is listed twice");
        list
    };
    let open = types(include_str!(
        "../../../assets/brand/org.stokaro.arcforge.desktop"
    ));
    let actions = types(include_str!(
        "../../../assets/brand/org.stokaro.arcforge.archive-actions.desktop"
    ));
    let folder = types(include_str!(
        "../../../assets/brand/org.stokaro.arcforge.folder.desktop"
    ));
    let folder_action = types(include_str!(
        "../../../assets/brand/org.stokaro.arcforge.folder-action.desktop"
    ));
    assert_eq!(open, actions);
    assert_eq!(folder, folder_action);
    assert!(folder.iter().all(|mime| open.contains(mime)));
    for mime in [
        "application/vnd.rar",
        "application/gzip",
        "application/x-rpm",
    ] {
        assert!(open.iter().any(|open| open == mime), "{mime}");
        assert!(!folder.iter().any(|folder| folder == mime), "{mime}");
    }
    // Wine runs installers, mail programs read messages, and virtual machine
    // programs start disks. A double-click must not end up in ArcForge.
    for mime in [
        "application/x-msi",
        "message/rfc822",
        "application/x-qemu-disk",
    ] {
        assert!(!open.iter().any(|open| open == mime), "{mime}");
    }
}

fn icon_fixture(platform: &str) -> TestDirectory {
    let dir = TestDirectory::new();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = application_icon_files(platform, Variant::Full);
    if platform == "windows" {
        files.push(("assets/brand/arcforge.res".into(), String::new()));
    }
    for (name, _) in files {
        let path = dir.0.join(&name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::copy(repo.join(name), path).unwrap();
    }
    dir
}

#[test]
fn document_icons_packaged_artwork_covers_all_platforms() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for target in ["apple", "linux", "windows"] {
        icons::verify_inputs(root, target, Variant::Full).unwrap();
    }
    icons::verify_inputs(root, "apple", Variant::UnpackerFree).unwrap();
}

#[test]
fn document_icons_need_the_retina_representation_even_with_the_same_pixel_count() {
    let dir = icon_fixture("apple");
    let file = dir.0.join("assets/brand/documents/ArcForge-ZIP.icns");
    let mut data = fs::read(&file).unwrap();
    // ic08 and ic13 both measure 256 px. Only ic13 serves 128 pt at 2x.
    let slot = data.windows(4).position(|s| s == b"ic13").unwrap();
    data[slot..slot + 4].copy_from_slice(b"free");
    fs::write(file, data).unwrap();
    let reason = icons::verify_inputs(&dir.0, "apple", Variant::Full)
        .unwrap_err()
        .to_string();
    assert!(
        reason.contains("ArcForge-ZIP.icns") && reason.contains("ic13"),
        "{reason}"
    );
}

/// Replace an entire ICNS record, preserving the outer sizes so that the
/// check has to inspect the pixels in the replacement.
fn replace_icns_slot(data: &mut Vec<u8>, tag: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
    let mut at = 8;
    loop {
        let len = u32::from_be_bytes(data[at + 4..at + 8].try_into().unwrap()) as usize;
        if &data[at..at + 4] == tag {
            let removed = data
                .splice(at + 8..at + len, bytes.iter().copied())
                .collect();
            data[at + 4..at + 8]
                .copy_from_slice(&u32::try_from(8 + bytes.len()).unwrap().to_be_bytes());
            let total = u32::try_from(data.len()).unwrap();
            data[4..8].copy_from_slice(&total.to_be_bytes());
            return removed;
        }
        at += len;
    }
}

#[test]
fn document_icons_check_the_compact_argb_slot_dimensions_and_payload() {
    let dir = icon_fixture("apple");
    let file = dir.0.join("assets/brand/documents/ArcForge-ZIP.icns");
    let original = fs::read(&file).unwrap();
    let mut swapped = original.clone();
    let small = replace_icns_slot(&mut swapped, b"ic04", b"");
    let large = replace_icns_slot(&mut swapped, b"ic05", &small);
    replace_icns_slot(&mut swapped, b"ic04", &large);
    let reject = |bytes| {
        fs::write(&file, bytes).unwrap();
        let reason = icons::verify_inputs(&dir.0, "apple", Variant::Full)
            .unwrap_err()
            .to_string();
        assert!(
            reason.contains("ArcForge-ZIP.icns") && reason.contains("ic04"),
            "{reason}"
        );
    };
    reject(swapped);
    let mut extra = small.clone();
    extra.push(0);
    for invalid in [&small[..5], &small[..small.len() - 1], &extra] {
        let mut data = original.clone();
        replace_icns_slot(&mut data, b"ic04", invalid);
        reject(data);
    }
}

#[test]
fn document_icons_reject_substituting_a_smaller_linux_png() {
    let dir = icon_fixture("linux");
    let folder = dir.0.join("assets/brand/hicolor");
    fs::copy(folder.join("zip-16.png"), folder.join("zip-48.png")).unwrap();
    let reason = icons::verify_inputs(&dir.0, "linux", Variant::Full)
        .unwrap_err()
        .to_string();
    assert!(
        reason.contains("zip-48.png") && reason.contains("48"),
        "{reason}"
    );
}

#[test]
fn document_icons_reject_a_missing_windows_format_even_if_the_app_icon_is_intact() {
    let dir = icon_fixture("windows");
    let file = dir.0.join("assets/brand/arcforge.res");
    let mut bytes = fs::read(&file).unwrap();
    // RT_GROUP_ICON, integer identifier 101. The other resources stay intact.
    let at = bytes
        .windows(8)
        .position(|w| w == [255, 255, 14, 0, 255, 255, 101, 0])
        .unwrap();
    bytes[at + 6] = 100;
    fs::write(file, bytes).unwrap();
    let reason = icons::verify_inputs(&dir.0, "windows", Variant::Full)
        .unwrap_err()
        .to_string();
    assert!(
        reason.contains("arcforge.res") && reason.contains("101"),
        "{reason}"
    );
}

#[test]
fn document_icons_need_a_folder_alternative_for_each_windows_class() {
    let dir = icon_fixture("windows");
    let file = dir.0.join("assets/brand/arcforge.res");
    let mut bytes = fs::read(&file).unwrap();
    // Rename only the alternate group for ZIP, leaving its document intact.
    if let Some(at) = bytes
        .windows(8)
        .position(|w| w == [255, 255, 14, 0, 255, 255, 201, 0])
    {
        bytes[at + 6] = 200;
        fs::write(file, bytes).unwrap();
    }
    let reason = icons::verify_inputs(&dir.0, "windows", Variant::Full)
        .unwrap_err()
        .to_string();
    assert!(
        reason.contains("arcforge.res") && reason.contains("201"),
        "{reason}"
    );
}

#[test]
fn document_icons_reject_an_incomplete_windows_app_directory() {
    let dir = icon_fixture("windows");
    let file = dir.0.join("assets/brand/ArcForge.ico");
    let mut data = fs::read(&file).unwrap();
    data[4] -= 1;
    fs::write(file, data).unwrap();
    let reason = icons::verify_inputs(&dir.0, "windows", Variant::Full)
        .unwrap_err()
        .to_string();
    assert!(reason.contains("ArcForge.ico"), "{reason}");
}

#[test]
fn document_icons_check_the_image_beyond_the_directory_and_png_header() {
    let dir = icon_fixture("linux");
    let file = dir.0.join("assets/brand/hicolor/zip-48.png");
    let data = fs::read(&file).unwrap();
    fs::write(file, &data[..data.len() / 2]).unwrap();
    let reason = icons::verify_inputs(&dir.0, "linux", Variant::Full)
        .unwrap_err()
        .to_string();
    assert!(reason.contains("zip-48.png"), "{reason}");
}

#[test]
fn document_icons_include_both_bzip_tar_mime_names() {
    let files = application_icon_files("linux", Variant::Full);
    for name in [
        "application-x-bzip2-compressed-tar",
        "application-x-bzip-compressed-tar",
    ] {
        let path = format!("share/icons/hicolor/scalable/mimetypes/{name}.svg");
        assert!(
            files
                .iter()
                .any(|(source, dest)| source.ends_with("/tbz2.svg") && *dest == path),
            "{path}"
        );
    }
}
