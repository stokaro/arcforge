//! Game archives from the CLI, against the files that were packed.
use super::*;

/// The files that `research/game-archives/make_fixtures.py` packs.
const INPUTS: [&str; 4] = [
    "text/readme.txt",
    "art/pixels.tga",
    "sound/tone.wav",
    "data/big.bin",
];

fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../research/game-archives/fixtures")
        .join(name)
}

fn output(command: &str, path: &Path) -> String {
    let output = cli(command, path, &[]);
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Extract `path` and compare the files with the ones that were packed.
fn extracts_the_inputs(path: &Path) {
    let fixture = Fixture::new();
    let destination = fixture.0.join("out");
    success(extract(path, &destination, &[]));
    holds_the_inputs(&destination);
}

fn holds_the_inputs(folder: &Path) {
    for name in INPUTS {
        let packed = fs::read(sample(&format!("inputs/{name}"))).unwrap();
        assert!(fs::read(folder.join(name)).unwrap() == packed, "{name}");
    }
}

/// Valve VPK 1 and 2 with numbered files (#1023).
#[test]
fn vpk_archives_list_test_and_extract_with_their_numbered_files() {
    for (name, volumes) in [("v1_dir.vpk", 3), ("v2_dir.vpk", 3), ("single.vpk", 1)] {
        let path = sample(name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], "vpk", "{info}");
        let text = output("info", &path);
        assert!(text.contains(&format!("Volumes: {volumes}")), "{text}");
        let text = output("test", &path);
        assert!(text.contains("CRC-32 of each file"), "{text}");
        assert!(cli("test", &path, &[]).status.success());
        extracts_the_inputs(&path);
    }
}

#[test]
fn a_missing_numbered_file_of_a_vpk_is_named_and_the_rest_is_extracted() {
    let fixture = Fixture::new();
    for name in ["v1_dir.vpk", "v1_000.vpk"] {
        fs::copy(sample(name), fixture.0.join(name)).unwrap();
    }
    let path = fixture.0.join("v1_dir.vpk");
    let listed = output("list", &path);
    assert!(listed.contains("data/big.bin"), "{listed}");
    let tested = cli("test", &path, &[]);
    assert_eq!(tested.status.code(), Some(11));
    let text = String::from_utf8(tested.stdout).unwrap();
    assert!(text.contains("“v1_001.vpk”, which is missing"), "{text}");

    let destination = fixture.0.join("out");
    let extracted = extract(&path, &destination, &[]);
    assert_eq!(extracted.status.code(), Some(11));
    let report: Value = serde_json::from_slice(&extracted.stdout).unwrap();
    let report = &report["data"]["report"];
    assert_eq!(report["status"], "completed");
    assert_eq!(report["skipped"][0]["reason"], "not_read");
    let text = report["warnings"].to_string();
    assert!(text.contains("cannot be extracted"), "{text}");
    assert!(text.contains("“v1_001.vpk”, which is missing"), "{text}");
    assert!(destination.join("text/readme.txt").is_file());
    assert!(!destination.join("data/big.bin").exists());

    // The text does not claim that all of the archive is there (#1035).
    let again = fixture.0.join("again");
    let extracted = cli("extract", &path, &["--output", again.to_str().unwrap()]);
    assert_eq!(extracted.status.code(), Some(11));
    let text = String::from_utf8(extracted.stdout).unwrap();
    assert!(
        text.contains("Extraction finished without 2 entries that ArcForge cannot read."),
        "{text}"
    );
    assert!(!text.contains("Data verified for all"), "{text}");
    assert!(extracted.stderr.is_empty());
    let quiet = fixture.0.join("quiet");
    let extracted = cli(
        "extract",
        &path,
        &["--output", quiet.to_str().unwrap(), "--quiet"],
    );
    assert_eq!(extracted.status.code(), Some(11));
    let text = String::from_utf8(extracted.stdout).unwrap();
    assert!(text.starts_with("Warning: "), "{text}");
    assert_eq!(text.lines().count(), 1, "{text}");

    // The file is read after it is put there.
    fs::copy(sample("v1_001.vpk"), fixture.0.join("v1_001.vpk")).unwrap();
    assert!(cli("test", &path, &[]).status.success());
}

/// Maps of Quake and Source, whose lumps get names that say what they hold
/// (#1024).
#[test]
fn maps_list_their_lumps_and_open_the_zip_inside() {
    let text = "{\n\"classname\" \"worldspawn\"\n}\n\0";
    for name in ["source.bsp", "source-lzma.bsp"] {
        let path = sample(name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], "bsp", "{info}");
        let listed = output("list", &path);
        assert!(listed.contains("40-pakfile.zip"), "{listed}");
        // The format has no checksum, and the test does not claim one.
        let tested = cli("test", &path, &[]);
        assert_eq!(tested.status.code(), Some(11));
        assert!(String::from_utf8_lossy(&tested.stdout).contains("no checksum"));

        let fixture = Fixture::new();
        let destination = fixture.0.join("out");
        success(extract(&path, &destination, &[]));
        let entities = fs::read(destination.join("00-entities.txt")).unwrap();
        assert_eq!(entities, text.as_bytes());

        let destination = fixture.0.join("inner");
        success(extract(&path, &destination, &["--inner", "1"]));
        holds_the_inputs(&destination);
    }
    let listed = output("list", &sample("goldsrc.bsp"));
    assert!(listed.contains("00-entities.txt"), "{listed}");
}

/// FreeSpace VP with its folders and dates (#1025).
#[test]
fn vp_archives_list_test_and_extract_with_folders_and_dates() {
    let path = sample("sample.vp");
    let info = success(cli("info", &path, &["--json"]));
    assert_eq!(info["data"]["format"], "freespace-vp", "{info}");
    let listed = success(cli("list", &path, &["--json"])).to_string();
    assert!(listed.contains("data/text/readme.txt"), "{listed}");
    assert!(listed.contains("2000-01-01 00:00:00"), "{listed}");
    let tested = cli("test", &path, &[]);
    assert_eq!(tested.status.code(), Some(11));
    assert!(String::from_utf8_lossy(&tested.stdout).contains("no checksum"));

    let fixture = Fixture::new();
    let destination = fixture.0.join("out");
    success(extract(&path, &destination, &[]));
    holds_the_inputs(&destination.join("data"));

    let damaged = cli("list", &sample("bad-vp-offset.vp"), &[]);
    assert!(!damaged.status.success());
    let text = String::from_utf8_lossy(&damaged.stderr).into_owned();
    assert!(text.contains("invalid VP archive"), "{text}");
}

/// Homeworld BIG, Relic SGA 2 and Zanzarah PAK (#1033). Two of them share an
/// extension, and the third one has no signature.
#[test]
fn archives_of_homeworld_and_zanzarah_open_by_their_contents() {
    for (name, format, verified) in [
        ("homeworld.big", "homeworld-big", false),
        ("homeworld-lzss.big", "homeworld-big", false),
        ("homeworld2.big", "relic-sga", true),
        ("zanzarah.pak", "zanzarah", false),
    ] {
        let fixture = Fixture::new();
        let path = fixture.0.join("no extension");
        fs::copy(sample(name), &path).unwrap();
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], format, "{info}");
        let tested = cli("test", &path, &[]);
        assert_eq!(tested.status.success(), verified, "{name}");
        let text = String::from_utf8_lossy(&tested.stdout).into_owned();
        let says = if verified {
            "The CRC-32 of each file is compared"
        } else {
            "compares only its size"
        };
        assert!(text.contains(says), "{text}");
        extracts_the_inputs(&path);
    }
}

#[test]
fn another_version_of_sga_is_refused_by_name() {
    let fixture = Fixture::new();
    let path = fixture.0.join("later.sga");
    let mut bytes = fs::read(sample("homeworld2.big")).unwrap();
    bytes[8] = 5;
    fs::write(&path, bytes).unwrap();
    let output = cli("list", &path, &[]);
    assert!(!output.status.success());
    let text = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(text.contains("version 5.0 of SGA"), "{text}");
}

/// Catalogs of the X games with their data file (#1032).
#[test]
fn catalogs_of_the_x_games_open_with_the_data_file_beside_them() {
    for (name, verified) in [("x3", false), ("x4", true)] {
        let fixture = Fixture::new();
        let catalog = fixture.0.join("01.cat");
        fs::copy(sample(&format!("{name}.cat")), &catalog).unwrap();
        // Nothing beside it: the file is asked for by the name of the catalog.
        let output = cli("list", &catalog, &[]);
        assert_eq!(output.status.code(), Some(17));
        let text = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(text.contains("--sidecar 01.dat=PATH"), "{text}");
        let elsewhere = Fixture::new();
        let data = elsewhere.0.join("data");
        fs::copy(sample(&format!("{name}.dat")), &data).unwrap();
        let given = format!("01.dat={}", data.display());
        success(cli("list", &catalog, &["--json", "--sidecar", &given]));

        fs::copy(&data, fixture.0.join("01.dat")).unwrap();
        let info = success(cli("info", &catalog, &["--json"]));
        assert_eq!(info["data"]["format"], "egosoft-cat", "{info}");
        let tested = cli("test", &catalog, &[]);
        assert_eq!(tested.status.success(), verified, "{name}");
        let text = String::from_utf8_lossy(&tested.stdout).into_owned();
        let says = if verified {
            "The MD5 of each file is compared"
        } else {
            "compares only its size"
        };
        assert!(text.contains(says), "{text}");
        extracts_the_inputs(&catalog);
    }
}

#[test]
fn a_file_of_the_x_games_that_is_packed_once_more_is_unpacked() {
    let path = sample("masked.pck");
    let info = success(cli("info", &path, &["--json"]));
    assert_eq!(info["data"]["format"], "egosoft-pck", "{info}");
    assert!(cli("test", &path, &[]).status.success());
    let fixture = Fixture::new();
    let destination = fixture.0.join("out");
    success(extract(&path, &destination, &[]));
    let packed = fs::read(sample("inputs/text/readme.txt")).unwrap();
    assert_eq!(fs::read(destination.join("masked.txt")).unwrap(), packed);
}
