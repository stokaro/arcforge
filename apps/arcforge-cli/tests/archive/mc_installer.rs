use super::*;
use sha2::{Digest as _, Sha256};
use std::os::unix::fs::PermissionsExt;

const STOCK_MENU: &[u8] = b"A  Existing archive action\n    true\n";
const STOCK_ASSOCIATIONS: &[u8] =
    b"[mc.ext.ini]\nVersion=4.0\n[zip]\nShell=.zip\nOpen=%cd %p/uzip://\n";
const LOCAL_MENU: &[u8] = b"Z  Project menu\n    true\n";

struct Profile {
    fixture: Fixture,
    mc: PathBuf,
    system: PathBuf,
}

impl Profile {
    fn new() -> Self {
        let fixture = Fixture::new();
        let system = fixture.0.join("system profile");
        fs::create_dir(&system).unwrap();
        fs::write(system.join("mc.menu"), STOCK_MENU).unwrap();
        fs::write(system.join("mc.ext.ini"), STOCK_ASSOCIATIONS).unwrap();
        let mc = fixture.0.join("mc test executable");
        fs::write(
            &mc,
            r#"#!/bin/sh
if [ -n "$TEST_MC_TERM" ] && [ "$TERM" != "$TEST_MC_TERM" ]; then
    exit 7
fi
case "$1" in
    --version)
        printf 'GNU Midnight Commander %s\n' "${TEST_MC_VERSION:-4.8.33}"
        ;;
    -F)
        profile=${MC_PROFILE_ROOT:-$HOME}
        if [ "$profile" = "$HOME" ]; then
            config=${XDG_CONFIG_HOME:-$HOME/.config}/mc
            data=${XDG_DATA_HOME:-$HOME/.local/share}/mc
            cache=${XDG_CACHE_HOME:-$HOME/.cache}/mc
        else
            config=$profile/.config/mc
            data=$profile/.local/share/mc
            cache=$profile/.cache/mc
        fi
        mkdir -p -- "$config" "$data" "$cache" || exit 1
        printf 'Home directory: %s\nProfile root directory: %s\n\n' "$HOME" "$profile"
        printf '[System data]\n    Config directory: %s/\n    Data directory:   %s/\n' "$TEST_MC_SYSTEM" "$TEST_MC_SYSTEM"
        printf '[User data]\n    Config directory: %s/\n    Data directory:   %s/\n' "$config" "$data"
        ;;
    *) exit 2 ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&mc, fs::Permissions::from_mode(0o700)).unwrap();
        Self {
            fixture,
            mc,
            system,
        }
    }

    fn config(&self) -> PathBuf {
        self.fixture.0.join("target config/mc")
    }

    fn command(&self, action: &str) -> Command {
        self.command_from(Path::new(env!("CARGO_BIN_EXE_afc")), action)
    }

    fn command_from(&self, executable: &Path, action: &str) -> Command {
        let mut command = Command::new(executable);
        command
            .arg("mc")
            .args(action.split(' '))
            .arg("--mc")
            .arg(&self.mc)
            .env("HOME", &self.fixture.0)
            .env_remove("MC_PROFILE_ROOT")
            .env("XDG_CONFIG_HOME", self.fixture.0.join("target config"))
            .env("XDG_DATA_HOME", self.fixture.0.join("target data"))
            .env("XDG_CACHE_HOME", self.fixture.0.join("target cache"))
            .env("TEST_MC_SYSTEM", &self.system)
            .current_dir(&self.fixture.0);
        command
    }

    fn qualification(&self, cli: &Path) -> PathBuf {
        let report = self.fixture.0.join("qualification 'report'.json");
        let digest = |bytes| format!("{:x}", Sha256::digest(bytes));
        fs::write(
            &report,
            serde_json::to_vec(&serde_json::json!({
                "schema": "arcforge.mc-host-qualification.v1",
                "qualified": true,
                "system": if cfg!(target_os = "macos") { "Darwin" } else { "Linux" },
                "architecture": if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
                    "arm64"
                } else {
                    std::env::consts::ARCH
                },
                "mc_version": ["GNU Midnight Commander 4.8.33"],
                "sha256": {
                    "host": digest(fs::read(&self.mc).unwrap()),
                    "cli": digest(fs::read(cli).unwrap()),
                    "callback": digest(include_bytes!(
                        "../../../../integrations/midnight-commander/uarcforge"
                    ).to_vec()),
                },
                "invalid_cases": {},
                "unsafe_cases": [],
                "adapter_error": null,
                "adapter_checks": ["installer boundary fixture"],
            }))
            .unwrap(),
        )
        .unwrap();
        report
    }

    fn view_command(&self, action: &str, report: &Path) -> Command {
        let mut command = self.command(action);
        command
            .arg("--host")
            .arg(&self.mc)
            .arg("--qualification")
            .arg(report);
        command
    }
}

fn text(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn mc_installer_view_plan_seeds_all_associations_and_restores_the_original_fallback() {
    let profile = Profile::new();
    let report = profile.qualification(Path::new(env!("CARGO_BIN_EXE_afc")));
    let destination = profile.config().join("mc.ext.ini");
    let plan = text(
        profile
            .view_command("view install --dry-run", &report)
            .env_remove("TERM")
            .env("TEST_MC_TERM", "xterm-256color")
            .output()
            .unwrap(),
    );
    assert!(plan.contains("system profile/mc.ext.ini"));
    assert!(plan.contains("target config/mc/mc.ext.ini"));
    assert!(plan.contains("qualified"));
    assert!(!profile.config().exists());

    text(
        profile
            .view_command("view install", &report)
            .output()
            .unwrap(),
    );
    let saved = fs::read(&destination).unwrap();
    assert!(saved.starts_with(STOCK_ASSOCIATIONS));
    let visible = String::from_utf8_lossy(&saved);
    assert!(visible.contains("[ArcForge prepared view]"));
    assert!(visible.contains("mc view open %p"));
    assert!(!profile.config().join("menu").exists());
    use std::os::unix::fs::MetadataExt as _;
    let installed = fs::metadata(&destination).unwrap();
    text(
        profile
            .view_command("view install", &report)
            .output()
            .unwrap(),
    );
    assert_eq!(fs::metadata(&destination).unwrap().ino(), installed.ino());
    assert_eq!(fs::read(&destination).unwrap(), saved);

    text(profile.command("view uninstall").output().unwrap());
    assert!(!destination.exists());
    assert_eq!(
        fs::read(profile.system.join("mc.ext.ini")).unwrap(),
        STOCK_ASSOCIATIONS
    );
}

#[test]
fn mc_installer_view_refuses_unqualified_hosts_before_writing_the_profile() {
    let profile = Profile::new();
    let report = profile.qualification(Path::new(env!("CARGO_BIN_EXE_afc")));
    let changed = profile.fixture.0.join("changed host");
    fs::write(&changed, b"#!/bin/sh\nexit 99\n").unwrap();
    fs::set_permissions(&changed, fs::Permissions::from_mode(0o700)).unwrap();
    let output = profile
        .command("view install")
        .arg("--host")
        .arg(changed)
        .arg("--qualification")
        .arg(report)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("does not match the qualification report")
    );
    assert!(!profile.config().exists());
}

#[test]
fn mc_installer_view_upgrades_only_the_owned_block_and_preserves_later_edits() {
    let profile = Profile::new();
    let report = profile.qualification(Path::new(env!("CARGO_BIN_EXE_afc")));
    let destination = profile.config().join("mc.ext.ini");
    fs::create_dir_all(profile.config()).unwrap();
    let original = b"# User overrides\r\n[mc.ext.ini]\r\nVersion=4.0\r\n[plain]\r\nShell=.txt\r\nView=%view{ascii} cat %f";
    fs::write(&destination, original).unwrap();
    text(
        profile
            .view_command("view install", &report)
            .output()
            .unwrap(),
    );
    let previous = fs::read(&destination).unwrap();
    assert!(previous.starts_with(original));
    let next_report = report.with_file_name("new %r \\ report.json");
    fs::rename(&report, &next_report).unwrap();
    let plan = text(
        profile
            .view_command("view install --dry-run", &next_report)
            .output()
            .unwrap(),
    );
    assert!(plan.contains(".mc.ext.ini.arcforge-backup-"));
    assert_eq!(fs::read(&destination).unwrap(), previous);
    text(
        profile
            .view_command("view install", &next_report)
            .output()
            .unwrap(),
    );
    let upgraded = fs::read(&destination).unwrap();
    assert_ne!(upgraded, previous);
    assert!(upgraded.starts_with(original));
    assert!(String::from_utf8_lossy(&upgraded).contains("new %%r \\\\ report.json"));

    let extra = b"\n[user archive]\nShell=.tar\nOpen=%cd %p/utar://\n";
    let mut edited = upgraded;
    edited.extend_from_slice(extra);
    fs::write(&destination, &edited).unwrap();
    text(profile.command("view uninstall").output().unwrap());
    assert_eq!(
        fs::read(&destination).unwrap(),
        [original.as_slice(), b"\n", extra].concat()
    );
    let backups = fs::read_dir(profile.config())
        .unwrap()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".mc.ext.ini.arcforge-backup-")
        })
        .collect::<Vec<_>>();
    assert!(
        backups
            .iter()
            .any(|entry| fs::read(entry.path()).unwrap() == previous)
    );
    assert!(
        backups
            .iter()
            .all(|entry| entry.metadata().unwrap().permissions().mode() & 0o777 == 0o600)
    );
}

#[test]
fn mc_installer_view_refuses_user_rules_and_modified_blocks() {
    let profile = Profile::new();
    let report = profile.qualification(Path::new(env!("CARGO_BIN_EXE_afc")));
    fs::create_dir_all(profile.config()).unwrap();
    let target = profile.config().join("mc.ext.ini");
    let conflict = [STOCK_ASSOCIATIONS, b"[custom]\nShell=.afview\nOpen=true\n"].concat();
    fs::write(&target, &conflict).unwrap();
    let install = profile
        .view_command("view install", &report)
        .output()
        .unwrap();
    assert!(!install.status.success());
    assert!(String::from_utf8_lossy(&install.stderr).contains("existing rule handles .afview"));
    assert_eq!(fs::read(&target).unwrap(), conflict);

    fs::write(&target, STOCK_ASSOCIATIONS).unwrap();
    text(
        profile
            .view_command("view install", &report)
            .output()
            .unwrap(),
    );
    let edited = fs::read_to_string(&target)
        .unwrap()
        .replace("mc view open", "mc view other");
    fs::write(&target, edited.as_bytes()).unwrap();
    let remove = profile.command("view uninstall").output().unwrap();
    assert!(!remove.status.success());
    assert!(String::from_utf8_lossy(&remove.stderr).contains("association was modified"));
    assert_eq!(fs::read_to_string(&target).unwrap(), edited);
}

#[test]
fn mc_installer_view_rejects_malformed_locale_keys_without_writing() {
    let profile = Profile::new();
    let report = profile.qualification(Path::new(env!("CARGO_BIN_EXE_afc")));
    fs::create_dir_all(profile.config()).unwrap();
    let target = profile.config().join("mc.ext.ini");
    for locale in ["en us", "?", "\u{1f33b}"] {
        let original = [
            format!("[custom]\nOpen[{locale}]=true\n").as_bytes(),
            STOCK_ASSOCIATIONS,
        ]
        .concat();
        fs::write(&target, &original).unwrap();
        let plan = profile
            .view_command("view install --dry-run", &report)
            .output()
            .unwrap();
        assert!(!plan.status.success());
        assert!(String::from_utf8_lossy(&plan.stderr).contains("complete UTF-8 configuration"));
        assert_eq!(fs::read(&target).unwrap(), original);
    }
    let localized =
        "[custom]\nRegex=[.]af[v]iew$\nOpen[cs_CZ.UTF-8]=true\nOpen[文]=true\n".as_bytes();
    let existing = [localized, STOCK_ASSOCIATIONS].concat();
    fs::write(&target, &existing).unwrap();
    text(
        profile
            .view_command("view install", &report)
            .output()
            .unwrap(),
    );
    assert!(fs::read(&target).unwrap().starts_with(&existing));
}

#[test]
fn mc_installer_view_edits_a_configuration_larger_than_the_former_limit() {
    // A 1.5 MiB mc.ext.ini, past the 1 MiB the installer read before.
    let profile = Profile::new();
    let report = profile.qualification(Path::new(env!("CARGO_BIN_EXE_afc")));
    fs::create_dir_all(profile.config()).unwrap();
    let target = profile.config().join("mc.ext.ini");
    let mut original = STOCK_ASSOCIATIONS.to_vec();
    original.push(b'#');
    original.resize(3 * 512 * 1024, b'x');
    original.push(b'\n');
    fs::write(&target, &original).unwrap();
    text(
        profile
            .view_command("view install --dry-run", &report)
            .output()
            .unwrap(),
    );
    assert_eq!(fs::read(&target).unwrap(), original);
    text(
        profile
            .view_command("view install", &report)
            .output()
            .unwrap(),
    );
    let saved = fs::read(&target).unwrap();
    assert!(saved.starts_with(&original));
    assert!(String::from_utf8_lossy(&saved).contains("[ArcForge prepared view]"));
    text(profile.command("view uninstall").output().unwrap());
    assert_eq!(fs::read(&target).unwrap(), original);
}

#[test]
fn mc_installer_plan_probes_without_creating_target_profile_directories() {
    let profile = Profile::new();
    fs::write(profile.fixture.0.join(".mc.menu"), LOCAL_MENU).unwrap();
    let plan = text(profile.command("menu install --dry-run").output().unwrap());
    assert!(plan.contains("mc.menu"));
    assert!(plan.contains("target config/mc/menu"));
    assert!(plan.contains("mc.ext.ini"));
    assert!(plan.contains(".mc.menu"));
    for leaf in ["target config", "target data", "target cache"] {
        assert!(!profile.fixture.0.join(leaf).exists());
    }
}

#[test]
fn mc_installer_seeds_the_stock_menu_and_restores_fallback_on_remove() {
    let profile = Profile::new();
    let menu = profile.config().join("menu");
    text(profile.command("menu install").output().unwrap());
    let initial = fs::read(&menu).unwrap();
    assert!(initial.starts_with(STOCK_MENU));
    assert!(String::from_utf8_lossy(&initial).contains("B  Extract with ArcForge"));
    assert!(!profile.config().join("mc.ext.ini").exists());
    assert_eq!(
        fs::read(profile.system.join("mc.ext.ini")).unwrap(),
        STOCK_ASSOCIATIONS
    );
    let id = fs::metadata(&menu).unwrap();
    text(profile.command("menu install").output().unwrap());
    use std::os::unix::fs::MetadataExt;
    assert_eq!(fs::metadata(&menu).unwrap().ino(), id.ino());
    assert_eq!(fs::read(&menu).unwrap(), initial);
    text(profile.command("menu uninstall").output().unwrap());
    assert!(!menu.exists());
    assert_eq!(
        fs::read(profile.system.join("mc.menu")).unwrap(),
        STOCK_MENU
    );
    text(profile.command("menu install").output().unwrap());
    assert_eq!(fs::read(&menu).unwrap(), initial);
}

#[test]
fn mc_installer_preserves_user_bytes_and_refuses_an_edited_owned_action() {
    let profile = Profile::new();
    fs::create_dir_all(profile.config()).unwrap();
    let menu = profile.config().join("menu");
    let original = b"Z  User menu\n    true";
    fs::write(&menu, original).unwrap();
    text(profile.command("menu install").output().unwrap());
    let installed = fs::read_to_string(&menu).unwrap();
    let modified = installed.replace("Extract with ArcForge", "Operator change inside the block");
    fs::write(&menu, &modified).unwrap();
    let remove = profile.command("menu uninstall").output().unwrap();
    assert!(!remove.status.success());
    assert!(String::from_utf8_lossy(&remove.stderr).contains("modified"));
    assert_eq!(fs::read_to_string(&menu).unwrap(), modified);
    fs::write(&menu, &installed).unwrap();
    text(profile.command("menu uninstall").output().unwrap());
    assert_eq!(fs::read(&menu).unwrap(), original);

    text(profile.command("menu install").output().unwrap());
    let mut existing = fs::read(&menu).unwrap();
    existing.extend_from_slice(b"Y  Later edit\n    true\n");
    fs::write(&menu, existing).unwrap();
    text(profile.command("menu uninstall").output().unwrap());
    assert_eq!(
        fs::read(&menu).unwrap(),
        b"Z  User menu\n    true\nY  Later edit\n    true\n"
    );

    fs::write(&menu, original).unwrap();
    text(profile.command("menu install").output().unwrap());
    let updated = fs::read_to_string(&menu).unwrap().replace(
        "Z  User menu\n    true\n",
        "Z  Edited user menu\n    true\n\n",
    );
    fs::write(&menu, updated).unwrap();
    text(profile.command("menu uninstall").output().unwrap());
    assert_eq!(
        fs::read(&menu).unwrap(),
        b"Z  Edited user menu\n    true\n\n"
    );
}

#[test]
fn mc_installer_honors_the_mc_profile_root_before_xdg_overrides() {
    let profile = Profile::new();
    let alternate = profile.fixture.0.join("real profile override");
    let plan = text(
        profile
            .command("menu install --dry-run")
            .env("MC_PROFILE_ROOT", &alternate)
            .output()
            .unwrap(),
    );
    assert!(plan.contains("real profile override/.config/mc/menu"));
    assert!(!alternate.exists());
    text(
        profile
            .command("menu install")
            .env("MC_PROFILE_ROOT", &alternate)
            .output()
            .unwrap(),
    );
    assert!(alternate.join(".config/mc/menu").is_file());
    assert!(!profile.config().exists());
}

#[test]
fn mc_installer_upgrades_the_owned_action_and_recovers_without_mc() {
    let profile = Profile::new();
    let binary = Path::new(env!("CARGO_BIN_EXE_afc"));
    // A copy, not a hard link: a link changes the ctime of the shared binary,
    // and a view test running meanwhile then refuses it as not qualified.
    // cp writes it, so no writable descriptor of it is in this process for
    // another test's fork to inherit.
    let alternate = tempfile::tempdir_in(binary.parent().unwrap()).unwrap();
    let executable = alternate.path().join("ArcForge's 100% build");
    let copied = Command::new("cp")
        .arg(binary)
        .arg(&executable)
        .status()
        .unwrap();
    assert!(copied.success());
    let menu = profile.config().join("menu");
    text(
        profile
            .command_from(&executable, "menu install")
            .output()
            .unwrap(),
    );
    let old = fs::read_to_string(&menu).unwrap();
    assert!(old.contains("ArcForge'\\''s 100%% build"));

    let upgrade = text(profile.command("menu install").output().unwrap());
    assert!(upgrade.contains("Backup at "));
    let upgraded = fs::read(&menu).unwrap();
    assert!(upgraded.starts_with(STOCK_MENU));
    assert_ne!(upgraded, old.as_bytes());
    let backup = fs::read_dir(profile.config())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".menu.arcforge-backup-")
        })
        .unwrap();
    assert_eq!(fs::read(&backup).unwrap(), old.as_bytes());
    assert_eq!(
        fs::metadata(&backup).unwrap().permissions().mode() & 0o777,
        0o600
    );

    fs::remove_file(&profile.mc).unwrap();
    text(
        profile
            .command("menu uninstall")
            .arg("--config-dir")
            .arg(profile.config())
            .output()
            .unwrap(),
    );
    assert!(!menu.exists());
    assert_eq!(fs::read(backup).unwrap(), old.as_bytes());
}

#[test]
fn mc_installer_rejects_an_unsafe_existing_backup_during_plan() {
    let profile = Profile::new();
    fs::create_dir_all(profile.config()).unwrap();
    let menu = profile.config().join("menu");
    fs::write(&menu, STOCK_MENU).unwrap();
    text(profile.command("menu install").output().unwrap());
    let backup = fs::read_dir(profile.config())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.file_name().unwrap() != "menu")
        .unwrap();
    text(profile.command("menu uninstall").output().unwrap());
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o644)).unwrap();
    for action in ["menu install --dry-run", "menu install"] {
        let result = profile.command(action).output().unwrap();
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("permissions"));
        assert_eq!(fs::read(&menu).unwrap(), STOCK_MENU);
        assert_eq!(fs::read(&backup).unwrap(), STOCK_MENU);
    }
}

#[test]
fn mc_installer_preserves_a_symlink_and_its_target() {
    let profile = Profile::new();
    let outside = profile.fixture.0.join("outside menu");
    fs::write(&outside, STOCK_MENU).unwrap();
    let config = profile.config();
    fs::create_dir_all(&config).unwrap();
    let user_menu = config.join("menu");
    std::os::unix::fs::symlink(&outside, &user_menu).unwrap();
    for action in ["menu install --dry-run", "menu install", "menu uninstall"] {
        assert!(!profile.command(action).output().unwrap().status.success());
        assert_eq!(fs::read_link(&user_menu).unwrap(), outside);
        assert_eq!(fs::read(&outside).unwrap(), STOCK_MENU);
        assert_eq!(fs::read_dir(&config).unwrap().count(), 1);
    }
}

#[test]
fn mc_installer_uses_the_hosts_exact_profile_root_comparison() {
    let profile = Profile::new();
    let mut same_with_slash = profile.fixture.0.clone().into_os_string();
    same_with_slash.push("/");
    let plan = text(
        profile
            .command("menu install --dry-run")
            .env("MC_PROFILE_ROOT", same_with_slash)
            .output()
            .unwrap(),
    );
    assert!(plan.contains(".config/mc/menu"));
    assert!(!plan.contains("target config/mc/menu"));
    assert!(!profile.fixture.0.join(".config").exists());

    let result = profile
        .command("menu install --dry-run")
        .env("XDG_CONFIG_HOME", "relative profile")
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("XDG_CONFIG_HOME must be absolute"));
    assert!(!profile.fixture.0.join("relative profile").exists());
}

#[test]
fn mc_installer_rejects_menus_that_mc_would_truncate_at_nul() {
    let profile = Profile::new();
    fs::create_dir_all(profile.config()).unwrap();
    let menu = profile.config().join("menu");
    let original = b"Z  Local menu\n    true\n\0";
    fs::write(&menu, original).unwrap();
    for action in ["menu install --dry-run", "menu install"] {
        let result = profile.command(action).output().unwrap();
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("NUL byte"));
        assert_eq!(fs::read(&menu).unwrap(), original);
        assert_eq!(fs::read_dir(profile.config()).unwrap().count(), 1);
    }
}

#[test]
fn mc_installer_recovers_the_menu_when_associations_cannot_be_read() {
    let profile = Profile::new();
    text(profile.command("menu install").output().unwrap());
    let extension = profile.config().join("mc.ext.ini");
    fs::create_dir(&extension).unwrap();
    let removed = text(
        profile
            .command("menu uninstall")
            .arg("--config-dir")
            .arg(profile.config())
            .output()
            .unwrap(),
    );
    assert!(removed.contains("File association inspection"));
    assert!(extension.is_dir());
    assert!(!profile.config().join("menu").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn mc_installer_refuses_a_backup_with_an_extended_acl() {
    let profile = Profile::new();
    fs::create_dir_all(profile.config()).unwrap();
    let menu = profile.config().join("menu");
    fs::write(&menu, STOCK_MENU).unwrap();
    text(profile.command("menu install").output().unwrap());
    let backup = fs::read_dir(profile.config())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.file_name().unwrap() != "menu")
        .unwrap();
    text(profile.command("menu uninstall").output().unwrap());
    assert!(
        Command::new("/bin/chmod")
            .args(["+a", "everyone allow read,write"])
            .arg(&backup)
            .status()
            .unwrap()
            .success()
    );
    for action in ["menu install --dry-run", "menu install"] {
        let result = profile.command(action).output().unwrap();
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("extended ACL"));
        assert_eq!(fs::read(&menu).unwrap(), STOCK_MENU);
        assert_eq!(fs::read(&backup).unwrap(), STOCK_MENU);
    }
}

/// Rewrite the body of ArcForge's block `label` in `file` as `edit` says,
/// with a checksum that matches, as an earlier version wrote it.
fn written_before(file: &Path, label: &str, edit: impl Fn(&str) -> String) {
    let text = fs::read_to_string(file).unwrap();
    let begin = format!("# BEGIN ArcForge {label} v1 ");
    let start = text.find(&begin).unwrap();
    let header_end = start + text[start..].find('\n').unwrap() + 1;
    let fields: Vec<&str> = text[start + begin.len()..header_end - 1]
        .split(' ')
        .collect();
    let (seed, pad) = (fields[0], fields[1]);
    let end = text.find(&format!("# END ArcForge {label}\n")).unwrap();
    let body = edit(&text[header_end..end]);
    let mut digest = Sha256::new();
    digest.update(format!("v1 {seed} {pad}\n"));
    digest.update(body.as_bytes());
    let header = format!("{begin}{seed} {pad} {:x}\n", digest.finalize());
    fs::write(
        file,
        [&text[..start], &header, &body, &text[end..]].concat(),
    )
    .unwrap();
}

/// The path of afc in a block, as the installer quotes it.
fn quoted_afc() -> String {
    format!("'{}'", env!("CARGO_BIN_EXE_afc"))
}

/// The program was called arcforge-cli before. The F2 action that it wrote
/// is ArcForge's own: afc replaces it and removes it.
#[test]
fn mc_installer_replaces_and_removes_the_action_of_arcforge_cli() {
    let profile = Profile::new();
    let menu = profile.config().join("menu");
    text(profile.command("menu install").output().unwrap());
    written_before(&menu, "F2", |body| {
        body.replace(&quoted_afc(), "'/usr/local/bin/arcforge-cli'")
            .replace("Run afc mc menu install.", "Run arcforge-cli mc install.")
    });
    let before = fs::read_to_string(&menu).unwrap();
    assert!(
        before.contains("arcforge_cli='/usr/local/bin/arcforge-cli'\n"),
        "{before}"
    );

    let upgrade = text(profile.command("menu install").output().unwrap());
    assert!(upgrade.contains("Backup at "), "{upgrade}");
    let upgraded = fs::read_to_string(&menu).unwrap();
    assert!(
        !upgraded.contains("/usr/local/bin/arcforge-cli"),
        "{upgraded}"
    );
    assert!(upgraded.contains("Run afc mc menu install."), "{upgraded}");

    fs::write(&menu, &before).unwrap();
    text(profile.command("menu uninstall").output().unwrap());
    assert!(!menu.exists());
}

/// The rule for prepared views that arcforge-cli wrote names a command
/// that afc does not have. afc replaces the rule and removes it.
#[test]
fn mc_installer_replaces_and_removes_the_view_rule_of_arcforge_cli() {
    let profile = Profile::new();
    let report = profile.qualification(Path::new(env!("CARGO_BIN_EXE_afc")));
    let associations = profile.config().join("mc.ext.ini");
    text(
        profile
            .view_command("view install", &report)
            .output()
            .unwrap(),
    );
    written_before(&associations, "AFVIEW", |body| {
        body.replace(
            &format!("{} mc view open %p --host ", quoted_afc()),
            "'/usr/local/bin/arcforge-cli' mc open-view %p --mc ",
        )
    });
    let before = fs::read_to_string(&associations).unwrap();
    assert!(
        before.contains("arcforge-cli' mc open-view %p --mc "),
        "{before}"
    );

    text(
        profile
            .view_command("view install", &report)
            .output()
            .unwrap(),
    );
    let upgraded = fs::read_to_string(&associations).unwrap();
    assert!(
        !upgraded.contains("/usr/local/bin/arcforge-cli"),
        "{upgraded}"
    );
    assert!(upgraded.contains(" mc view open %p --host "), "{upgraded}");

    fs::write(&associations, &before).unwrap();
    text(profile.command("view uninstall").output().unwrap());
    assert!(
        !fs::read_to_string(&associations)
            .map(|text| text.contains("ArcForge"))
            .unwrap_or(false)
    );
}
