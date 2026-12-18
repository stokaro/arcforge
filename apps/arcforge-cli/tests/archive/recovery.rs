//! RAR recovery volumes and recovery records through the CLI (#83):
//! `volumes check` says which volumes are missing or damaged and exits 10
//! when one is, `volumes rebuild` writes them again as RAR's `rc` does,
//! `repair` writes a repaired copy as RAR's `r` does, and `create` adds
//! both to a new archive.

use super::layouts::recovery_sets;
use super::volumes::native_paths;
use super::*;

fn run(command: &str, args: &[&str], target: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(command.split(' '))
        .args(args)
        .arg("--")
        .arg(target)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("run the CLI")
}

fn conditions(value: &Value) -> Vec<String> {
    value["data"]["check"]["volumes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|volume| volume["condition"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn check_volumes_finds_a_missing_volume_and_rebuild_volumes_writes_it_again() {
    let fixture = Fixture::new();
    recovery_sets(&fixture);
    for set in ["rev3", "rev5"] {
        let first = fixture.0.join(format!("{set}.part1.rar"));
        let intact = success(run("volumes check", &["--json"], &first));
        assert_eq!(conditions(&intact), ["intact"; 4]);
        assert_eq!(intact["data"]["check"]["can_rebuild"], true);

        let second = fixture.0.join(format!("{set}.part2.rar"));
        let original = fs::read(&second).unwrap();
        fs::remove_file(&second).unwrap();
        let output = run("volumes check", &["--json"], &first);
        assert_eq!(output.status.code(), Some(10));
        let missing: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            conditions(&missing),
            ["intact", "missing", "intact", "intact"]
        );
        let output = run("volumes check", &[], &first);
        assert_eq!(output.status.code(), Some(10));
        assert!(output.stderr.is_empty());
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(text.contains("1 missing"), "{text}");
        assert!(
            text.contains("Rebuild with 'afc volumes rebuild'."),
            "{text}"
        );

        let rebuilt = success(run("volumes rebuild", &["--json"], &first));
        assert_eq!(
            native_paths(&rebuilt["data"]["report"]["written"]),
            std::slice::from_ref(&second)
        );
        assert_eq!(fs::read(&second).unwrap(), original, "{set}");
        let output = run("volumes rebuild", &[], &first);
        assert!(output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("Nothing to rebuild."),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

#[test]
fn a_damaged_volume_is_rebuilt_only_into_another_folder() {
    let fixture = Fixture::new();
    recovery_sets(&fixture);
    let third = fixture.0.join("rev5.part3.rar");
    let original = fs::read(&third).unwrap();
    let mut damaged = original.clone();
    damaged[500] ^= 0x11;
    fs::write(&third, &damaged).unwrap();
    let first = fixture.0.join("rev5.part1.rar");
    let output = run("volumes check", &[], &first);
    assert_eq!(output.status.code(), Some(10));
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("Damaged"), "{text}");
    assert!(
        text.contains("'afc volumes rebuild' and --output, a folder outside the set"),
        "{text}"
    );

    let output = run("volumes rebuild", &[], &first);
    assert_eq!(output.status.code(), Some(4));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("never replaced"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&third).unwrap(), damaged);

    let elsewhere = fixture.0.join("rebuilt");
    fs::create_dir(&elsewhere).unwrap();
    let target = elsewhere.to_str().unwrap();
    success(run(
        "volumes rebuild",
        &["--json", "--output", target],
        &first,
    ));
    assert_eq!(
        fs::read(elsewhere.join("rev5.part3.rar")).unwrap(),
        original
    );
    assert_eq!(fs::read(&third).unwrap(), damaged);
}

/// An archive that does not open says what RAR's recovery data can do for
/// it, as the desktop's alert offers it: a recovery volume and a set missing
/// a volume with recovery volumes beside it point to the volume commands, a
/// RAR whose headers are damaged to `repair`. A set missing a volume with
/// no recovery volume beside it gets no such hint.
#[test]
fn an_archive_that_does_not_open_points_to_its_recovery_data() {
    let text = |output: Output| String::from_utf8_lossy(&output.stderr).into_owned();
    let fixture = Fixture::new();
    recovery_sets(&fixture);
    let output = run("list", &[], &fixture.0.join("rev5.part1.rev"));
    assert_eq!(output.status.code(), Some(7));
    let shown = text(output);
    assert!(
        shown.contains("rebuild its missing or damaged volumes"),
        "{shown}"
    );
    assert!(shown.contains("with 'afc volumes rebuild'."), "{shown}");

    fs::remove_file(fixture.0.join("rev5.part2.rar")).unwrap();
    let first = fixture.0.join("rev5.part1.rar");
    let output = run("list", &[], &first);
    assert_eq!(output.status.code(), Some(17));
    let shown = text(output);
    assert!(
        shown.contains("Recovery volumes of the set are beside it"),
        "{shown}"
    );
    for name in ["rev5.part1.rev", "rev5.part2.rev"] {
        fs::remove_file(fixture.0.join(name)).unwrap();
    }
    let shown = text(run("list", &[], &first));
    assert!(!shown.contains("volumes rebuild"), "{shown}");

    // A changed byte in the main header fails its CRC32.
    let mut broken = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rars/rar50/rar723_unix_qo_rr_comment.rar"),
    )
    .unwrap();
    broken[12] ^= 0x55;
    let path = fixture.0.join("broken.rar");
    fs::write(&path, broken).unwrap();
    let output = run("list", &[], &path);
    assert_eq!(output.status.code(), Some(9));
    let shown = text(output);
    assert!(shown.contains("'afc repair <rar> -o <file>'"), "{shown}");
    assert_eq!(shown.matches("checksum mismatch").count(), 2, "{shown}");
}

/// RAR 3.00 wrote one compressed file and a recovery record; its packed
/// data runs from byte 67 to byte 9819.
#[test]
fn repair_writes_a_repaired_copy_and_leaves_the_archive_alone() {
    let fixture = Fixture::new();
    let original = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rars/rar15_40/rar300/with_recovery_rar300.rar"),
    )
    .unwrap();
    let damaged_path = fixture.0.join("damaged.rar");
    let mut damaged = original.clone();
    damaged[5_000] ^= 0x55;
    fs::write(&damaged_path, &damaged).unwrap();
    let repaired = fixture.0.join("repaired.rar");
    let target = repaired.to_str().unwrap();
    let value = success(run(
        "repair",
        &["--json", "--output", target],
        &damaged_path,
    ));
    assert_eq!(value["data"]["report"]["data_repaired"], true);
    assert_eq!(fs::read(&repaired).unwrap(), original);
    assert_eq!(fs::read(&damaged_path).unwrap(), damaged);

    // The repaired copy tests clean; the damaged archive does not.
    success(cli("test", &repaired, &["--json"]));

    // A file at --output is never replaced.
    let output = run("repair", &["--output", target], &damaged_path);
    assert_eq!(output.status.code(), Some(4));
    assert_eq!(fs::read(&repaired).unwrap(), original);

    // repair needs --output.
    let output = run("repair", &[], &damaged_path);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn create_adds_a_recovery_record_and_recovery_volumes() {
    let fixture = Fixture::new();
    let input = fixture.0.join("payload.bin");
    let mut state = 0x2545_f491_u32;
    let bytes: Vec<u8> = (0..120_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    fs::write(&input, &bytes).unwrap();
    let create = |name: &str, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_afc"))
            .arg("create")
            .arg(fixture.0.join(name))
            .arg(&input)
            .args(args)
            .output()
            .unwrap()
    };
    let created = success(create(
        "Backup.rar",
        &[
            "--format",
            "rar",
            "--volume-size",
            "16KiB",
            "--recovery-record",
            "5%",
            "--recovery-volumes",
            "2",
            "--json",
        ],
    ));
    let volumes = native_paths(&created["data"]["report"]["volumes"]);
    let recovery = native_paths(&created["data"]["report"]["recovery_volumes"]);
    assert_eq!(
        recovery
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
        ["Backup.part01.rev", "Backup.part02.rev"]
    );
    let check = success(run("volumes check", &["--json"], &volumes[0]));
    assert_eq!(conditions(&check), vec!["intact"; volumes.len()]);
    assert_eq!(
        check["data"]["check"]["recovery_volumes"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // Each volume carries a recovery record: the damaged first volume is
    // repaired from its own.
    let first = fs::read(&volumes[0]).unwrap();
    let mut damaged = first.clone();
    damaged[first.len() / 2] ^= 0x77;
    let damaged_path = fixture.0.join("damaged.rar");
    fs::write(&damaged_path, &damaged).unwrap();
    let repaired = fixture.0.join("repaired.rar");
    success(run(
        "repair",
        &["--json", "--output", repaired.to_str().unwrap()],
        &damaged_path,
    ));
    assert_eq!(fs::read(&repaired).unwrap(), first);

    // Recovery volumes need a RAR 5 volume set; a bad percent is refused.
    for (name, args, message) in [
        (
            "Other.rar",
            &["--recovery-volumes", "2"][..],
            "is about a volume set and needs '--volume-size'",
        ),
        (
            "Other.rar",
            &[
                "--format",
                "rar4",
                "--volume-size",
                "32KiB",
                "--recovery-volumes",
                "1",
            ],
            "'--recovery-volumes' does not apply to rar4. It is for rar",
        ),
        (
            "Other.rar",
            &["--recovery-record", "0"],
            "'--recovery-record' does not accept",
        ),
        (
            "Other.rar",
            &["--recovery-record", "101%"],
            "'--recovery-record' does not accept",
        ),
        (
            "Other.zip",
            &["--recovery-record", "3"],
            "'--recovery-record' does not apply to zip. It is for rar and rar4",
        ),
    ] {
        let output = create(name, args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let text = String::from_utf8_lossy(&output.stderr);
        assert!(text.contains(message), "{args:?}: {text}");
        assert!(!fixture.0.join(name).exists());
    }
}
