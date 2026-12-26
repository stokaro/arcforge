//! Packages and Unix archives through the CLI (#85). The fixtures were
//! written by each format's own tools, and the corpus records what those
//! tools extracted: the CLI lists, tests, hashes and extracts the same
//! files.

use super::*;

const CORPUS: &str = include_str!("../../../../tests/fixtures/package-corpus.txt");

/// One file the format's own tool extracted: path, size and SHA-256.
struct Expected {
    path: String,
    size: u64,
    sha256: String,
}

/// The fixture's bytes and the files its tool extracted, at the paths
/// ArcForge gives them. A fixture with the same members as another names
/// it in an `expect-as` line.
fn corpus(name: &str) -> (Vec<u8>, Vec<Expected>) {
    let listed = CORPUS
        .lines()
        .find_map(|line| line.strip_prefix(&format!("# expect-as {name} ")))
        .unwrap_or(name);
    let mut bytes = None;
    let mut files = Vec::new();
    for line in CORPUS.lines() {
        if let Some(rest) = line.strip_prefix("# expect ") {
            let fields: Vec<&str> = rest.splitn(6, ' ').collect();
            if fields[0] == listed && fields[1] == "file" {
                let (path, _) = fields[5].rsplit_once(' ').unwrap();
                let path: String = serde_json::from_str(path).unwrap();
                // pkgutil expands a package's members; ArcForge installs
                // the payload where PackageInfo says and keeps the rest in
                // Package Data.
                let path = match (name.ends_with(".pkg"), path.strip_prefix("Payload/")) {
                    (false, _) => path,
                    (true, Some(file)) => format!("opt/fixture/{file}"),
                    (true, None) => format!("Package Data/{path}"),
                };
                files.push(Expected {
                    path,
                    size: fields[3].parse().unwrap(),
                    sha256: fields[4].to_owned(),
                });
            }
        } else if let Some(hex) = line.strip_prefix(&format!("{name} ")) {
            bytes = Some(fixture_bytes(hex.split_once(' ').unwrap().1));
        }
    }
    assert!(!files.is_empty(), "{name} has files in the corpus");
    (
        bytes.unwrap_or_else(|| panic!("{name} is in the corpus")),
        files,
    )
}

fn detail<'a>(info: &'a Value, label: &str) -> &'a str {
    info["data"]["properties"]["format_details"]
        .as_array()
        .unwrap()
        .iter()
        .find(|detail| detail["label"] == label)
        .unwrap_or_else(|| panic!("{label} is shown: {info}"))["value"]
        .as_str()
        .unwrap()
}

/// The test report, whatever the outcome: an RPM's signature header has no
/// digest of its own, so a package with checked data tests as unverified.
fn test_report(path: &Path, args: &[&str]) -> (Value, Option<i32>) {
    let output = cli("test", path, args);
    let code = output.status.code();
    assert!(matches!(code, Some(0 | 11)), "{output:?}");
    if args.contains(&"--json") {
        (serde_json::from_slice(&output.stdout).unwrap(), code)
    } else {
        (
            Value::String(String::from_utf8(output.stdout).unwrap()),
            code,
        )
    }
}

fn entry_id(listing: &Value, path: &str) -> String {
    listing["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["path"] == path)
        .unwrap_or_else(|| panic!("{path} is listed"))["id"]["id"]
        .to_string()
}

#[test]
fn packages_list_test_hash_and_extract_what_their_tools_extracted() {
    for (name, format, signature) in [
        ("xz.deb", "deb", "None in the file"),
        ("v4-xz.rpm", "rpm", "None in the file"),
        (
            "v6-gzip-signed.rpm",
            "rpm",
            "Present, not checked (OpenPGP)",
        ),
        ("component.pkg", "pkg", "None in the file"),
    ] {
        let fixture = Fixture::new();
        let (original, files) = corpus(name);
        let path = fixture.0.join(name);
        fs::write(&path, &original).unwrap();

        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["properties"]["format"], format, "{name}");
        assert_eq!(detail(&info, "Signature"), signature, "{name}");

        let listing = success(cli("list", &path, &["--json", "--container"]));
        let readme = files
            .iter()
            .find(|file| file.path.ends_with("README.txt"))
            .unwrap();
        let id = entry_id(&listing, &readme.path);
        let hashed = success(cli(
            "hash",
            &path,
            &["--entry", &id, "--expect", &readme.sha256, "--json"],
        ));
        assert_eq!(hashed["data"]["matches_expected"], true, "{name}");

        let (tested, code) = test_report(&path, &["--json"]);
        assert_eq!(tested["data"]["report"]["damaged"], 0, "{name}");
        let checks = tested["data"]["report"]["checks"].as_array().unwrap();
        assert!(!checks.is_empty(), "{name}: {tested}");
        let (text, same) = test_report(&path, &[]);
        assert_eq!(code, same);
        for check in checks {
            let check = check.as_str().unwrap();
            assert!(text.as_str().unwrap().contains(check), "{name}: {text}");
        }

        let output = fixture.0.join("out");
        success(extract(&path, &output, &[]));
        for file in &files {
            let written = output.join(&file.path);
            assert_eq!(
                fs::metadata(&written)
                    .unwrap_or_else(|error| panic!("{name} {}: {error}", file.path))
                    .len(),
                file.size,
                "{name} {}",
                file.path
            );
        }
        assert_eq!(
            fs::read(output.join(&readme.path)).unwrap(),
            b"ArcForge package fixture\nWritten by the format's own tools, never by ArcForge.\n"
        );
        assert_eq!(fs::read(&path).unwrap(), original, "{name}");
    }
}

#[test]
fn archives_show_and_check_what_their_format_records() {
    for (name, format, check) in [
        ("gnu-long.a", "ar", None),
        ("crc.cpio", "cpio", Some("sum")),
        ("newc.cpio.gz", "cpio", Some("gzip")),
        ("bzip2-sha512.xar", "xar", Some("SHA-512")),
    ] {
        let fixture = Fixture::new();
        let (original, files) = corpus(name);
        let path = fixture.0.join(name);
        fs::write(&path, &original).unwrap();
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["properties"]["format"], format, "{name}");
        let (tested, _) = test_report(&path, &["--json"]);
        let checks: Vec<&str> = tested["data"]["report"]["checks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|check| check.as_str().unwrap())
            .collect();
        match check {
            Some(check) => assert!(
                checks.iter().any(|line| line.contains(check)),
                "{name}: {checks:?}"
            ),
            // AR records no check, and the test says the data is unverified.
            None => assert_eq!(tested["data"]["report"]["outcome"], "unverified"),
        }
        let out = fixture.0.join("out");
        let extracted = extract(&path, &out, &[]);
        if extracted.status.success() {
            success(extracted);
        } else {
            // Some of them have a pipe, which is not created.
            for output in left_out(extracted)["skipped"].as_array().unwrap() {
                assert_eq!(output["reason"], "special_file", "{name}");
            }
        }
        for file in &files {
            assert_eq!(
                fs::metadata(out.join(&file.path)).unwrap().len(),
                file.size,
                "{name} {}",
                file.path
            );
        }
        assert_eq!(fs::read(&path).unwrap(), original);
    }
}

/// A DEB opens as an AR archive when asked: its members, as they are stored.
#[test]
fn a_package_opens_as_the_archive_it_is_stored_in() {
    let fixture = Fixture::new();
    let (original, _) = corpus("xz.deb");
    let path = fixture.0.join("xz.deb");
    fs::write(&path, &original).unwrap();
    let listing = success(cli(
        "list",
        &path,
        &["--json", "--container", "--open-as", "ar"],
    ));
    let names: Vec<&str> = listing["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["path"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["debian-binary", "control.tar.xz", "data.tar.xz"]);
}
