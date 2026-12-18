use super::*;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _, symlink};

use super::large_open::many_entries;

fn private(fixture: &Fixture, name: &str) -> PathBuf {
    let path = fixture.0.join(name);
    fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
    path
}

fn prepare(directory: &Path, source: &Path, choices: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .args(["mc", "prepare-view"])
        .arg(directory)
        .arg(source)
        .args(choices)
        .output()
        .unwrap()
}

fn path(output: Output) -> PathBuf {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    PathBuf::from(String::from_utf8(output.stdout).unwrap().trim_end())
}

fn callback(verb: &str, descriptor: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"));
    command
        .args(["__mc-extfs", verb])
        .arg(descriptor)
        .env_remove("MC_TMPDIR");
    command
}

fn listing(descriptor: &Path) -> String {
    let output = callback("list", descriptor).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn mc_extfs_open_refuses_a_negative_qualification_before_starting_the_host() {
    let fixture = Fixture::new();
    let views = private(&fixture, "views");
    let descriptor = path(prepare(&views, &fixture.path(), &[]));
    let report = fixture.0.join("qualification.json");
    fs::write(
        &report,
        br#"{"schema":"arcforge.mc-host-qualification.v1","qualified":false}"#,
    )
    .unwrap();
    let host = fixture.0.join("host");
    fs::write(&host, b"#!/bin/sh\ntouch host-started\n").unwrap();
    fs::set_permissions(&host, fs::Permissions::from_mode(0o700)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .args(["mc", "open-view"])
        .arg(&descriptor)
        .arg("--mc")
        .arg(host)
        .arg("--qualification")
        .arg(report)
        .current_dir(&fixture.0)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("the report did not qualify this host"),
        "{:?}",
        output.stderr
    );
    assert!(!fixture.0.join("host-started").exists());
}

#[test]
fn mc_extfs_prepares_a_view_and_lists_parents_before_children() {
    let fixture = Fixture::new();
    let source = fixture.path();
    fs::write(&source, empty_entries_zip(&["parent/file.txt", "parent/"])).unwrap();
    let views = private(&fixture, "views");
    let descriptor = path(prepare(&views, &source, &[]));
    assert_eq!(path(prepare(&views, &source, &[])), descriptor);
    assert_eq!(fs::read_dir(views).unwrap().count(), 1);
    assert_eq!(
        listing(&descriptor),
        "dr-xr-xr-x 1 0 0 0 Jan  1  1980 parent\n-r--r--r-- 1 0 0 0 Jan  1  1980 parent/file.txt\n"
    );
}

#[test]
fn mc_extfs_rejects_the_whole_unrepresentable_view_before_publication() {
    let fixture = Fixture::new();
    let views = private(&fixture, "views");
    for names in [
        &["safe", "a", "a"][..],
        &["safe", "dir/", "dir/"],
        &["safe", "dir", "dir/child"],
        &["safe", "D/first", "d/second"],
        &["safe", "é", "e\u{301}"],
        &["safe", " leading"],
        &["safe", "a -> b"],
        &["safe", "line\nfeed"],
        &["safe", "carriage\rreturn"],
        &["safe", "bad//path"],
        &["safe", "folder/#enc:UTF-8/member.txt"],
        &["safe", "bad/../path"],
        &["safe", "bad\\/parent"],
    ] {
        fs::write(fixture.path(), empty_entries_zip(names)).unwrap();
        let rejected = prepare(&views, &fixture.path(), &[]);
        assert!(!rejected.status.success(), "{names:?}");
        assert!(rejected.stdout.is_empty(), "{names:?}");
        assert!(
            String::from_utf8_lossy(&rejected.stderr).contains("direct extraction"),
            "{names:?}: {:?}",
            rejected.stderr
        );
        assert_eq!(fs::read_dir(&views).unwrap().count(), 0, "{names:?}");
    }
}

#[test]
fn mc_extfs_holds_distinct_filename_decisions_for_the_same_archive() {
    let fixture = Fixture::new();
    let mut archive = empty_entries_zip(&["x-marker"]);
    for offset in 0..=archive.len() - 8 {
        if &archive[offset..offset + 8] == b"x-marker" {
            archive[offset] = 0x9b;
        }
    }
    fs::write(fixture.path(), archive).unwrap();
    let views = private(&fixture, "views");
    let provisional = prepare(&views, &fixture.path(), &[]);
    assert!(!provisional.status.success());
    assert_eq!(fs::read_dir(&views).unwrap().count(), 0);
    let pc = path(prepare(
        &views,
        &fixture.path(),
        &[
            "--filename-encoding",
            "cp437",
            "--filename-encoding-mode",
            "force",
        ],
    ));
    let dos = path(prepare(
        &views,
        &fixture.path(),
        &[
            "--filename-encoding",
            "cp850",
            "--filename-encoding-mode",
            "force",
        ],
    ));
    assert_ne!(pc, dos);
    assert!(listing(&pc).contains("¢-marker\n"));
    assert!(listing(&dos).contains("ø-marker\n"));
    assert!(listing(&pc).contains("¢-marker\n"));
}

#[test]
fn mc_extfs_copyout_selects_the_exact_unicode_member_and_keeps_source_unchanged() {
    let fixture = Fixture::new();
    let source = fs::read(fixture.path()).unwrap();
    let views = private(&fixture, "views");
    let temp = private(&fixture, "mc-temp");
    let descriptor = path(prepare(&views, &fixture.path(), &[]));
    let output = temp.join("extfsAX43QV");
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&output)
        .unwrap();
    let copy = callback("copyout", &descriptor)
        .args(["folder/Привет.txt"])
        .arg(&output)
        .env("MC_TMPDIR", &temp)
        .output()
        .unwrap();
    assert!(
        copy.status.success(),
        "{}",
        String::from_utf8_lossy(&copy.stderr)
    );
    assert!(copy.stdout.is_empty() && copy.stderr.is_empty());
    assert_eq!(fs::read(&output).unwrap(), "Привет из ZIP.\n".as_bytes());
    assert_eq!(fs::read(fixture.path()).unwrap(), source);
    assert_eq!(fs::read_dir(temp).unwrap().count(), 1);
}

#[test]
fn mc_extfs_refuses_tampering_and_source_replacement() {
    let fixture = Fixture::new();
    let views = private(&fixture, "views");
    let descriptor = path(prepare(&views, &fixture.path(), &[]));
    let original = fs::read(&descriptor).unwrap();
    let other = views.join("alias.afview");
    symlink(&descriptor, &other).unwrap();
    let linked = callback("list", &other).output().unwrap();
    assert!(!linked.status.success() && linked.stdout.is_empty());
    fs::set_permissions(&descriptor, fs::Permissions::from_mode(0o600)).unwrap();
    let mut changed = original;
    changed.push(b' ');
    fs::write(&descriptor, changed).unwrap();
    fs::set_permissions(&descriptor, fs::Permissions::from_mode(0o400)).unwrap();
    let tampered = callback("list", &descriptor).output().unwrap();
    assert!(!tampered.status.success() && tampered.stdout.is_empty());
    fs::remove_file(descriptor).unwrap();

    let descriptor = path(prepare(&views, &fixture.path(), &[]));
    let other_source = fixture.0.join("replacement.zip");
    fs::copy(fixture.path(), &other_source).unwrap();
    fs::rename(&other_source, fixture.path()).unwrap();
    let stale = callback("list", &descriptor).output().unwrap();
    assert!(!stale.status.success() && stale.stdout.is_empty());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("changed"));
}

#[test]
fn mc_extfs_rejects_mutation_and_unknown_verbs_before_opening_a_descriptor() {
    for verb in ["copyin", "rm", "mkdir", "rmdir", "run", "anything"] {
        let rejected = callback(verb, Path::new("/no-placeholder-or-source"))
            .output()
            .unwrap();
        assert!(!rejected.status.success() && rejected.stdout.is_empty());
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("read-only"));
    }
}

#[test]
fn mc_extfs_bounds_the_sanitized_temporary_suffix() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let views = private(&fixture, "views");
    let longest = "a".repeat(244);
    let stripped = format!("{longest}{}", "!".repeat(11));
    for name in [&longest, &stripped] {
        fs::write(&source, empty_entries_zip(&[name])).unwrap();
        let descriptor = path(prepare(&views, &source, &[]));
        assert!(listing(&descriptor).ends_with(&format!(" {name}\n")));
    }
    fs::write(&source, empty_entries_zip(&[&"b".repeat(245)])).unwrap();
    let rejected = prepare(&views, &source, &[]);
    assert!(!rejected.status.success() && rejected.stdout.is_empty());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("temporary filename"));
    assert_eq!(fs::read_dir(views).unwrap().count(), 2);
}

#[test]
fn mc_extfs_validates_paths_used_by_the_host_and_prints_them_verbatim() {
    let fixture = Fixture::new();
    for name in ["view\nfolder", "#enc:UTF-8"] {
        let directory = private(&fixture, name);
        let rejected = prepare(&directory, &fixture.path(), &[]);
        assert!(!rejected.status.success() && rejected.stdout.is_empty());
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("representable"));
        assert_eq!(fs::read_dir(directory).unwrap().count(), 0);
    }
    let directory = fs::canonicalize(private(&fixture, "views with space and \\ slash")).unwrap();
    let descriptor = path(prepare(&directory, &fixture.path(), &[]));
    assert_eq!(descriptor.parent(), Some(directory.as_path()));
    assert!(descriptor.is_file());
}

/// A view used to be refused past 100,000 paths or 32 MiB of names (#543).
/// The user entered the archive and waits for its listing, so the view has
/// no limit of its own.
#[test]
fn mc_extfs_lists_an_archive_of_more_than_100000_paths() {
    let fixture = Fixture::new();
    let source = fixture.0.join("many.zip");
    let count = 100_001;
    many_entries::write_many_entries(&source, count, 0).unwrap();
    let views = private(&fixture, "views");
    let descriptor = path(prepare(&views, &source, &[]));
    let text = listing(&descriptor);
    let folders = count.div_ceil(1000) as usize;
    assert_eq!(text.lines().count(), count as usize + folders);
    let last = many_entries::many_entries_name(count - 1);
    assert!(
        text.lines().any(|line| line.ends_with(&format!(" {last}"))),
        "{last}"
    );
}

fn prune(directory: &Path, all: bool) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"));
    command.args(["mc", "prune-views"]).arg(directory);
    if all {
        command.arg("--all");
    }
    command.output().unwrap()
}

#[test]
fn mc_extfs_prune_removes_views_of_changed_or_missing_archives_only() {
    let fixture = Fixture::new();
    let views = private(&fixture, "views");
    let kept_source = fixture.path();
    let changed_source = fixture.0.join("changed.zip");
    let missing_source = fixture.0.join("missing.zip");
    fs::copy(&kept_source, &changed_source).unwrap();
    fs::copy(&kept_source, &missing_source).unwrap();
    let kept = path(prepare(&views, &kept_source, &[]));
    let changed = path(prepare(&views, &changed_source, &[]));
    let missing = path(prepare(&views, &missing_source, &[]));
    let replacement = fixture.0.join("replacement.zip");
    fs::copy(&kept_source, &replacement).unwrap();
    fs::rename(&replacement, &changed_source).unwrap();
    fs::remove_file(&missing_source).unwrap();
    // Neither a file of another name nor a damaged view is ArcForge's to
    // remove.
    let notes = views.join("notes.txt");
    fs::write(&notes, b"the user's file").unwrap();
    let damaged = views.join(format!("arcforge-v1-{}.afview", "0".repeat(64)));
    fs::write(&damaged, b"{}").unwrap();

    let pruned = prune(&views, false);
    assert!(pruned.status.success(), "{pruned:?}");
    assert_eq!(
        String::from_utf8_lossy(&pruned.stdout),
        "Removed 2 and kept 2 prepared views.\n"
    );
    assert!(!changed.exists() && !missing.exists());
    assert!(listing(&kept).contains("hello.txt"));
    assert_eq!(fs::read(&notes).unwrap(), b"the user's file");
    assert_eq!(fs::read(&damaged).unwrap(), b"{}");

    let all = prune(&views, true);
    assert!(all.status.success(), "{all:?}");
    assert_eq!(
        String::from_utf8_lossy(&all.stdout),
        "Removed 1 and kept 1 prepared views.\n"
    );
    assert!(!kept.exists() && notes.exists() && damaged.exists());
    assert_eq!(
        fs::read(&kept_source).unwrap(),
        fs::read(&changed_source).unwrap()
    );
}

#[test]
fn mc_extfs_prune_refuses_a_shared_directory_and_unknown_options() {
    let fixture = Fixture::new();
    let views = private(&fixture, "views");
    let view = path(prepare(&views, &fixture.path(), &[]));
    fs::remove_file(fixture.path()).unwrap();
    fs::set_permissions(&views, fs::Permissions::from_mode(0o755)).unwrap();
    let refused = prune(&views, true);
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert!(view.exists());
    let usage = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .args(["mc", "prune-views"])
        .arg(&views)
        .arg("--older")
        .output()
        .unwrap();
    assert_eq!(usage.status.code(), Some(2), "{usage:?}");
    assert!(view.exists());
}

#[test]
fn mc_extfs_reads_an_archive_by_its_content_without_an_extension() {
    let fixture = Fixture::new();
    let views = private(&fixture, "views");
    // Midnight Commander names the local copies it makes like this.
    let localized = fixture.0.join("mc-localized-x7Q2");
    fs::rename(fixture.path(), &localized).unwrap();
    let view = path(prepare(&views, &localized, &[]));
    assert!(listing(&view).contains("hello.txt"));
}

#[test]
fn mc_extfs_refuses_a_copy_of_a_view_made_by_midnight_commander() {
    let fixture = Fixture::new();
    let views = private(&fixture, "views");
    let view = path(prepare(&views, &fixture.path(), &[]));
    // Entering a view on a remote panel makes Midnight Commander copy it
    // to a temporary file of its own name.
    let temporary = private(&fixture, "mc-tmp");
    let copy = temporary.join("arcforge-v1-view.afview");
    fs::copy(&view, &copy).unwrap();
    fs::set_permissions(&copy, fs::Permissions::from_mode(0o400)).unwrap();
    let refused = callback("list", &copy).output().unwrap();
    assert!(!refused.status.success() && refused.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("original private descriptor"),
        "{refused:?}"
    );
}

#[test]
fn mc_extfs_refuses_split_and_encrypted_archives_before_writing_a_view() {
    let fixture = Fixture::new();
    let views = private(&fixture, "views");
    super::layouts::split_zip_sets(&fixture);
    let split = prepare(&views, &fixture.0.join("Tide.zip"), &[]);
    assert!(!split.status.success() && split.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&split.stderr).contains("split archive"),
        "{split:?}"
    );

    for name in ["7zip-zipcrypto.zip", "7zip-aes256.zip"] {
        let encrypted = super::zip_passwords::archive(&fixture, name);
        // No terminal and no input: a prompt would fail or wait here.
        let refused = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
            .args(["mc", "prepare-view"])
            .arg(&views)
            .arg(&encrypted)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(!refused.status.success() && refused.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&refused.stderr).contains("encrypted"),
            "{refused:?}"
        );
    }
    assert_eq!(fs::read_dir(&views).unwrap().count(), 0);
}
