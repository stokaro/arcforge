use std::process::{Command, Output};

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(args)
        .output()
        .expect("launch the built CLI")
}

#[cfg(target_os = "linux")]
#[test]
fn the_folder_command_explains_unavailable_packages_before_accessing_any_path() {
    for (name, variables) in [
        ("Flatpak", &[("FLATPAK_ID", "org.stokaro.arcforge")][..]),
        (
            "Snap",
            &[("SNAP", "/snap/arcforge/12"), ("SNAP_NAME", "arcforge")][..],
        ),
    ] {
        for args in [
            &["missing.zip"][..],
            &["--list"][..],
            &["--unmount", "/not-a-mount"][..],
        ] {
            let output = Command::new(env!("CARGO_BIN_EXE_afc"))
                .args(["mount", "--json"])
                .args(args)
                .env_remove("XDG_RUNTIME_DIR")
                .env_remove("FLATPAK_ID")
                .env_remove("SNAP")
                .env_remove("SNAP_NAME")
                .envs(variables.iter().copied())
                .output()
                .unwrap();
            assert!(!output.status.success());
            assert!(output.stdout.is_empty());
            let record: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
            assert_eq!(record["data"]["error"]["kind"], "unsupported");
            let detail = record["data"]["error"]["detail"].as_str().unwrap();
            if name == "Flatpak" {
                assert!(detail.contains("host helper"), "{record}");
                for alternative in ["AppImage", "DEB", "RPM"] {
                    assert!(detail.contains(alternative), "{record}");
                }
            }
            assert!(
                detail.contains(name) && detail.contains("unavailable"),
                "{record}"
            );
        }
    }
}

#[test]
fn version_does_not_require_a_display() {
    let output = Command::new(env!("CARGO_BIN_EXE_afc"))
        .arg("--version")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("launch CLI without display");
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains(env!("CARGO_PKG_VERSION")));
    assert!(output.stderr.is_empty());
}

#[test]
fn doctor_reports_supported_archive_operations() {
    let output = cli(&["doctor", "--json"]);
    assert!(output.status.success());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("valid JSON");
    assert_eq!(report["kind"], "doctor");
    assert_eq!(report["data"]["providers"][0]["write"], true);
    assert_eq!(report["data"]["providers"][0]["encrypted_content"], true);
    assert_eq!(report["data"]["ready_for_archive_operations"], true);
    assert_eq!(report["data"]["archive_provider_count"], 26);
    assert_eq!(
        report["data"]["providers"][0]["operations"],
        serde_json::json!([
            "list",
            "info",
            "preview",
            "reinterpret_names",
            "convert_filenames",
            "create",
            "extract",
            "delete",
            "rename",
            "copy_entries",
            "new_folder",
            "edit_comment",
            "change_password",
            "test",
            "add_files",
            "hash"
        ])
    );
    assert_eq!(
        report["data"]["providers"][0]["extraction_compression"],
        serde_json::json!([
            "stored",
            "deflate",
            "deflate64",
            "bzip2",
            "lzma",
            "zstd",
            "xz",
            "ppmd"
        ])
    );
    assert_eq!(
        report["data"]["supported_archive_formats"],
        serde_json::json!([
            "zip",
            "zip64",
            "gzip",
            "zlib",
            "bzip2",
            "xz",
            "lzma-alone",
            "zstd",
            "brotli",
            "lzip",
            "lz4",
            "lzop",
            "compress",
            "szdd",
            "deflate-raw",
            "lzma2-raw",
            "rar",
            "7z",
            "tar-ustar",
            "tar-pax",
            "tar-gnu",
            "ar",
            "cpio",
            "aar",
            "xar",
            "deb",
            "rpm",
            "pkg",
            "nsis",
            "inno",
            "cab",
            "wim",
            "ole-cfb",
            "msi",
            "pe",
            "object-files",
            "ihex",
            "uefi",
            "quake-pak",
            "pdf",
            "eml",
            "mht",
            "mbox",
            "tnef",
            "tbb",
            "binhex",
            "macbinary",
            "applesingle",
            "appledouble",
            "stuffit",
            "mbr",
            "gpt",
            "apm",
            "raw-disk",
            "fat",
            "exfat",
            "ntfs",
            "ext2",
            "ext3",
            "ext4",
            "xfs",
            "btrfs",
            "btrfs-subvolumes",
            "hfs",
            "hfsplus",
            "hfsx",
            "apfs",
            "apfs-snapshots",
            "lvm",
            "dmg",
            "cramfs",
            "squashfs",
            "iso9660",
            "udf",
            "el-torito",
            "disc-sessions",
            "cue",
            "nrg",
            "mds",
            "isz",
            "cd-sectors",
            "vdi",
            "vhd",
            "vhdx",
            "vmdk",
            "qcow",
            "qcow2",
            "lha",
            "arj",
            "chm",
            "installshield-cab",
            "installshield-z",
            "installshield-setup",
            "install4j",
            "wise",
            "createinstall",
            "vpk",
            "bsp",
            "freespace-vp",
            "homeworld-big",
            "relic-sga",
            "zanzarah",
            "egosoft-cat",
            "egosoft-pck",
            "godot-pck",
            "renpy",
            "rpg-maker",
            "mpq",
            "unity",
            "asar",
            "pst",
            "pst-ansi",
            "ost",
            "ost-2013",
            "arc",
            "ace"
        ])
    );
}

#[test]
fn doctor_reports_zip_and_zip64_operations() {
    let output = cli(&["doctor", "--json"]);
    assert!(output.status.success());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("valid JSON");
    let variants = report["data"]["providers"][0]["variants"]
        .as_array()
        .expect("per-format capabilities");
    assert_eq!(variants[0]["id"], "zip");
    assert_eq!(variants[1]["id"], "zip64");
    for variant in variants {
        assert_eq!(variant["write_encryption"], serde_json::json!(["aes-256"]));
        // Split ZIPs are read (#491).
        assert_eq!(variant["multi_disk"], true);
        let policies = variant["metadata_policies"].as_array().unwrap();
        assert_eq!(
            policies
                .iter()
                .map(|policy| policy["operation"].as_str().unwrap())
                .collect::<Vec<_>>(),
            [
                "create",
                "update",
                "rewrite",
                "convert_filenames",
                "extract",
                "extract_with_metadata"
            ]
        );
        assert!(
            policies
                .iter()
                .all(|policy| policy["platform"] == std::env::consts::OS)
        );
        let restore = policies[5]["groups"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|group| group["rules"].as_array().unwrap())
            .find(|rule| rule["field"] == "permissions")
            .unwrap();
        assert_eq!(
            restore["action"],
            if cfg!(unix) {
                "transform"
            } else {
                "unsupported"
            }
        );
        for operation in [
            "list",
            "info",
            "preview",
            "extract",
            "create",
            "reinterpret_names",
            "test",
            "hash",
            "delete",
            "rename",
            "new_folder",
            "edit_comment",
            "change_password",
            "add_files",
            "copy_entries",
            "save_copy",
            "convert_filenames",
            "replace_archive",
        ] {
            assert!(
                variant["operations"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|value| value == operation)
            );
        }
    }
}

#[test]
fn discovery_reports_the_options_of_extract() {
    let output = cli(&["commands", "--json"]);
    assert!(output.status.success());
    let catalog: serde_json::Value = serde_json::from_slice(&output.stdout).expect("valid JSON");
    let extract = catalog["data"]["commands"]
        .as_array()
        .expect("command array")
        .iter()
        .find(|command| command["path"] == "extract")
        .expect("extract listed");
    let output = extract["options"]
        .as_array()
        .unwrap()
        .iter()
        .find(|option| option["name"] == "--output")
        .expect("--output listed");
    assert_eq!(output["short"], "-o");
    assert_eq!(output["value"], "dir");
    let existing = extract["options"]
        .as_array()
        .unwrap()
        .iter()
        .find(|option| option["name"] == "--if-exists")
        .expect("--if-exists listed");
    assert_eq!(
        existing["values"],
        serde_json::json!(["stop", "skip", "replace", "keep-both", "keep-newer"])
    );
}

/// A folder of its own, removed at the end.
struct Folder(std::path::PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("arcforge-cli-{name}-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("a.txt"), "text").unwrap();
        Self(folder)
    }

    /// Run a command in it that succeeds; what it wrote to both streams.
    fn run(&self, line: &str, code: i32) -> (String, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(line.split(' '))
            .current_dir(&self.0)
            .output()
            .unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        let (stdout, stderr) = (text(output.stdout), text(output.stderr));
        assert_eq!(output.status.code(), Some(code), "{line}: {stdout}{stderr}");
        (stdout, stderr)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `--quiet` takes away the confirmation of a save and nothing that was asked
/// for or went wrong. A document for a script is the same with it.
#[test]
fn quiet_leaves_out_only_confirmations() {
    let folder = Folder::new("quiet");
    let nothing = (String::new(), String::new());
    assert_eq!(folder.run("create a.zip a.txt --quiet", 0), nothing);
    assert_eq!(folder.run("-q mkdir a.zip new --in-place", 0), nothing);
    assert_eq!(folder.run("extract a.zip -o out -q", 0), nothing);
    assert_eq!(folder.run("split a.zip --part-size 100 -q", 0), nothing);
    assert_eq!(
        folder.run("list a.zip -q", 0).0.lines().count(),
        folder.run("list a.zip", 0).0.lines().count()
    );
    let (preview, _) = folder.run("extract a.zip -o other --dry-run -q", 0);
    assert!(preview.contains("New files and folders: 2"), "{preview}");
    let (_, error) = folder.run("create a.zip a.txt -q", 4);
    assert!(error.starts_with("error: "), "{error}");
    let (document, _) = folder.run("create b.zip a.txt -q --json", 0);
    assert!(document.contains("\"kind\": \"create\""), "{document}");
    // An action that failed is not a confirmation. The program is this one,
    // which needs an archive after `list`.
    let program = env!("CARGO_BIN_EXE_afc");
    if !program.contains(' ') {
        let (report, error) = folder.run(
            &format!("create c.zip a.txt -q --after-run {program} --after-run-argument list"),
            19,
        );
        assert!(
            report.starts_with("After the archive work:\n  Not done: "),
            "{report}"
        );
        assert!(error.starts_with("error: "), "{error}");
    }
    let (_, error) = folder.run("list a.zip -q -v", 2);
    assert!(
        error.contains("'--quiet' cannot be combined with '--verbose'"),
        "{error}"
    );
}

#[test]
fn verbose_says_how_the_archive_was_opened() {
    let folder = Folder::new("verbose");
    let (_, notes) = folder.run("create a.zip a.txt -v", 0);
    assert!(
        notes.contains("note: The name says the format: ZIP.\n"),
        "{notes}"
    );
    let (listing, notes) = folder.run("list a.zip --verbose", 0);
    assert!(!listing.contains("note: "), "{listing}");
    assert!(notes.contains(" as ZIP with zip-rs.\n"), "{notes}");
    assert!(notes.contains("note: Finished in "), "{notes}");
    let (_, notes) = folder.run("list a.zip --verbose --json", 0);
    for line in notes.lines() {
        let note: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(note["kind"], "note");
    }
    assert_eq!(folder.run("list a.zip", 0).1, "");
}

/// A file or a pipe gets plain text unless color is asked for, and a document
/// never has color.
#[test]
fn color_is_for_a_terminal_unless_asked_for() {
    let folder = Folder::new("color");
    for line in ["--help", "create -h", "list -h --no-progress"] {
        let plain = folder.run(line, 0).0;
        assert!(!plain.contains('\u{1b}'), "{line}");
        let colored = folder.run(&format!("{line} --color always"), 0).0;
        assert!(colored.contains("\u{1b}[1mUsage\u{1b}[0m"), "{line}");
        assert_eq!(folder.run(&format!("{line} --color=never"), 0).0, plain);
    }
    let (_, error) = folder.run("lst a.zip --color always", 2);
    assert!(error.starts_with("\u{1b}[1;31merror:\u{1b}[0m "), "{error}");
    let (_, error) = folder.run("list no.zip --color always --json", 4);
    assert!(!error.contains('\u{1b}'), "{error}");
    let (_, error) = folder.run("list a.zip --color sometimes", 2);
    assert!(
        error.contains("'--color' takes auto, always or never, not 'sometimes'"),
        "{error}"
    );
}

#[test]
fn convert_requires_a_new_destination() {
    for arguments in [
        ["convert", "does-not-exist.zip", "--json"],
        ["convert", "--json", "does-not-exist.zip"],
    ] {
        let output = cli(&arguments);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["kind"], "error");
        assert_eq!(error["data"]["exit_code"], 2);
        assert!(
            error["data"]["error"]["message"]
                .as_str()
                .unwrap()
                .contains("--output")
        );
    }
    let literal = cli(&["convert", "--", "--json"]);
    assert_eq!(literal.status.code(), Some(2));
    assert!(literal.stdout.is_empty());
    assert!(String::from_utf8_lossy(&literal.stderr).starts_with("error:"));
}

#[test]
fn invalid_usage_and_unknown_commands_have_distinct_failure_code() {
    for args in [
        vec!["unknown"],
        vec!["doctor", "--pretend"],
        vec!["version", "extra"],
        vec!["help", "extra"],
    ] {
        let output = cli(&args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
}

#[cfg(unix)]
#[test]
fn command_failure_survives_a_closed_stderr_reader() {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::process::Stdio;

    for (args, expected_code) in [
        (vec!["unknown"], 2),
        (vec!["list", "does-not-exist.zip"], 4),
    ] {
        // Give stderr a real OS stream whose consumer has already closed. The
        // child receives EPIPE when reporting its error, without a timing race.
        let (reader, writer) = UnixStream::pair().expect("create stderr stream");
        drop(reader);
        let writer: OwnedFd = writer.into();
        let output = Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(args)
            .stderr(Stdio::from(writer))
            .output()
            .expect("launch CLI with a closed stderr consumer");
        assert_eq!(output.status.code(), Some(expected_code));
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn formats_doctor_and_commands_share_the_support_records() {
    let output = cli(&["formats", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let formats: serde_json::Value = serde_json::from_slice(&output.stdout).expect("valid JSON");
    assert_eq!(formats["kind"], "formats");
    let data = &formats["data"];
    assert_eq!(data["schema"], "arcforge.format-support");
    let records = data["formats"].as_array().unwrap();
    let zip64 = records
        .iter()
        .find(|record| record["id"] == "zip64")
        .unwrap();
    let rewrite = zip64["operations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|operation| operation["operation"] == "rewrite")
        .unwrap();
    assert_eq!(rewrite["status"], "partial");
    let gzip = records
        .iter()
        .find(|record| record["id"] == "gzip")
        .unwrap();
    assert_eq!(gzip["summary"], "partial");
    assert_eq!(gzip["provider"], "stream-rs");

    for format in ["deflate-raw", "lzma2-raw"] {
        let raw = records.iter().find(|r| r["id"] == format).unwrap();
        assert_eq!(raw["provider"], "stream-rs");
        assert!(raw.get("extensions").is_none());
        let operations = raw["operations"].as_array().unwrap();
        for (operation, expected) in [("detect", "unsupported"), ("read_stream", "partial")] {
            let item = operations
                .iter()
                .find(|op| op["operation"] == operation)
                .unwrap();
            assert_eq!(item["status"], expected, "{format} {operation}");
        }
    }

    let doctor: serde_json::Value =
        serde_json::from_slice(&cli(&["doctor", "--json"]).stdout).expect("valid JSON");
    let support = &doctor["data"]["format_support"];
    assert_eq!(support["records"], records.len());
    assert_eq!(
        support["offered"],
        serde_json::json!([
            "zip",
            "zip64",
            "zip-recovered",
            "7z",
            "tar-ustar",
            "tar-pax",
            "tar-gnu",
            "gzip",
            "zlib",
            "bzip2",
            "xz",
            "lzma-alone",
            "zstd",
            "brotli",
            "lzip",
            "lz4",
            "lzop",
            "compress",
            "szdd",
            "deflate-raw",
            "lzma2-raw",
            "rar",
            "ar",
            "cpio",
            "aar",
            "xar",
            "deb",
            "rpm",
            "pkg",
            "cab",
            "wim",
            "lha",
            "arj",
            "chm",
            "pe",
            "object-files",
            "msi",
            "nsis",
            "inno",
            "installshield-cab",
            "installshield-z",
            "installshield-setup",
            "wise",
            "createinstall",
            "install4j",
            "iso9660",
            "udf",
            "cue",
            "nrg",
            "mds",
            "isz",
            "cd-sectors",
            "mbr",
            "gpt",
            "apm",
            "el-torito",
            "disc-sessions",
            "raw-disk",
            "vdi",
            "vhd",
            "vhdx",
            "vmdk",
            "qcow",
            "qcow2",
            "dmg",
            "fat",
            "ntfs",
            "ext2",
            "ext3",
            "ext4",
            "xfs",
            "btrfs",
            "btrfs-subvolumes",
            "hfs",
            "hfsplus",
            "hfsx",
            "apfs",
            "apfs-snapshots",
            "lvm",
            "cramfs",
            "squashfs",
            "exfat",
            "ihex",
            "uefi",
            "ole-cfb",
            "eml",
            "mht",
            "mbox",
            "pst",
            "pst-ansi",
            "ost",
            "ost-2013",
            "tbb",
            "tnef",
            "pdf",
            "egosoft-cat",
            "egosoft-pck",
            "freespace-vp",
            "homeworld-big",
            "relic-sga",
            "vpk",
            "quake-pak",
            "bsp",
            "mpq",
            "renpy",
            "rpg-maker",
            "godot-pck",
            "unity",
            "zanzarah",
            "asar",
            "binhex",
            "macbinary",
            "applesingle",
            "appledouble",
            "stuffit",
            "ace",
            "arc"
        ])
    );
    assert_eq!(
        support["providers"][0]["availability"]["state"],
        "available"
    );

    let commands: serde_json::Value =
        serde_json::from_slice(&cli(&["commands", "--json"]).stdout).expect("valid JSON");
    assert!(
        commands["data"]["commands"]
            .as_array()
            .unwrap()
            .iter()
            .any(|command| command["path"] == "formats")
    );

    let markdown = cli(&["formats", "--markdown"]);
    assert!(markdown.status.success());
    let page = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/formats.md"
    ))
    .unwrap()
    .replace("\r\n", "\n");
    assert_eq!(String::from_utf8(markdown.stdout).unwrap(), page);

    let text = String::from_utf8(cli(&["formats"]).stdout).unwrap();
    assert!(text.contains("zip64"), "{text}");
    assert!(text.contains("rewrite (partial)"), "{text}");
    assert_eq!(cli(&["formats", "--csv"]).status.code(), Some(2));
}

/// ArcForge never replaces another afc, so the report says which one a
/// shell runs, and the path of this one.
#[cfg(unix)]
#[test]
fn doctor_names_another_afc_that_comes_first_on_path() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = std::env::temp_dir().join(format!("afc-doctor-{}", std::process::id()));
    let other = root.join("other");
    std::fs::create_dir_all(&other).expect("create the folder");
    let theirs = other.join("afc");
    std::fs::write(&theirs, "#!/bin/sh\n").expect("write another afc");
    std::fs::set_permissions(&theirs, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let ours = std::path::Path::new(env!("CARGO_BIN_EXE_afc"));
    let path = std::env::join_paths([other.as_path(), ours.parent().expect("a folder")])
        .expect("join PATH");

    let text = Command::new(ours)
        .arg("doctor")
        .env("PATH", &path)
        .output()
        .expect("run doctor");
    let json = Command::new(ours)
        .args(["doctor", "--json"])
        .env("PATH", &path)
        .output()
        .expect("run doctor");
    std::fs::remove_dir_all(&root).expect("remove the folder");

    assert!(text.status.success());
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(
        text.contains(&format!(
            "Another afc comes first on PATH: {}",
            theirs.display()
        )),
        "{text}"
    );
    assert!(text.contains("This program: "), "{text}");
    let report: serde_json::Value = serde_json::from_slice(&json.stdout).expect("valid JSON");
    assert_eq!(report["schema_version"], 2);
    assert_eq!(report["data"]["program"]["runs_this"], false);
    assert_eq!(
        report["data"]["program"]["on_path"][0],
        theirs.to_string_lossy().as_ref()
    );
}

/// ArcForge has no pipes, and nobody means a file that is called so.
#[test]
fn a_dash_is_refused_as_an_archive_and_as_a_target() {
    for args in [
        &["list", "-"][..],
        &["extract", "-", "-o", "out"],
        &["extract", "missing.zip", "-o", "-"],
        &["extract", "missing.zip", "--into", "-"],
        &["create", "-", "input"],
        &["create", "new.zip", "-"],
        &["convert", "missing.zip", "-o", "-"],
        &["test", "-"],
    ] {
        let output = cli(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains("afc reads and writes files, not pipes"),
            "{args:?}: {error}"
        );
    }
    // A file with that name can still be given.
    let output = cli(&["list", "./-"]);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!error.contains("pipes"), "{error}");
}
