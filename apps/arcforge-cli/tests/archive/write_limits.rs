//! The `--max-*` options a script sets bound a RAR, TAR or 7z create and a
//! RAR or TAR edit as they bound a ZIP one, and without them the work has
//! no limit (#458). `--zip-write-limits` chooses limits for a ZIP only.

use super::large_open::fewest_bytes_to_open;
use super::*;

/// The size of the largest file of the sample.
const LARGEST: usize = 64 * 1024;

fn create(sources: &[&Path], args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .arg("create")
        .args(args)
        .arg("--")
        .args(sources)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("run create without a display")
}

/// A folder with a subfolder and three files: five entries, the largest
/// file 64 KiB of bytes that do not compress.
fn sample(fixture: &Fixture) -> PathBuf {
    let root = fixture.0.join("Field Notes");
    fs::create_dir_all(root.join("Journal")).unwrap();
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let noise: Vec<u8> = (0..LARGEST)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()[0]
        })
        .collect();
    fs::write(root.join("readings.csv"), noise).unwrap();
    fs::write(root.join("Journal/monday.txt"), b"calm water\n").unwrap();
    fs::write(root.join("Journal/tuesday.txt"), b"wind from the west\n").unwrap();
    root
}

/// The limit a command stopped at, as its JSON error names it.
fn limit(output: Output) -> String {
    let failure = archive_failure(output);
    assert_eq!(
        failure["data"]["error"]["kind"], "limit_exceeded",
        "{failure}"
    );
    failure["data"]["error"]["detail"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn left_in(directory: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn rar_tar_and_7z_creates_honor_the_limits_a_script_sets() {
    let fixture = Fixture::new();
    let source = sample(&fixture);
    let before = left_in(&fixture.0);
    for format in ["rar", "tar", "tar.gz", "7z"] {
        let output = fixture.0.join(format!("new.{format}"));
        let run = |limits: &[&str]| {
            create(
                &[&source],
                &[
                    &["--json", "--format", format, "--output"][..],
                    &[output.to_str().unwrap()],
                    limits,
                ]
                .concat(),
            )
        };
        // The entries are counted as the inputs are planned.
        assert_eq!(
            limit(run(&["--max-entries", "4"])),
            "number of files and folders to add",
            "{format}"
        );
        assert_eq!(
            limit(run(&["--max-total-bytes", "1000"])),
            "total size of the files to add",
            "{format}"
        );
        let larger = archive_failure(run(&["--max-entry-bytes", "1000"]));
        assert_eq!(
            larger["data"]["error"]["kind"], "input_unavailable",
            "{format}"
        );
        // Reading the new archive back to check it counts as reading.
        let read = limit(run(&["--max-read-bytes", "1000"]));
        assert!(read.contains("read"), "{format}: {read}");
        assert_eq!(left_in(&fixture.0), before, "{format}");

        // Limits the work stays within, and none at all, let it run.
        let generous = success(run(&[
            "--max-entries",
            "5",
            "--max-entry-bytes",
            "65536",
            "--max-total-bytes",
            "100000",
            "--max-read-bytes",
            "10000000",
            "--time-limit-seconds",
            "3600",
        ]));
        assert_eq!(generous["data"]["report"]["files"], 3, "{format}");
        fs::remove_file(&output).unwrap();
        success(run(&[]));
        fs::remove_file(&output).unwrap();
    }
}

#[test]
fn rar_and_tar_edits_honor_the_limits_a_script_sets() {
    let fixture = Fixture::new();
    let folder = sample(&fixture);
    for (format, name) in [("rar", "RAR"), ("tar", "TAR"), ("tar.gz", "TAR")] {
        let source = fixture.0.join(format!("source.{format}"));
        success(create(
            &[&folder],
            &[
                "--json",
                "--format",
                format,
                "--output",
                source.to_str().unwrap(),
            ],
        ));
        let original = fs::read(&source).unwrap();
        let listed = success(cli("list", &source, &["--json"]));
        let monday = listed["data"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| {
                entry["name"]["display"]
                    .as_str()
                    .unwrap()
                    .ends_with("monday.txt")
            })
            .unwrap()["id"]
            .to_string();
        let output = fixture.0.join(format!("saved.{format}"));
        let run = |limits: &[&str]| {
            cli(
                "delete",
                &source,
                &[
                    &["--json", "--entry", &monday, "--output"][..],
                    &[output.to_str().unwrap()],
                    limits,
                ]
                .concat(),
            )
        };
        // An entry limit bounds the open too, which counts five entries.
        limit(run(&["--max-entries", "3"]));
        // The four entries the save keeps are checked before it writes.
        assert_eq!(
            limit(run(&["--max-entry-bytes", "1000"])),
            format!("{name} save entry size")
        );
        assert_eq!(
            limit(run(&["--max-total-bytes", "1000"])),
            format!("{name} save total size")
        );
        // What the open leaves of the read limit is too little for reading
        // the source and the saved archive back.
        let reads = (fewest_bytes_to_open(&source) + 1_000).to_string();
        assert_eq!(
            limit(run(&["--max-read-bytes", &reads])),
            format!("{name} save archive bytes read")
        );
        // A ZIP write profile that sets limits is not this save's, and
        // this save would not apply them.
        for profile in ["standard", "large-archives"] {
            let refused = archive_failure(run(&["--zip-write-limits", profile]));
            assert_eq!(refused["data"]["error"]["kind"], "unsupported", "{refused}");
            assert!(!output.exists(), "{format}");
        }
        assert_eq!(fs::read(&source).unwrap(), original, "{format}");
        // no-limits, the default, asks for none, so a script that always
        // passes it can still save; the --max-* options still apply.
        let none = success(run(&["--zip-write-limits", "no-limits"]));
        assert_eq!(none["data"]["entries_removed"], 1, "{format}");
        fs::remove_file(&output).unwrap();
        assert_eq!(
            limit(run(&[
                "--zip-write-limits",
                "no-limits",
                "--max-total-bytes",
                "1000"
            ])),
            format!("{name} save total size")
        );

        // Limits the save stays within, and none at all, let it run.
        let generous = success(run(&[
            "--max-entries",
            "5",
            "--max-entry-bytes",
            "65536",
            "--max-total-bytes",
            "100000",
            "--max-read-bytes",
            "10000000",
            "--time-limit-seconds",
            "3600",
        ]));
        assert_eq!(generous["data"]["entries_removed"], 1, "{format}");
        fs::remove_file(&output).unwrap();
        success(run(&[]));
        fs::remove_file(&output).unwrap();
        assert_eq!(fs::read(&source).unwrap(), original, "{format}");
    }

    // A ZIP save still takes the profile.
    let source = fixture.0.join("source.zip");
    success(create(
        &[&folder],
        &["--json", "--output", source.to_str().unwrap()],
    ));
    let output = fixture.0.join("saved.zip");
    let saved = success(cli(
        "delete",
        &source,
        &[
            "--json",
            "--entry",
            "1",
            "--zip-write-limits",
            "standard",
            "--output",
            output.to_str().unwrap(),
        ],
    ));
    assert_eq!(saved["data"]["entries_removed"], 1, "{saved}");
}
