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
    assert_eq!(report["data"]["providers"][0]["encrypted_content"], false);
    assert_eq!(report["data"]["ready_for_archive_operations"], true);
    assert_eq!(report["data"]["archive_provider_count"], 1);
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
            "test",
            "add_files",
            "hash"
        ])
    );
    assert_eq!(
        report["data"]["providers"][0]["extraction_compression"],
        serde_json::json!(["stored", "deflate"])
    );
    assert_eq!(
        report["data"]["supported_archive_formats"],
        serde_json::json!(["zip", "zip64"])
    );
}

#[test]
fn doctor_distinguishes_zip_and_zip64_operations() {
    let output = cli(&["doctor", "--json"]);
    assert!(output.status.success());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("valid JSON");
    let variants = report["data"]["providers"][0]["variants"]
        .as_array()
        .expect("per-format capabilities");
    assert_eq!(variants[0]["id"], "zip");
    assert_eq!(variants[1]["id"], "zip64");
    for operation in [
        "list",
        "info",
        "preview",
        "extract",
        "create",
        "reinterpret_names",
        "test",
        "hash",
    ] {
        assert!(variants.iter().all(|format| {
            format["operations"]
                .as_array()
                .unwrap()
                .iter()
                .any(|value| value == operation)
        }));
    }
    for operation in [
        "delete",
        "rename",
        "new_folder",
        "edit_comment",
        "save_copy",
        "convert_filenames",
    ] {
        assert!(
            variants[0]["operations"]
                .as_array()
                .unwrap()
                .iter()
                .any(|value| value == operation)
        );
        assert!(
            !variants[1]["operations"]
                .as_array()
                .unwrap()
                .iter()
                .any(|value| value == operation)
        );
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
fn planned_operation_fails_without_success_output() {
    let output = cli(&["convert", "does-not-exist.zip"]);
    assert_eq!(output.status.code(), Some(3));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("not implemented"));
}

#[test]
fn planned_operation_returns_a_machine_error_when_requested() {
    for arguments in [
        ["convert", "does-not-exist.zip", "--json"],
        ["convert", "--json", "does-not-exist.zip"],
    ] {
        let output = cli(&arguments);
        assert_eq!(output.status.code(), Some(3));
        assert!(output.stdout.is_empty());
        let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["kind"], "error");
        assert_eq!(error["data"]["exit_code"], 3);
        assert_eq!(error["data"]["error"]["kind"], "not_implemented");
        assert_eq!(error["data"]["error"]["command"], "convert");
        assert!(
            error["data"]["error"]["message"]
                .as_str()
                .unwrap()
                .contains("not implemented")
        );
    }

    let literal = cli(&["convert", "--", "--json"]);
    assert_eq!(literal.status.code(), Some(3));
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
        (vec!["convert", "does-not-exist.zip"], 3),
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
