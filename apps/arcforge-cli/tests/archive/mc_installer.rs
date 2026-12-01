use super::*;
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
        self.command_from(Path::new(env!("CARGO_BIN_EXE_arcforge-cli")), action)
    }

    fn command_from(&self, executable: &Path, action: &str) -> Command {
        let mut command = Command::new(executable);
        command
            .args(["mc", action, "--mc"])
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
fn mc_installer_plan_probes_without_creating_target_profile_directories() {
    let profile = Profile::new();
    fs::write(profile.fixture.0.join(".mc.menu"), LOCAL_MENU).unwrap();
    let plan = text(profile.command("plan").output().unwrap());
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
    text(profile.command("install").output().unwrap());
    let initial = fs::read(&menu).unwrap();
    assert!(initial.starts_with(STOCK_MENU));
    assert!(String::from_utf8_lossy(&initial).contains("B  Extract with ArcForge"));
    assert!(!profile.config().join("mc.ext.ini").exists());
    assert_eq!(
        fs::read(profile.system.join("mc.ext.ini")).unwrap(),
        STOCK_ASSOCIATIONS
    );
    let id = fs::metadata(&menu).unwrap();
    text(profile.command("install").output().unwrap());
    use std::os::unix::fs::MetadataExt;
    assert_eq!(fs::metadata(&menu).unwrap().ino(), id.ino());
    assert_eq!(fs::read(&menu).unwrap(), initial);
    text(profile.command("uninstall").output().unwrap());
    assert!(!menu.exists());
    assert_eq!(
        fs::read(profile.system.join("mc.menu")).unwrap(),
        STOCK_MENU
    );
    text(profile.command("install").output().unwrap());
    assert_eq!(fs::read(&menu).unwrap(), initial);
}

#[test]
fn mc_installer_preserves_user_bytes_and_refuses_an_edited_owned_action() {
    let profile = Profile::new();
    fs::create_dir_all(profile.config()).unwrap();
    let menu = profile.config().join("menu");
    let original = b"Z  User menu\n    true";
    fs::write(&menu, original).unwrap();
    text(profile.command("install").output().unwrap());
    let installed = fs::read_to_string(&menu).unwrap();
    let modified = installed.replace("Extract with ArcForge", "Operator change inside the block");
    fs::write(&menu, &modified).unwrap();
    let remove = profile.command("uninstall").output().unwrap();
    assert!(!remove.status.success());
    assert!(String::from_utf8_lossy(&remove.stderr).contains("modified"));
    assert_eq!(fs::read_to_string(&menu).unwrap(), modified);
    fs::write(&menu, &installed).unwrap();
    text(profile.command("uninstall").output().unwrap());
    assert_eq!(fs::read(&menu).unwrap(), original);

    text(profile.command("install").output().unwrap());
    let mut existing = fs::read(&menu).unwrap();
    existing.extend_from_slice(b"Y  Later edit\n    true\n");
    fs::write(&menu, existing).unwrap();
    text(profile.command("uninstall").output().unwrap());
    assert_eq!(
        fs::read(&menu).unwrap(),
        b"Z  User menu\n    true\nY  Later edit\n    true\n"
    );

    fs::write(&menu, original).unwrap();
    text(profile.command("install").output().unwrap());
    let updated = fs::read_to_string(&menu).unwrap().replace(
        "Z  User menu\n    true\n",
        "Z  Edited user menu\n    true\n\n",
    );
    fs::write(&menu, updated).unwrap();
    text(profile.command("uninstall").output().unwrap());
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
            .command("plan")
            .env("MC_PROFILE_ROOT", &alternate)
            .output()
            .unwrap(),
    );
    assert!(plan.contains("real profile override/.config/mc/menu"));
    assert!(!alternate.exists());
    text(
        profile
            .command("install")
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
    let executable = profile.fixture.0.join("ArcForge's 100% build");
    fs::copy(env!("CARGO_BIN_EXE_arcforge-cli"), &executable).unwrap();
    let menu = profile.config().join("menu");
    text(
        profile
            .command_from(&executable, "install")
            .output()
            .unwrap(),
    );
    let old = fs::read_to_string(&menu).unwrap();
    assert!(old.contains("ArcForge'\\''s 100%% build"));

    let upgrade = text(profile.command("install").output().unwrap());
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
            .command("uninstall")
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
    text(profile.command("install").output().unwrap());
    let backup = fs::read_dir(profile.config())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.file_name().unwrap() != "menu")
        .unwrap();
    text(profile.command("uninstall").output().unwrap());
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o644)).unwrap();
    for action in ["plan", "install"] {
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
    for action in ["plan", "install", "uninstall"] {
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
            .command("plan")
            .env("MC_PROFILE_ROOT", same_with_slash)
            .output()
            .unwrap(),
    );
    assert!(plan.contains(".config/mc/menu"));
    assert!(!plan.contains("target config/mc/menu"));
    assert!(!profile.fixture.0.join(".config").exists());

    let result = profile
        .command("plan")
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
    for action in ["plan", "install"] {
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
    text(profile.command("install").output().unwrap());
    let extension = profile.config().join("mc.ext.ini");
    fs::create_dir(&extension).unwrap();
    let removed = text(
        profile
            .command("uninstall")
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
    text(profile.command("install").output().unwrap());
    let backup = fs::read_dir(profile.config())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.file_name().unwrap() != "menu")
        .unwrap();
    text(profile.command("uninstall").output().unwrap());
    assert!(
        Command::new("/bin/chmod")
            .args(["+a", "everyone allow read,write"])
            .arg(&backup)
            .status()
            .unwrap()
            .success()
    );
    for action in ["plan", "install"] {
        let result = profile.command(action).output().unwrap();
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("extended ACL"));
        assert_eq!(fs::read(&menu).unwrap(), STOCK_MENU);
        assert_eq!(fs::read(&backup).unwrap(), STOCK_MENU);
    }
}
