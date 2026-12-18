use std::process::{Command, Output};

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .args(args)
        .output()
        .expect("launch the built CLI")
}

#[test]
fn version_does_not_require_a_display() {
    let output = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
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
    assert_eq!(report["data"]["archive_provider_count"], 14);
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
            "compress",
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
            "eml",
            "mht",
            "mbox",
            "tnef",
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
            "hfs",
            "hfsplus",
            "hfsx",
            "apfs",
            "dmg",
            "cramfs",
            "squashfs",
            "iso9660",
            "udf",
            "cue",
            "nrg",
            "mds",
            "isz",
            "vdi",
            "vhd",
            "vhdx",
            "vmdk",
            "qcow",
            "qcow2",
            "lha"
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
fn discovery_reports_extraction_as_implemented() {
    let output = cli(&["commands", "--json"]);
    assert!(output.status.success());
    let catalog: serde_json::Value = serde_json::from_slice(&output.stdout).expect("valid JSON");
    let extract = catalog["data"]
        .as_array()
        .expect("command array")
        .iter()
        .find(|command| command["name"] == "extract")
        .expect("extract listed");
    assert_eq!(extract["availability"], "implemented");
}

#[test]
fn convert_requires_a_new_destination_and_explicit_format() {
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
    assert!(String::from_utf8_lossy(&literal.stderr).starts_with("arcforge-cli:"));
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
        let output = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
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
            "compress",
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
            "pe",
            "object-files",
            "msi",
            "nsis",
            "inno",
            "iso9660",
            "udf",
            "cue",
            "nrg",
            "mds",
            "isz",
            "mbr",
            "gpt",
            "apm",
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
            "hfs",
            "hfsplus",
            "hfsx",
            "apfs",
            "cramfs",
            "squashfs",
            "exfat",
            "ihex",
            "uefi",
            "ole-cfb",
            "eml",
            "mht",
            "mbox",
            "tnef"
        ])
    );
    assert_eq!(
        support["providers"][0]["availability"]["state"],
        "available"
    );

    let commands: serde_json::Value =
        serde_json::from_slice(&cli(&["commands", "--json"]).stdout).expect("valid JSON");
    assert!(
        commands["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|command| command["name"] == "formats" && command["availability"] == "implemented")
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
