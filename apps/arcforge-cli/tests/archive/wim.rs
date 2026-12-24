//! Windows images: a new one in each compression, and edits of one image of
//! two. wimlib-imagex made the fixture.

use super::*;

fn create(fixture: &Fixture, name: &str, options: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["create", "--json"])
        .args(options)
        .arg("--")
        .arg(fixture.0.join(name))
        .arg(fixture.0.join("Notes"))
        .env("PATH", "")
        .output()
        .unwrap()
}

fn notes(fixture: &Fixture) -> Vec<u8> {
    let text = b"A line of the notes.\r\n".repeat(4_000);
    let folder = fixture.0.join("Notes");
    fs::create_dir_all(folder.join("Empty")).unwrap();
    fs::write(folder.join("First.txt"), &text).unwrap();
    fs::write(folder.join("Second.txt"), &text).unwrap();
    text
}

/// The fixture `two-images.wim`, unpacked by the CLI's own gzip reader.
fn two_images(fixture: &Fixture) -> PathBuf {
    let packed = fixture.0.join("two-images.wim.gz");
    fs::write(
        &packed,
        include_bytes!("../../../../tests/fixtures/wim/two-images.wim.gz"),
    )
    .unwrap();
    let folder = fixture.0.join("unpacked");
    success(extract(&packed, &folder, &[]));
    folder.join("two-images.wim")
}

/// The ID of the entry at `path`, as text.
pub(super) fn entry_id(archive: &Path, path: &str) -> String {
    let listing = success(cli("list", archive, &["--json", "--container"]));
    listing["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["path"].as_str().unwrap().trim_end_matches('/') == path)
        .unwrap_or_else(|| panic!("no {path}"))["id"]["id"]
        .as_u64()
        .unwrap()
        .to_string()
}

#[test]
fn create_writes_an_image_in_each_compression() {
    let fixture = Fixture::new();
    let text = notes(&fixture);
    for (name, options, compression) in [
        ("default.wim", &["--format", "wim"][..], "lzx"),
        (
            "fast.wim",
            &["--format", "wim", "--compression", "xpress"],
            "xpress",
        ),
        (
            "plain.wim",
            &["--format", "wim", "--compression", "stored"],
            "stored",
        ),
    ] {
        let created = success(create(&fixture, name, options));
        assert_eq!(created["data"]["report"]["format"], "wim");
        assert_eq!(created["data"]["report"]["files"], 2);
        let path = fixture.0.join(name);
        let listing = success(cli("list", &path, &["--json", "--container"]));
        assert_eq!(listing["data"]["scope"]["format"], "wim");
        let first = listing["data"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["path"] == "Notes/First.txt")
            .unwrap()
            .clone();
        assert_eq!(first["codec"], compression, "{first}");
        let checked = success(cli("test", &path, &["--json"]));
        assert_eq!(checked["data"]["report"]["outcome"], "verified");
        let output = fixture.0.join(format!("{name}-out"));
        success(extract(&path, &output, &[]));
        assert_eq!(fs::read(output.join("Notes/Second.txt")).unwrap(), text);
        assert!(output.join("Notes/Empty").is_dir());
    }
}

#[test]
fn create_refuses_options_of_other_formats() {
    let fixture = Fixture::new();
    notes(&fixture);
    for (name, options) in [
        ("refused.wim", &["--level", "9"][..]),
        ("refused.wim", &["--compression", "deflate"]),
        ("refused.wim", &["--size", "auto"]),
        ("refused.wim", &["--solid"]),
        ("refused.zip", &["--compression", "lzx"]),
        ("refused.zip", &["--compression", "xpress"]),
        ("refused.7z", &["--compression", "lzx"]),
    ] {
        let output = create(&fixture, name, options);
        assert_eq!(output.status.code(), Some(2), "{name} {options:?}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        let option = options.iter().rfind(|word| word.starts_with("--")).unwrap();
        assert_eq!(error["data"]["error"]["argument"], *option, "{error}");
        assert!(!fixture.0.join(name).exists(), "{name} {options:?}");
    }
}

#[test]
fn edits_change_one_image_and_keep_the_other() {
    let fixture = Fixture::new();
    notes(&fixture);
    let source = two_images(&fixture);
    let before = fs::read(&source).unwrap();
    let images: Vec<String> =
        success(cli("list", &source, &["--json", "--container"]))["data"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["path"].as_str().unwrap().trim_end_matches('/'))
            .filter(|path| !path.contains('/'))
            .map(str::to_owned)
            .collect();
    let [first, second] = &images[..] else {
        panic!("{images:?}")
    };
    let second_tree = |archive: &Path| -> Vec<Value> {
        success(cli("hash", archive, &["--json"]))["data"]["report"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["name"].as_str().unwrap().starts_with(second.as_str()))
            .map(|entry| json!([entry["name"], entry["sha256"]]))
            .collect()
    };
    let wanted = second_tree(&source);
    assert!(!wanted.is_empty());

    let renamed = fixture.0.join("renamed.wim");
    let id = entry_id(&source, &format!("{first}/long.txt"));
    success(
        Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(["rename", "--json", "--entry", &id, "--name", "Long.txt"])
            .arg("--output")
            .arg(&renamed)
            .arg("--")
            .arg(&source)
            .output()
            .unwrap(),
    );
    let deleted = fixture.0.join("deleted.wim");
    let id = entry_id(&renamed, &format!("{first}/noise.bin"));
    success(
        Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(["delete", "--json", "--entry", &id, "--output"])
            .arg(&deleted)
            .arg("--")
            .arg(&renamed)
            .output()
            .unwrap(),
    );
    success(
        Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(["update", "--json", "--in-place", "--to", first, "--"])
            .arg(&deleted)
            .arg(fixture.0.join("Notes"))
            .output()
            .unwrap(),
    );
    assert_eq!(fs::read(&source).unwrap(), before);
    entry_id(&deleted, &format!("{first}/Long.txt"));
    entry_id(&deleted, &format!("{first}/Notes/Second.txt"));
    assert_eq!(second_tree(&deleted), wanted);
    let checked = success(cli("test", &deleted, &["--json"]));
    assert_eq!(checked["data"]["report"]["outcome"], "verified");

    // The folder of an image is no folder of the disk.
    let id = entry_id(&source, second);
    let refused = fixture.0.join("refused.wim");
    let output = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["delete", "--json", "--entry", &id, "--output"])
        .arg(&refused)
        .arg("--")
        .arg(&source)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!refused.exists());
}

/// The system refuses to write past a size that the new file does not fit in.
#[cfg(unix)]
#[test]
fn a_write_error_leaves_the_source_and_no_partial_file() {
    let fixture = Fixture::new();
    notes(&fixture);
    fs::copy(env!("CARGO_BIN_EXE_afc"), fixture.0.join("Notes/Program")).unwrap();
    let source = two_images(&fixture);
    let before = fs::read(&source).unwrap();
    let names = |folder: &Path| -> Vec<std::ffi::OsString> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let beside_source = names(source.parent().unwrap());
    let beside_inputs = names(&fixture.0);
    let id = entry_id(&source, "Image 1 - Notes/Empty.txt");
    let edited = fixture.0.join("edited.wim");
    let created = fixture.0.join("created.wim");
    let limited = |arguments: &[&std::ffi::OsStr]| {
        // 40 blocks are at most 40 KiB. Without the trap the signal of the
        // limit would end the program before it sees the error.
        Command::new("/bin/sh")
            .args(["-c", "trap '' XFSZ; ulimit -f 40; exec \"$@\"", "sh"])
            .arg(env!("CARGO_BIN_EXE_afc"))
            .args(arguments)
            .output()
            .unwrap()
    };
    let delete = ["delete", "--json", "--entry", &id].map(std::ffi::OsStr::new);
    for arguments in [
        [&delete[..], &["--in-place".as_ref(), source.as_os_str()]].concat(),
        [
            &delete[..],
            &["--output".as_ref(), edited.as_os_str(), source.as_os_str()],
        ]
        .concat(),
        vec![
            "create".as_ref(),
            "--json".as_ref(),
            "--format".as_ref(),
            "wim".as_ref(),
            created.as_os_str(),
            fixture.0.join("Notes").as_os_str(),
        ],
    ] {
        let output = limited(&arguments);
        assert!(!output.status.success(), "{arguments:?}");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.to_lowercase().contains("too large"), "{error}");
        assert_eq!(fs::read(&source).unwrap(), before);
        assert_eq!(names(source.parent().unwrap()), beside_source);
        assert_eq!(names(&fixture.0), beside_inputs);
    }
}
