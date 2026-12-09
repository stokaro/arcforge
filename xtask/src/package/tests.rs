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
    fs::write(staging.join("arcforge-cli"), b"executable payload")?;
    fs::write(staging.join("empty.txt"), b"")?;
    let first = directory.0.join("first.zip");
    let second = directory.0.join("second.zip");
    write_zip(&staging, "bundle", &first)?;
    write_zip(&staging, "bundle", &second)?;
    assert_eq!(hash_file(&first)?, hash_file(&second)?);
    let mut zip = zip::ZipArchive::new(File::open(first)?)?;
    assert_eq!(zip.len(), 3);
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
        zip.by_name("bundle/arcforge-cli")?
            .unix_mode()
            .map(|mode| mode & 0o777),
        Some(0o755)
    );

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
    assert_eq!(contents["bundle/arcforge-cli"].1, 0o755);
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

#[test]
fn macos_gui_bundle_requires_the_sdk_that_enables_liquid_glass() -> Result<()> {
    let directory = TestDirectory::new();
    let gui = directory.0.join("arcforge");
    let cli = directory.0.join("arcforge-cli");
    for (target, cpu, minimum_os) in [
        ("aarch64-apple-darwin", 0x0100_000c_u32, 0x000b_0000_u32),
        ("x86_64-apple-darwin", 0x0100_0007_u32, 0x000a_0c00_u32),
    ] {
        let mut bytes = [0_u8; 64];
        bytes[..4].copy_from_slice(b"\xcf\xfa\xed\xfe");
        bytes[4..8].copy_from_slice(&cpu.to_le_bytes());
        bytes[16..20].copy_from_slice(&1_u32.to_le_bytes());
        bytes[20..24].copy_from_slice(&24_u32.to_le_bytes());
        bytes[32..36].copy_from_slice(&0x32_u32.to_le_bytes()); // LC_BUILD_VERSION
        bytes[36..40].copy_from_slice(&24_u32.to_le_bytes());
        bytes[40..44].copy_from_slice(&1_u32.to_le_bytes()); // PLATFORM_MACOS
        bytes[44..48].copy_from_slice(&minimum_os.to_le_bytes());
        bytes[48..52].copy_from_slice(&0x000f_0500_u32.to_le_bytes());
        fs::write(&gui, bytes)?;
        verify_binary(&gui, target)?;
        let error = verify_packaged_binary(&gui, target).expect_err("legacy toolbar SDK accepted");
        assert!(error.to_string().contains("macOS SDK 26"));
        fs::write(&cli, bytes)?;
        verify_packaged_binary(&cli, target)?;

        bytes[48..52].copy_from_slice(&0x001a_0000_u32.to_le_bytes());
        fs::write(&gui, bytes)?;
        verify_packaged_binary(&gui, target)?;

        bytes[36..40].copy_from_slice(&28_u32.to_le_bytes());
        fs::write(&gui, bytes)?;
        assert!(verify_packaged_binary(&gui, target).is_err());
    }
    Ok(())
}

#[test]
fn macos_gui_bundle_reads_sdk_from_the_intel_minimum_version_command() -> Result<()> {
    let directory = TestDirectory::new();
    let gui = directory.0.join("arcforge");
    let target = "x86_64-apple-darwin";
    let mut bytes = [0_u8; 64];
    bytes[..4].copy_from_slice(b"\xcf\xfa\xed\xfe");
    bytes[4..8].copy_from_slice(&0x0100_0007_u32.to_le_bytes());
    bytes[16..20].copy_from_slice(&1_u32.to_le_bytes());
    bytes[20..24].copy_from_slice(&16_u32.to_le_bytes());
    bytes[32..36].copy_from_slice(&0x24_u32.to_le_bytes()); // LC_VERSION_MIN_MACOSX
    bytes[36..40].copy_from_slice(&16_u32.to_le_bytes());
    bytes[40..44].copy_from_slice(&0x000a_0c00_u32.to_le_bytes()); // Minimum OS 10.12
    bytes[44..48].copy_from_slice(&0x001a_0200_u32.to_le_bytes()); // SDK 26.2
    fs::write(&gui, bytes)?;
    verify_packaged_binary(&gui, target)?;

    bytes[44..48].copy_from_slice(&0x000f_0500_u32.to_le_bytes()); // SDK 15.5
    fs::write(&gui, bytes)?;
    let error = verify_packaged_binary(&gui, target).expect_err("older toolbar SDK accepted");
    assert!(
        error
            .to_string()
            .contains("was linked with macOS SDK 15.5.0")
    );

    bytes[36..40].copy_from_slice(&12_u32.to_le_bytes());
    fs::write(&gui, bytes)?;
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
    let cli = directory.0.join("arcforge-cli.exe");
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
    verify_packaged_binary(&gui, target)?;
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
fn windows_bundles_explain_the_unregistered_preview_handler() {
    let windows = development_bundle_text("0.1.0", "aarch64-pc-windows-msvc");
    assert!(
        windows.contains("regsvr32 arcforge_preview.dll"),
        "{windows}"
    );
    assert!(
        windows.contains("regsvr32 /u arcforge_preview.dll"),
        "{windows}"
    );
    assert!(windows.contains("No file associations, shell extensions"));
    let linux = development_bundle_text("0.1.0", "x86_64-unknown-linux-gnu");
    assert!(!linux.contains("arcforge_preview.dll"));
}
