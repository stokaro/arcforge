//! Presets on the command line (#48), with settings as the desktop saves
//! them.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use arcforge_core::archive::credentials::CredentialId;
#[cfg(unix)]
use arcforge_core::archive::post_action::ProgramArgument;
use arcforge_core::archive::post_action::{PostActionPlan, ProgramAction, SourceAction};
use arcforge_core::archive::preset::{
    CreateOutputs, CreatePreset, CreateRequest, Destination, DestinationPolicy, ExtractPreset,
    ExtractRequest, PasswordPolicy, Preset, PresetFile, PresetFormat, PresetLevel, UsedPreset,
    resolve_create, resolve_extract,
};
use arcforge_core::archive::rar::RarVersion;
use arcforge_core::archive::{ConflictChoice, FilterRules, Placement};
use arcforge_core::settings::{self, AppleDoublePolicy, Settings, ZipWriteProfile};
use serde_json::{Value, json};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);
const SECRET: &str = "correct horse battery staple";

/// A folder with files to archive, and settings of its own.
struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!(
            "arcforge-cli-presets-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&folder).unwrap();
        // Where the system's folder for temporary files is a link, paths
        // the program puts together have the real one.
        let fixture = Self(fs::canonicalize(folder).unwrap());
        for (name, data) in [
            ("work/notes.txt", "notes"),
            ("work/log/trace.log", "log"),
            ("work/log/more.txt", "more"),
        ] {
            let path = fixture.path(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }
        fixture
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn text(&self, name: &str) -> String {
        self.path(name).to_str().unwrap().to_owned()
    }

    fn protected_command(&self, args: &[&str]) -> Value {
        let mut command = self.command(args);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write as _;
        writeln!(child.stdin.take().unwrap(), "{SECRET}").unwrap();
        let output = child.wait_with_output().unwrap();
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.status.success(), "{said}");
        assert!(!said.contains(SECRET), "{said}");

        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn settings(&self) -> PathBuf {
        self.path("home/settings.json")
    }

    fn change(&self, change: impl FnOnce(&mut Settings)) {
        settings::update(&self.settings(), change).unwrap();
    }

    fn save(&self, name: &str, preset: Preset) -> String {
        let mut id = String::new();
        self.change(|settings| {
            let mut presets = settings.presets();
            id = presets.add(name, preset).unwrap();
            settings.set_presets(&presets);
        });
        id
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_afc"));
        command
            .args(args)
            .current_dir(&self.0)
            .env(settings::PORTABLE_HOME, self.path("home"))
            .stdin(Stdio::null());
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        let text = self.ok(args);
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{args:?}: {error}: {text}"))
    }

    fn refused(&self, args: &[&str], code: i32) -> String {
        let output = self.run(args);
        let text = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(code), "{args:?}: {text}");
        text
    }

    /// The paths in an archive.
    fn listed(&self, archive: &str) -> Vec<String> {
        let list = self.json(&["list", archive, "--json"]);
        let mut names: Vec<_> = list["data"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["name"]["display"].as_str().unwrap().to_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn without_logs() -> FilterRules {
    FilterRules::from_json(
        br#"{"version":1,"include":"everything","exclude":{"name":{"test":"glob","value":"*.log"}}}"#,
    )
    .unwrap()
}

fn runs(program: &Path) -> PostActionPlan {
    PostActionPlan {
        programs: vec![ProgramAction::new(program)],
        ..PostActionPlan::default()
    }
}

/// What `--dry-run` shows is what the desktop's window shows: both ask the
/// same function, with the same settings.
#[test]
fn the_desktop_and_the_command_line_resolve_one_plan() {
    let fixture = Fixture::new();
    let values = CreatePreset {
        format: Some(PresetFormat::Zip),
        level: Some(PresetLevel::Number(9)),
        destination: Some(DestinationPolicy::Folder(fixture.path("home"))),
        filter: Some(without_logs()),
        gitignore: Some(true),
        ..CreatePreset::default()
    };
    fixture.save("Release", Preset::Create(values.clone()));
    let extract = ExtractPreset {
        destination: Some(DestinationPolicy::Beside),
        existing_files: Some(ConflictChoice::KeepBoth),
        preserve_metadata: Some(true),
        ..ExtractPreset::default()
    };
    fixture.save("Inbox", Preset::Extract(extract.clone()));
    fixture.change(|settings| {
        settings.set_zip_write_profile(ZipWriteProfile::LargeArchives);
        settings.set_leave_out_download_mark(true);
    });
    let settings = Settings::load(&fixture.settings()).unwrap();

    let inputs = [fixture.path("work")];
    let work = fixture.text("work");
    let resolved = resolve_create(
        &CreateRequest {
            explicit: CreatePreset {
                zip64: Some(false),
                ..CreatePreset::default()
            },
            preset: Some(UsedPreset {
                name: "Release",
                values: &values,
                programs_approved: true,
            }),
            inputs: &inputs,
            ..CreateRequest::default()
        },
        &settings,
    );
    let shown = fixture.json(&[
        "create",
        &work,
        "--preset",
        "release",
        "--preset-destination",
        "--size",
        "classic",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(shown["data"]["preset"], resolved.to_json());
    let Destination::Path(destination) = &resolved.destination else {
        panic!("the preset has a folder");
    };
    assert_eq!(destination, &fixture.path("home/work.zip"));
    assert_eq!(shown["data"]["destination"], destination.to_str().unwrap());
    assert_eq!(shown["data"]["options"], json!(resolved.options));
    let origins: Vec<_> = ["zip64", "level", "zip_write_limits", "outputs"]
        .map(|setting| {
            shown["data"]["preset"]["settings"]
                .as_array()
                .unwrap()
                .iter()
                .find(|value| value["setting"] == setting)
                .unwrap()["from"]
                .clone()
        })
        .to_vec();
    assert_eq!(origins, ["option", "preset", "settings", "default"]);
    assert!(!destination.exists());

    fixture.ok(&[
        "create",
        &work,
        "--preset",
        "Release",
        "--preset-destination",
    ]);
    assert_eq!(
        fixture.listed(destination.to_str().unwrap()),
        ["work/", "work/log/", "work/log/more.txt", "work/notes.txt"]
    );

    let archive = fixture.path("home/work.zip");
    let resolved = resolve_extract(
        &ExtractRequest {
            explicit: ExtractPreset {
                flat: Some(true),
                ..ExtractPreset::default()
            },
            path: None,
            password_given: false,
            preset: Some(UsedPreset {
                name: "Inbox",
                values: &extract,
                programs_approved: true,
            }),
            archive: &archive,
        },
        &settings,
    );
    let archive = fixture.text("home/work.zip");
    let shown = fixture.json(&[
        "extract",
        &archive,
        "--preset",
        "Inbox",
        "--flat",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(shown["data"]["preset"], resolved.to_json());
    let done = fixture.json(&["extract", &archive, "--preset", "Inbox", "--json"]);
    assert_eq!(done["data"]["preset"]["name"], "Inbox");
    assert_eq!(
        fs::read(fixture.path("home/work-extracted/work/notes.txt")).unwrap(),
        b"notes"
    );
}

#[test]
fn a_dry_run_says_where_each_value_came_from() {
    let fixture = Fixture::new();
    fixture.save(
        "Release",
        Preset::Create(CreatePreset {
            level: Some(PresetLevel::Number(9)),
            destination: Some(DestinationPolicy::Beside),
            ..CreatePreset::default()
        }),
    );
    let text = fixture.ok(&[
        "create",
        "work",
        "--preset",
        "Release",
        "--preset-destination",
        "--dry-run",
    ]);
    for line in [
        "Preset: Release",
        "  Format: ZIP (default)",
        "  Level: Level 9 (preset)",
        "  Password: None (default)",
        "  Afterward: Nothing (default)",
    ] {
        assert!(text.lines().any(|shown| shown == line), "{line}: {text}");
    }
    assert!(text.contains("work.zip (preset)"), "{text}");
    assert!(!fixture.path("work.zip").exists());
}

/// Windows writes one backslash between two folders (#794).
#[test]
fn the_folders_of_a_preset_are_written_as_the_system_does() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.path("done")).unwrap();
    let program = std::env::current_exe().unwrap();
    fixture.save(
        "Shelf",
        Preset::Create(CreatePreset {
            destination: Some(DestinationPolicy::Folder(fixture.path("done"))),
            after: Some(runs(&program)),
            ..CreatePreset::default()
        }),
    );
    let program = program.to_str().unwrap();
    let folder = fixture.text("done");
    let shown = fixture.ok(&["preset", "show", "Shelf"]);
    assert!(
        shown.contains(&format!("  Destination: {folder}\n")),
        "{shown}"
    );
    assert!(shown.contains(program), "{shown}");
    let plan = fixture.ok(&[
        "create",
        "work",
        "--preset",
        "Shelf",
        "--preset-destination",
        "--dry-run",
    ]);
    assert!(plan.contains(&format!("  Destination: {folder}")), "{plan}");
    assert!(plan.matches(program).count() >= 2, "{plan}");
}

#[test]
fn an_option_wins_over_the_preset() {
    let fixture = Fixture::new();
    fixture.save(
        "Each",
        Preset::Create(CreatePreset {
            outputs: Some(CreateOutputs::Each),
            level: Some(PresetLevel::Number(9)),
            destination: Some(DestinationPolicy::Beside),
            filter: Some(without_logs()),
            ..CreatePreset::default()
        }),
    );
    // Its own destination and number of archives.
    fixture.ok(&[
        "create",
        "one.zip",
        "work",
        "--preset",
        "Each",
        "--exclude",
        "*.txt",
    ]);
    assert_eq!(
        fixture.listed("one.zip"),
        ["work/", "work/log/", "work/log/trace.log"]
    );
    // The preset's: one for each item, beside them.
    fixture.ok(&[
        "create",
        "work/notes.txt",
        "work/log",
        "--preset",
        "Each",
        "--preset-destination",
    ]);
    assert_eq!(fixture.listed("work/notes.txt.zip"), ["notes.txt"]);
    assert_eq!(fixture.listed("work/log.zip"), ["log/", "log/more.txt"]);
    // Its own format, without the options of the preset's.
    let plan = fixture.json(&[
        "create",
        "a.7z",
        "work",
        "--preset",
        "Each",
        "--format",
        "7z",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(plan["data"]["options"]["format"]["level"], 5, "{plan}");
}

#[test]
fn an_extraction_takes_the_folder_the_conflicts_and_the_filter() {
    let fixture = Fixture::new();
    fixture.ok(&["create", "a.zip", "work"]);
    fs::create_dir_all(fixture.path("out/work")).unwrap();
    fs::write(fixture.path("out/work/notes.txt"), "mine").unwrap();
    fixture.save(
        "Merge",
        Preset::Extract(ExtractPreset {
            destination: Some(DestinationPolicy::Folder(fixture.path("out"))),
            placement: Some(Placement::ExistingDirectory),
            existing_files: Some(ConflictChoice::Skip),
            filter: Some(without_logs()),
            ..ExtractPreset::default()
        }),
    );
    let listed = fixture.ok(&["extract", "a.zip", "--preset", "Merge", "--list-affected"]);
    assert!(!listed.contains("trace.log"), "{listed}");
    fixture.ok(&["extract", "a.zip", "--preset", "Merge"]);
    let read = |name: &str| fs::read_to_string(fixture.path(name)).ok();
    assert_eq!(read("out/work/notes.txt").as_deref(), Some("mine"));
    assert_eq!(read("out/work/log/more.txt").as_deref(), Some("more"));
    assert_eq!(read("out/work/log/trace.log"), None);
    fixture.ok(&[
        "extract",
        "a.zip",
        "--preset",
        "Merge",
        "--if-exists",
        "replace",
    ]);
    assert_eq!(read("out/work/notes.txt").as_deref(), Some("notes"));
    // A new folder instead of the one the preset names.
    fixture.ok(&["extract", "a.zip", "--preset", "Merge", "--output", "new"]);
    assert_eq!(read("new/work/notes.txt").as_deref(), Some("notes"));
}

#[test]
fn what_cannot_work_is_said_before_anything_is_written() {
    let fixture = Fixture::new();
    fixture.save(
        "Broken",
        Preset::Create(CreatePreset {
            level: Some(PresetLevel::Number(12)),
            password: Some(PasswordPolicy::Ask),
            encrypt_names: Some(true),
            destination: Some(DestinationPolicy::Folder(fixture.path("gone"))),
            ..CreatePreset::default()
        }),
    );
    let said = fixture.refused(
        &[
            "create",
            "work",
            "--preset",
            "Broken",
            "--preset-destination",
        ],
        2,
    );
    for reason in [
        "Level: ZIP has levels 1 to 9, not 12",
        "a ZIP archive cannot hide the names of its entries",
        "Destination: the folder",
    ] {
        assert!(said.contains(reason), "{reason}: {said}");
    }
    fixture.save("Open", Preset::Create(CreatePreset::default()));
    let said = fixture.refused(
        &["create", "work", "--preset", "Open", "--preset-destination"],
        2,
    );
    assert!(
        said.contains("the preset asks for the destination"),
        "{said}"
    );
    // One path alone is the new archive, with nothing to put into it.
    let said = fixture.refused(&["create", "work", "--preset", "Open"], 2);
    assert!(
        said.contains("'create' needs at least one file or folder to put into work"),
        "{said}"
    );
    let said = fixture.refused(
        &[
            "create",
            "work",
            "--preset",
            "Nothing",
            "--preset-destination",
        ],
        2,
    );
    assert!(said.contains("no preset named “Nothing”"), "{said}");
    let said = fixture.refused(&["extract", "a.zip", "--preset", "Open"], 2);
    assert!(said.contains("a preset for creating archives"), "{said}");
    let said = fixture.refused(&["list", "a.zip", "--preset", "Open"], 2);
    assert!(
        said.contains("unknown option '--preset' for 'list'"),
        "{said}"
    );
    let said = fixture.refused(&["create", "a.zip", "work", "--allow-programs"], 2);
    assert!(
        said.contains("'--allow-programs' is about the programs of a '--preset'"),
        "{said}"
    );
    let said = fixture.refused(&["create", "work", "--preset-destination"], 2);
    assert!(
        said.contains("'--preset-destination' needs '--preset' or '--preset-file'"),
        "{said}"
    );
    let mut left: Vec<_> = fs::read_dir(&fixture.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, ["home", "work"]);
}

#[test]
fn a_password_comes_with_the_command_or_is_asked_for() {
    let fixture = Fixture::new();
    for (name, password) in [
        ("Ask", PasswordPolicy::Ask),
        (
            "Stored",
            PasswordPolicy::Stored(CredentialId::new().unwrap()),
        ),
    ] {
        fixture.save(
            name,
            Preset::Create(CreatePreset {
                format: Some(PresetFormat::Rar(RarVersion::Rar5)),
                password: Some(password),
                encrypt_names: Some(true),
                destination: Some(DestinationPolicy::Beside),
                ..CreatePreset::default()
            }),
        );
    }
    // The dry run asks for no password and opens no store.
    let stored = [
        "create",
        "work",
        "--preset",
        "Stored",
        "--preset-destination",
        "--dry-run",
        "--json",
    ];
    if cfg!(target_os = "freebsd") {
        assert!(fixture.refused(&stored, 2).contains("credential store"));
    } else {
        let plan = fixture.json(&stored);
        assert_eq!(plan["data"]["encrypted"], true);
        assert_eq!(plan["data"]["names_encrypted"], true);
    }

    let done = fixture.protected_command(&[
        "create",
        "work",
        "--preset",
        "Ask",
        "--preset-destination",
        "--password-stdin",
        "--json",
    ]);
    assert_eq!(done["data"]["names_encrypted"], true);
    let password = done["data"]["preset"]["settings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|value| value["setting"] == "password")
        .unwrap();
    assert_eq!(password["value"], json!({"use": "given"}));
    assert_eq!(password["from"], "option");

    // An extraction without a password to ask for says what is missing.
    fixture.save(
        "Open",
        Preset::Extract(ExtractPreset {
            destination: Some(DestinationPolicy::Beside),
            ..ExtractPreset::default()
        }),
    );
    fixture.refused(&["extract", "work.rar", "--preset", "Open"], 15);
    assert!(!fixture.path("work-extracted").exists());
}

/// In a script nobody can be asked: `setsid` starts the command without a
/// terminal, also when the tests have one.
#[cfg(target_os = "linux")]
#[test]
fn without_a_terminal_a_missing_password_is_a_failure() {
    let fixture = Fixture::new();
    fixture.save(
        "Ask",
        Preset::Create(CreatePreset {
            format: Some(PresetFormat::Rar(RarVersion::Rar5)),
            password: Some(PasswordPolicy::Ask),
            destination: Some(DestinationPolicy::Beside),
            ..CreatePreset::default()
        }),
    );
    let output = Command::new("setsid")
        .arg("--wait")
        .arg(env!("CARGO_BIN_EXE_afc"))
        .args(["create", "work", "--preset", "Ask", "--preset-destination"])
        .current_dir(&fixture.0)
        .env(settings::PORTABLE_HOME, fixture.path("home"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{said}");
    assert!(said.contains("--password-stdin"), "{said}");
    assert!(!fixture.path("work.rar").exists());
}

/// The script writes its argument beside itself, so the file says each run
/// and which plan it came from.
#[cfg(unix)]
#[test]
fn programs_of_a_preset_need_a_word_from_the_user() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::new();
    fs::create_dir(fixture.path("done")).unwrap();
    let program = fixture.path("upload");
    fs::write(&program, "#!/bin/sh\necho \"$1\" >> \"$0.ran\"\n").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let ran = || fs::read_to_string(fixture.path("upload.ran")).ok();
    let mut action = ProgramAction::new(&program);
    action.arguments = vec![ProgramArgument::parse("{operation}").unwrap()];
    let id = fixture.save(
        "Upload",
        Preset::Create(CreatePreset {
            destination: Some(DestinationPolicy::Beside),
            after: Some(PostActionPlan {
                programs: vec![action],
                sources: SourceAction::Move {
                    folder: fixture.path("done"),
                },
                ..PostActionPlan::default()
            }),
            ..CreatePreset::default()
        }),
    );
    let said = fixture.refused(
        &[
            "create",
            "work",
            "--preset",
            "Upload",
            "--preset-destination",
        ],
        2,
    );
    assert!(said.contains("--allow-programs"), "{said}");
    assert!(said.contains("upload"), "{said}");
    assert!(!fixture.path("work.zip").exists());
    // The plan can be looked at, and names what waits.
    let plan = fixture.json(&[
        "create",
        "work",
        "--preset",
        "Upload",
        "--preset-destination",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(
        plan["data"]["preset"]["unapproved_programs"][0]["program"],
        program.to_str().unwrap()
    );
    assert_eq!(
        plan["data"]["post_actions"]["plan"]["sources"]["action"],
        "move"
    );
    let text = fixture.ok(&[
        "create",
        "work",
        "--preset",
        "Upload",
        "--preset-destination",
        "--dry-run",
    ]);
    assert!(text.contains("not run without --allow-programs"), "{text}");
    assert_eq!(ran(), None);
    assert!(fixture.path("work/notes.txt").exists());

    // Actions given for this create take the place of the preset's.
    fixture.ok(&[
        "create",
        "own.zip",
        "work",
        "--preset",
        "Upload",
        "--after-run",
        program.to_str().unwrap(),
        "--after-run-argument",
        "typed",
    ]);
    assert_eq!(ran().as_deref(), Some("typed\n"));
    assert!(fixture.path("work/notes.txt").exists());

    // One word for one command.
    fixture.ok(&[
        "create",
        "work/log",
        "--preset",
        "Upload",
        "--preset-destination",
        "--allow-programs",
    ]);
    assert_eq!(ran().as_deref(), Some("typed\ncreate\n"));
    assert!(fixture.path("done/log/trace.log").exists());
    fixture.refused(
        &[
            "create",
            "work",
            "--preset",
            "Upload",
            "--preset-destination",
        ],
        2,
    );

    // The approval of the desktop.
    fixture.change(|settings| settings.approve_preset_programs(&id));
    let done = fixture.json(&[
        "create",
        "work",
        "--preset",
        "Upload",
        "--preset-destination",
        "--json",
    ]);
    assert_eq!(done["data"]["post_actions"]["succeeded"], true, "{done}");
    assert_eq!(done["data"]["preset"]["unapproved_programs"], json!([]));
    assert_eq!(ran().as_deref(), Some("typed\ncreate\ncreate\n"));
    assert!(fixture.path("done/work/notes.txt").exists());
}

#[test]
fn an_extraction_moves_its_archive_as_the_preset_says() {
    let fixture = Fixture::new();
    fixture.ok(&["create", "a.zip", "work"]);
    fs::create_dir(fixture.path("done")).unwrap();
    let preset = |folder: &str| {
        Preset::Extract(ExtractPreset {
            destination: Some(DestinationPolicy::Beside),
            after: Some(PostActionPlan {
                sources: SourceAction::Move {
                    folder: fixture.path(folder),
                },
                ..PostActionPlan::default()
            }),
            ..ExtractPreset::default()
        })
    };
    fixture.save("Gone", preset("gone"));
    fixture.save("Done", preset("done"));
    // A folder that is not there stops the extraction before it starts.
    fixture.refused(&["extract", "a.zip", "--preset", "Gone"], 2);
    assert!(!fixture.path("a-extracted").exists());
    fixture.ok(&["extract", "a.zip", "--preset", "Done"]);
    assert!(fixture.path("a-extracted/work/notes.txt").exists());
    assert!(fixture.path("done/a.zip").exists());
    assert!(!fixture.path("a.zip").exists());
}

#[test]
fn a_preset_can_come_from_a_file() {
    let fixture = Fixture::new();
    let other = Fixture::new();
    for (name, level) in [("Small", 9), ("Fast", 1)] {
        other.save(
            name,
            Preset::Create(CreatePreset {
                level: Some(PresetLevel::Number(level)),
                after: (name == "Fast").then(|| runs(&other.path("upload"))),
                ..CreatePreset::default()
            }),
        );
    }
    let both = fixture.text("both.json");
    let said = other.ok(&["preset", "export", "--output", &both]);
    assert!(said.contains("Exported 2 presets"), "{said}");
    assert!(said.contains("before you give it away"), "{said}");
    let small = fixture.text("small.json");
    let said = other.ok(&["preset", "export", "Small", "--output", &small]);
    assert!(!said.contains("give it away"), "{said}");
    assert_eq!(
        other.ok(&["preset", "export", "Small"]),
        fs::read_to_string(&small).unwrap()
    );

    let plan = fixture.json(&[
        "create",
        "a.zip",
        "work",
        "--preset-file",
        &small,
        "--dry-run",
        "--json",
    ]);
    assert_eq!(plan["data"]["preset"]["name"], "Small");
    let said = fixture.refused(&["create", "a.zip", "work", "--preset-file", &both], 2);
    assert!(said.contains("name one with --preset"), "{said}");
    // A file never brings the approval of its programs.
    let said = fixture.refused(
        &[
            "create",
            "a.zip",
            "work",
            "--preset-file",
            &both,
            "--preset",
            "Fast",
        ],
        2,
    );
    assert!(said.contains("--allow-programs"), "{said}");
    // With two of one name it would be a guess which is meant.
    let twins = fixture.text("twins.json");
    let preset = |name: &str, format: &str| json!({"name": name, "preset": {"version": 1, "kind": "create", "format": format}});
    let file = json!({"version": 1, "presets": [
        preset("Twin", "7z"), preset("Twin", "tar"), preset("Other", "tar"),
    ]});
    fs::write(&twins, file.to_string()).unwrap();
    let create = |name: &str| {
        [
            "create",
            "a.tar",
            "work",
            "--preset-file",
            &twins,
            "--preset",
            name,
            "--dry-run",
        ]
        .map(str::to_owned)
    };
    let said = fixture.refused(&create("Twin").each_ref().map(String::as_str), 2);
    assert!(said.contains("more than one preset named “Twin”"), "{said}");
    fixture.ok(&create("Other").each_ref().map(String::as_str));
    // Using a file saves nothing.
    assert!(!fixture.settings().exists());
}

/// The name of the archive says the format. Where a preset or `--format`
/// says another one, nothing is written; a name that says none is fine.
#[test]
fn a_name_with_the_suffix_of_another_format_is_refused() {
    let fixture = Fixture::new();
    fixture.save(
        "Release",
        Preset::Create(CreatePreset {
            format: PresetFormat::parse("rar"),
            ..CreatePreset::default()
        }),
    );
    for (option, value) in [("--preset", "Release"), ("--format", "rar")] {
        for more in [&["--dry-run"][..], &[]] {
            let args = [&["create", "text.zip", "work", option, value], more].concat();
            let said = fixture.refused(&args, 2);
            assert!(
                said.contains(&format!(
                    "'{option}' says rar, and the name of the new archive ends in .zip"
                )),
                "{said}"
            );
            assert!(said.contains("Give a name that ends in .rar"), "{said}");
        }
        assert!(!fixture.path("text.zip").exists());
        for fine in ["good.rar", "good", "good.backup"] {
            let said = fixture.ok(&["create", fine, "work", option, value, "--dry-run"]);
            assert!(!said.contains("Warning"), "{said}");
        }
    }
    // An option wins over the preset, also about the format.
    let args = ["create", "own.7z", "work", "--preset", "Release"];
    let plan = fixture.json(&[&args[..], &["--format", "7z", "--dry-run", "--json"]].concat());
    assert_eq!(plan["data"]["preset"]["name"], "Release");
    assert!(!fixture.path("own.7z").exists());

    // Without either, the name chooses, and one that says nothing is asked
    // about.
    fixture.ok(&["create", "plain.7z", "work"]);
    assert!(
        fs::read(fixture.path("plain.7z"))
            .unwrap()
            .starts_with(b"7z\xbc\xaf\x27\x1c")
    );
    let said = fixture.ok(&["create", "plain.zip", "work"]);
    assert!(!said.contains("Warning"), "{said}");
    let said = fixture.refused(&["create", "plain", "work"], 2);
    assert!(
        said.contains("\"plain\" does not say the format of the new archive: add '--format'"),
        "{said}"
    );
    assert!(!fixture.path("plain").exists());
}

/// What is not a list would be lost with the next import.
#[test]
fn damaged_settings_are_named_and_not_written_over() {
    let fixture = Fixture::new();
    fixture.save("Release", Preset::Create(CreatePreset::default()));
    let file = fixture.text("release.json");
    fixture.ok(&["preset", "export", "Release", "--output", &file]);
    for key in ["presets", "filters"] {
        let damaged = json!({"appearance": "dark", key: {"Release": {"version": 1}}}).to_string();
        fs::write(fixture.settings(), &damaged).unwrap();
        for command in [&["preset", "list"][..], &["preset", "import", &file]] {
            let said = fixture.refused(command, 4);
            assert!(
                said.contains(&format!("“{key}” is not a list")),
                "{command:?}: {said}"
            );
        }
        assert_eq!(fs::read_to_string(fixture.settings()).unwrap(), damaged);
    }
}

#[test]
fn the_list_is_managed_by_name() {
    let fixture = Fixture::new();
    assert_eq!(fixture.ok(&["preset", "list"]), "There are no presets.\n");
    let values = CreatePreset {
        level: Some(PresetLevel::Number(9)),
        destination: Some(DestinationPolicy::Beside),
        ..CreatePreset::default()
    };
    fixture.save("Release", Preset::Create(values.clone()));
    fixture.save("Inbox", Preset::Extract(ExtractPreset::default()));
    fixture.ok(&["preset", "duplicate", "Release"]);
    fixture.ok(&["preset", "duplicate", "Release", "Nightly"]);
    fixture.ok(&["preset", "rename", "Release copy", "Weekly"]);
    let said = fixture.refused(&["preset", "rename", "Weekly", "release"], 4);
    assert!(said.contains("release") || said.contains("name"), "{said}");
    fixture.ok(&["preset", "default", "release"]);
    fixture.ok(&["preset", "default", "Inbox"]);
    let defaults = fixture.json(&["preset", "default", "--json"]);
    assert_eq!(
        defaults["data"],
        json!({"create": "Release", "extract": "Inbox"})
    );
    fixture.ok(&["preset", "default", "--clear", "extract"]);
    let list = fixture.json(&["preset", "list", "--json"]);
    let shown: Vec<_> = list["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["name"].as_str().unwrap(),
                item["kind"].as_str().unwrap(),
                item["default"].as_bool().unwrap(),
            )
        })
        .collect();
    let mut sorted = shown.clone();
    sorted.sort_unstable();
    assert_eq!(
        sorted,
        [
            ("Inbox", "extract", false),
            ("Nightly", "create", false),
            ("Release", "create", true),
            ("Weekly", "create", false),
        ]
    );
    let shown = fixture.json(&["preset", "show", "NIGHTLY", "--json"]);
    assert_eq!(shown["data"]["preset"], Preset::Create(values).to_value());
    let text = fixture.ok(&["preset", "show", "Nightly"]);
    assert!(text.contains("  Level: Level 9\n"), "{text}");
    assert!(
        text.contains("  Destination: Beside the source files\n"),
        "{text}"
    );
    assert!(!text.contains("Format:"), "{text}");
    fixture.ok(&["preset", "remove", "Release", "weekly"]);
    let said = fixture.refused(&["preset", "remove", "Inbox", "Release"], 4);
    assert!(said.contains("no preset named “Release”"), "{said}");
    let text = fixture.ok(&["preset", "list"]);
    assert_eq!(text.lines().count(), 2, "{text}");
    assert!(!text.contains("default"), "{text}");
    assert!(fixture.ok(&["preset"]).contains("afc preset list"));
    for wrong in [
        &["preset", "edit"][..],
        &["preset", "rename", "a"],
        &["preset", "list", "--output", "x"],
        &["preset", "import"],
        &["preset", "default", "--clear", "both"],
    ] {
        fixture.refused(wrong, 2);
    }
}

#[test]
fn an_import_adds_everything_or_leaves_the_settings_alone() {
    let fixture = Fixture::new();
    fixture.save("Release", Preset::Create(CreatePreset::default()));
    let before = fs::read(fixture.settings()).unwrap();
    let good = json!({"name": "Release", "preset": {
        "version": 1,
        "kind": "create",
        "after": {
            "version": 1,
            "programs": [{"program": fixture.text("upload")}],
            "sources": {"action": "trash"},
        },
    }});
    let write = |name: &str, presets: Value| {
        fs::write(
            fixture.path(name),
            json!({"version": 1, "presets": presets}).to_string(),
        )
        .unwrap();
    };
    write(
        "bad.json",
        json!([good, {"name": "Secret", "preset": {
            "version": 1, "kind": "create", "password": SECRET,
        }}]),
    );
    write(
        "newer.json",
        json!([good, {"name": "Newer", "preset": {"version": 9, "kind": "sync"}}]),
    );
    fs::write(fixture.path("large.json"), vec![b' '; 2 << 20]).unwrap();
    fs::write(fixture.path("text.json"), "presets").unwrap();
    for (file, reason) in [
        ("bad.json", "preset 2 (“Secret”)"),
        ("newer.json", "newer ArcForge"),
        ("large.json", "at most 1024 KiB"),
        ("text.json", "not a preset"),
        ("gone.json", "could not be read"),
    ] {
        let said = fixture.refused(&["preset", "import", file], 4);
        assert!(said.contains(reason), "{file}: {said}");
        assert!(!said.contains(SECRET), "{said}");
        assert_eq!(fs::read(fixture.settings()).unwrap(), before, "{file}");
    }
    write("good.json", json!([good]));
    fixture.refused(&["preset", "import", "good.json", "--keep-names"], 4);
    assert_eq!(fs::read(fixture.settings()).unwrap(), before);
    let error = fixture.refused(&["preset", "import", "gone.json", "--json"], 4);
    let error: Value = serde_json::from_str(&error).unwrap();
    assert_eq!(error["data"]["exit_code"], 4);

    let said = fixture.ok(&["preset", "import", "good.json"]);
    assert!(said.contains("“Release” as “Release 2”"), "{said}");
    assert!(said.contains("before you approve it"), "{said}");
    assert!(said.contains("It moves the sources to the Trash"), "{said}");
    let list = fixture.json(&["preset", "list", "--json"]);
    let imported = list["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["name"] == "Release 2")
        .unwrap();
    assert_eq!(imported["programs_approved"], false);

    // What was imported is exported as it was.
    let text = fixture.ok(&["preset", "export", "Release 2"]);
    let file = PresetFile::from_json(text.as_bytes()).unwrap();
    assert_eq!(
        file.presets[0].preset,
        Preset::from_value(&good["preset"]).unwrap()
    );
}

/// The desktop can ask what to do with macOS metadata (#1108), a command
/// cannot. It uses the default of the system and says so. Without a preset
/// a command does not read the settings, and an option decides as always.
#[test]
fn a_command_does_not_ask_about_macos_metadata() {
    let fixture = Fixture::new();
    let bytes: Vec<u8> =
        include_str!("../../../tests/fixtures/ditto-macos-appledouble-sequestered.zip.hex")
            .split_whitespace()
            .flat_map(|line| {
                (0..line.len())
                    .step_by(2)
                    .map(|at| u8::from_str_radix(&line[at..at + 2], 16).unwrap())
                    .collect::<Vec<_>>()
            })
            .collect();
    fs::write(fixture.path("mac.zip"), bytes).unwrap();
    fixture.save(
        "Unpack",
        Preset::Extract(ExtractPreset {
            preserve_metadata: Some(false),
            ..ExtractPreset::default()
        }),
    );
    fixture.save(
        "Asks",
        Preset::Extract(ExtractPreset {
            apple_double: Some(AppleDoublePolicy::Ask),
            ..ExtractPreset::default()
        }),
    );
    fixture.change(|settings| settings.set_apple_double(AppleDoublePolicy::Ask));
    let (done, result) = if cfg!(target_os = "macos") {
        ("applied to the files", "applied")
    } else {
        ("left out", "skipped")
    };
    let default = format!("It was {done}, the default on this system.");
    let note = format!("ArcForge could not ask what to do with the macOS metadata. {default}");
    let extract = |output: &str, more: &[&str]| {
        fixture.json(&[&["extract", "mac.zip", "--output", output, "--json"], more].concat())
    };
    let results = |document: &Value| -> Vec<String> {
        let members = document["data"]["report"]["apple_double"].as_array();
        let members = members.unwrap().iter();
        members
            .map(|it| it["result"].as_str().unwrap().to_owned())
            .collect()
    };
    let setting = |document: &Value| {
        let values = document["data"]["preset"]["settings"].as_array().unwrap();
        let mut values = values.iter();
        values
            .find(|it| it["setting"] == "apple_double")
            .unwrap()
            .clone()
    };

    let warnings = |document: &Value| -> Vec<String> {
        let warnings = document["data"]["report"]["warnings"].as_array();
        let warnings = warnings.into_iter().flatten();
        warnings.map(|it| it.as_str().unwrap().to_owned()).collect()
    };

    let plain = extract("plain", &[]);
    assert_eq!(results(&plain), [result; 5]);
    assert_eq!(warnings(&plain), Vec::<String>::new());

    for (preset, from) in [("Unpack", "settings"), ("Asks", "preset")] {
        let report = extract(preset, &["--preset", preset]);
        assert_eq!(results(&report), [result; 5], "{preset}");
        assert_eq!(warnings(&report), std::slice::from_ref(&note));
        let value = setting(&report);
        assert_eq!(
            (&value["value"], &value["from"]),
            (&json!("ask"), &json!(from))
        );
    }

    let keep = ["--preset", "Asks", "--apple-double", "keep"];
    let kept = extract("kept", &keep);
    assert_eq!(results(&kept), ["kept"; 5]);
    assert_eq!(warnings(&kept), Vec::<String>::new());

    let text = fixture.ok(&["extract", "mac.zip", "--output", "text", "--preset", "Asks"]);
    assert!(text.contains(&format!("Warning: {note}\n")), "{text}");
    let dry = [
        "extract",
        "mac.zip",
        "--output",
        "dry",
        "--preset",
        "Asks",
        "--dry-run",
    ];
    let text = fixture.ok(&dry);
    assert!(text.contains(": Ask (preset)\n"), "{text}");
    assert!(
        text.contains(&format!("It will be {done}, the default on this system.")),
        "{text}"
    );
    assert!(!fixture.path("dry").exists());
}

/// A newer ArcForge on the same computer wrote these settings.
#[test]
fn a_preset_of_a_newer_version_is_shown_kept_and_exported() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.path("home")).unwrap();
    let newer = json!({"version": 5, "kind": "sync", "every": "day"});
    fs::write(
        fixture.settings(),
        json!({"presets": [
            {"id": "a", "name": "Newer", "value": newer},
            {"id": "b", "name": "Damaged", "value": {
                "version": 1, "kind": "create", "password": SECRET,
            }},
        ]})
        .to_string(),
    )
    .unwrap();
    let text = fixture.ok(&["preset", "list"]);
    assert!(text.contains("newer ArcForge"), "{text}");
    let list = fixture.ok(&["preset", "list", "--json"]);
    for shown in [&text, &list] {
        assert!(!shown.contains(SECRET), "{shown}");
    }
    let said = fixture.refused(
        &[
            "create",
            "work",
            "--preset",
            "Newer",
            "--preset-destination",
        ],
        2,
    );
    assert!(said.contains("newer ArcForge"), "{said}");
    fixture.ok(&["preset", "rename", "Newer", "Later"]);
    let exported: Value =
        serde_json::from_str(&fixture.ok(&["preset", "export", "Later"])).unwrap();
    assert_eq!(exported["presets"][0]["preset"], newer);
    let said = fixture.refused(&["preset", "export"], 4);
    assert!(said.contains("never holds a password"), "{said}");
    assert!(!said.contains(SECRET), "{said}");
    let saved: Value = serde_json::from_slice(&fs::read(fixture.settings()).unwrap()).unwrap();
    assert_eq!(saved["presets"][0]["value"], newer);
    assert_eq!(saved["presets"][1]["value"]["password"], SECRET);
}

#[test]
fn a_settings_place_that_is_no_full_path_is_refused() {
    let fixture = Fixture::new();
    let output = fixture
        .command(&["preset", "list"])
        .env(settings::PORTABLE_HOME, "relative")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&output.stderr).contains("must be an absolute directory"));
}

#[test]
fn compression_controls_match_a_saved_preset_and_refuse_incompatible_writes() {
    let fixture = Fixture::new();
    let destination = fixture.text("bundle.7z");
    let source = fixture.text("work");
    let command = [
        "create",
        &destination,
        &source,
        "--solid",
        "--dictionary-size",
        "64KiB",
        "--solid-block-size",
        "123457",
        "--threads",
        "2",
    ];
    let result = fixture.json(&[&command[..], &["--dry-run", "--json"]].concat());
    let controls = &result["data"]["compression_plan"];
    assert_eq!(controls["method"], "LZMA2");
    assert_eq!(controls["dictionary_bytes"]["value"], 65536);
    assert_eq!(controls["solid_block_bytes"]["value"], 123457);
    assert_eq!(controls["threads"]["value"], 2);
    assert_eq!(controls["can_encrypt_names"], true);
    assert!(controls["encoder_memory_bytes"].as_u64().unwrap() > 0);
    fixture.save(
        "Tuned",
        Preset::Create(CreatePreset {
            format: Some(PresetFormat::SevenZip),
            solid: Some(true),
            dictionary_size: Some(65536),
            threads: Some(4),
            solid_block_size: Some(123457),
            ..Default::default()
        }),
    );
    let preset = fixture.json(&[
        "create",
        &destination,
        &source,
        "--preset",
        "Tuned",
        "--threads",
        "2",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(preset["data"]["compression_plan"], *controls);

    for flags in [
        &["--threads", "0"][..],
        &["--threads", "5"],
        &["--dictionary-size", "4097"],
        &["--level", "0", "--dictionary-size", "4KiB"],
        &["--solid-block-size", "1MiB"],
        &["--solid", "--solid-block-size", "257MiB"],
        &["--volume-size", "1KiB"],
    ] {
        let run = fixture.run(&[&["create", &destination, &source][..], flags].concat());
        assert!(!run.status.success(), "{flags:?}");
        assert!(!Path::new(&destination).exists());
    }
    fixture.ok(&command);
    assert!(
        fixture
            .listed(&destination)
            .iter()
            .any(|entry| entry.ends_with("notes.txt"))
    );
}

/// A preset for a format other than RAR can write volumes, and an option of
/// the command changes how.
#[test]
fn a_preset_writes_a_zip_in_volumes() {
    let fixture = Fixture::new();
    let source = fixture.text("work/notes.txt");
    fs::write(&source, b"0123456789abcdef".repeat(8_000)).unwrap();
    let preset = fixture.0.join("volumes.json");
    fs::write(
        &preset,
        json!({"version": 1, "presets": [{"name": "Volumes", "preset": {
            "version": 4, "kind": "create", "format": "zip", "compression": "stored",
            "volume_size": 65_536, "volume_kind": "numbered",
        }}]})
        .to_string(),
    )
    .unwrap();
    fixture.ok(&["preset", "import", &preset.to_string_lossy()]);
    let destination = fixture.text("notes.zip");
    let command = ["create", &destination, &source, "--preset", "Volumes"];
    let plan = fixture.json(&[&command[..], &["--dry-run", "--json"]].concat());
    assert_eq!(plan["data"]["options"]["volumes"]["kind"], "numbered");
    assert_eq!(plan["data"]["volumes"]["count"], 2);
    assert_eq!(plan["data"]["blocked"], Value::Null);
    fixture.ok(&command);
    assert!(Path::new(&format!("{destination}.002")).exists());
    fixture.ok(&[&command[..], &["--volume-kind", "native"]].concat());
    assert!(Path::new(&destination).exists());
    assert!(fixture.0.join("notes.z01").exists());

    // The name of a first numbered volume wins over the kind of the preset.
    let native = fs::read_to_string(&preset)
        .unwrap()
        .replace("numbered", "native")
        .replace("Volumes", "Split");
    fs::write(&preset, native).unwrap();
    fixture.ok(&["preset", "import", &preset.to_string_lossy()]);
    let first = fixture.text("other.zip.001");
    fixture.ok(&["create", &first, &source, "--preset", "Split"]);
    assert!(Path::new(&first).exists());
    assert!(!fixture.0.join("other.zip").exists());
}

#[test]
fn compression_controls_show_the_same_zip_cost_when_writing_each_input_separately() {
    let fixture = Fixture::new();
    let source = fixture.text("work/notes.txt");
    let destination = fixture.text("notes.zip");
    let plan = fixture.json(&["create", &destination, &source, "--dry-run", "--json"]);
    let batch = fixture.json(&[
        "create",
        &source,
        "--each",
        &fixture.text("work/log"),
        "--format",
        "zip",
        "--dry-run",
        "--json",
    ]);
    let single = &plan["data"]["compression_plan"];
    assert_eq!(single["method"], "Deflate");
    assert_eq!(single["can_encrypt_names"], false);
    assert_eq!(single["threads"]["availability"], "fixed");
    assert_eq!(single["volume_bytes"]["availability"], "unavailable");
    assert_eq!(batch["data"]["compression_plan"], *single);
    for flag in ["--threads", "--dictionary-size", "--solid-block-size"] {
        let refused = fixture.run(&["create", &destination, &source, flag, "2"]);
        assert!(!refused.status.success());
        assert!(!Path::new(&destination).exists());
    }
}

#[test]
fn compression_controls_check_the_decoder_for_real_solid_groups_before_writing() {
    let fixture = Fixture::new();
    let destination = fixture.text("limited.7z");
    let left = fixture.text("part-1.bin");
    let right = fixture.text("part-2.bin");
    for path in [&left, &right] {
        fs::File::create(path).unwrap().set_len(512 << 10).unwrap();
    }
    let base = [
        "create",
        &destination,
        &left,
        &right,
        "--level",
        "1",
        "--dictionary-size",
        "16MiB",
        "--max-memory-bytes",
        "1048576",
    ];
    let plan = |extra: &[&str]| {
        fixture.json(&[&base[..], extra, &["--json", "--dry-run"]].concat())["data"]["blocked"]
            .clone()
    };
    assert!(plan(&[]).is_null());
    assert!(plan(&["--solid", "--solid-block-size", "768KiB"]).is_null());
    let blocked = plan(&["--solid"]);
    assert!(!blocked.is_null());
    assert!(blocked.to_string().contains("1114112"), "{blocked}");
    let failed = fixture.refused(&[&base[..], &["--solid", "--json"]].concat(), 4);
    assert!(failed.contains("1114112"), "{failed}");
    assert!(!Path::new(&destination).exists());
}

#[test]
fn compression_controls_explain_parallel_zip_files_and_the_fixed_window() {
    let fixture = Fixture::new();
    let text = fixture.ok(&[
        "create",
        &fixture.text("files.zip"),
        &fixture.text("work"),
        "--dry-run",
    ]);
    assert!(
        text.contains("one thread per file") && text.contains("in parallel"),
        "{text}"
    );
}

#[test]
fn compression_controls_allow_grouping_whole_stored_7z_files() {
    let fixture = Fixture::new();
    let destination = fixture.text("stored.7z");
    let source = fixture.text("work");
    let args = [
        "create",
        &destination,
        &source,
        "--level",
        "0",
        "--solid",
        "--solid-block-size",
        "128",
    ];
    let result = fixture.json(&[&args[..], &["--json", "--dry-run"]].concat());
    let plan = &result["data"]["compression_plan"];
    assert_eq!(plan["method"], "Store");
    assert_eq!(plan["solid_block_bytes"]["value"], 128);
    assert_eq!(plan["dictionary_bytes"]["availability"], "unavailable");
    fixture.ok(&args);
    assert!(!fixture.listed(&destination).is_empty());
}

#[test]
fn name_pattern_survives_transfer_and_applies_to_the_preview_and_every_output() {
    let source = Fixture::new();
    let value = json!({
        "kind": "create", "version": 2, "format": "zip", "name_pattern": "Send-{name}-v1",
        "destination": {"place":"beside"}
    });
    source.save("Send", Preset::from_value(&value).unwrap());
    source.ok(&["preset", "export", "Send", "--output", "send.json"]);
    let fixture = Fixture::new();
    fixture.ok(&["preset", "import", &source.text("send.json")]);
    let again: Value = serde_json::from_str(&fixture.ok(&["preset", "export", "Send"])).unwrap();
    assert_eq!(again["presets"][0]["preset"], value);
    let common = ["create", "--preset", "Send", "--preset-destination"];
    for (items, filename) in [
        (vec!["work/notes.txt"], "work/Send-notes.txt-v1.zip"),
        (
            vec!["work/log/more.txt", "work/log/trace.log"],
            "work/log/Send-log-v1.zip",
        ),
    ] {
        let args = [&common[..], &items[..]].concat();
        let data = fixture.json(&[&args[..], &["--dry-run", "--json"]].concat());
        let planned = Path::new(data["data"]["destination"].as_str().unwrap());
        // A Windows fixture uses a canonical (verbatim) path, while the
        // CLI reports a display path. Only the parent exists in a dry run.
        assert!(planned.is_absolute());
        assert_eq!(
            planned
                .parent()
                .unwrap()
                .canonicalize()
                .unwrap()
                .join(planned.file_name().unwrap()),
            fixture.path(filename)
        );
        assert!(!fixture.path(filename).exists());
        fixture.ok(&args);
        assert!(fixture.path(filename).is_file());
    }
    fixture.ok(&["create", "mine.zip", "--preset", "Send", "work/notes.txt"]);
    assert!(fixture.path("mine.zip").is_file());

    fs::create_dir(fixture.path("folder")).unwrap();
    let args = [
        "create",
        "--preset",
        "Send",
        "--each",
        "folder",
        "work/notes.txt",
        "work/log/more.txt",
    ];
    let result = fixture.json(&[&args[..], &["--dry-run", "--json"]].concat());
    let mut names: Vec<_> = result["data"]["plan"]["archives"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["filename"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["Send-more.txt-v1.zip", "Send-notes.txt-v1.zip"]);
    let output = fixture.path("folder/Send-notes.txt-v1.zip");
    fs::write(&output, b"keep").unwrap();
    assert!(!fixture.run(&args).status.success());
    assert_eq!(fs::read(&output).unwrap(), b"keep");
    assert_eq!(fs::read_dir(fixture.path("folder")).unwrap().count(), 1);
    fs::remove_file(output).unwrap();
    fixture.ok(&args);
    for name in names {
        assert!(fixture.path(&format!("folder/{name}")).is_file());
    }
}

#[test]
fn name_pattern_refuses_two_portable_aliases_before_publishing_either() {
    let fixture = Fixture::new();
    let value = json!({"kind":"create","version":2,"format":"zip","name_pattern":"Weekly-{name}"});
    fixture.save("Send", Preset::from_value(&value).unwrap());
    fs::create_dir(fixture.path("folder")).unwrap();
    fs::write(fixture.path("work/log/Notes.txt"), b"new").unwrap();
    let output = fixture.run(&[
        "create",
        "--preset",
        "Send",
        "--each",
        "folder",
        "work/notes.txt",
        "work/log/Notes.txt",
    ]);
    let why = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success() && why.contains("same output name"),
        "{why}"
    );
    assert_eq!(fs::read_dir(fixture.path("folder")).unwrap().count(), 0);
}

#[test]
fn switching_to_7z_keeps_the_password_choice_and_can_protect_the_listing() {
    let fixture = Fixture::new();
    for hide in [true, false] {
        let profile = if hide { "Private" } else { "Listed" };
        fixture.save(
            profile,
            Preset::Create(CreatePreset {
                format: Some(PresetFormat::Rar(RarVersion::Rar5)),
                password: Some(PasswordPolicy::Ask),
                encrypt_names: Some(hide),
                ..Default::default()
            }),
        );
        let target = format!("{profile}.7z");
        let args = [
            "create", &target, "work", "--preset", profile, "--format", "7z", "--json",
        ];
        let plan = fixture.json(&[&args[..], &["--dry-run"]].concat());
        assert_eq!(plan["data"]["encrypted"], true);
        assert_eq!(plan["data"]["names_encrypted"], hide);
        let done = fixture.protected_command(&[&args[..], &["--password-stdin"]].concat());
        assert_eq!(done["data"]["encrypted"], true);
        assert_eq!(done["data"]["names_encrypted"], hide);
        if hide {
            fixture.refused(&["list", &target], 15);
        } else {
            assert!(!fixture.listed(&target).is_empty());
        }
        fixture.protected_command(&["test", &target, "--password-stdin", "--json"]);
        if hide {
            fixture.refused(
                &[
                    "create",
                    "wrong.zip",
                    "work",
                    "--preset",
                    profile,
                    "--format",
                    "zip",
                    "--dry-run",
                ],
                2,
            );
            assert!(!fixture.path("wrong.zip").exists());
        }
    }
}

#[test]
fn name_pattern_uses_the_same_unicode_spelling_for_one_output_and_each() {
    let fixture = Fixture::new();
    let value = json!({
        "kind": "create", "version": 2, "format": "zip", "name_pattern": "Send-{name}",
        "destination": {"place":"beside"}
    });
    fixture.save("Send", Preset::from_value(&value).unwrap());
    let source = "work/Cafe\u{301}.txt";
    fs::write(fixture.path(source), b"notes").unwrap();
    let single = fixture.json(&[
        "create",
        "--preset",
        "Send",
        "--preset-destination",
        source,
        "--dry-run",
        "--json",
    ]);
    let batch = fixture.json(&[
        "create",
        "--preset",
        "Send",
        "--each",
        "work",
        source,
        "--dry-run",
        "--json",
    ]);
    let filename = Path::new(single["data"]["destination"].as_str().unwrap())
        .file_name()
        .unwrap()
        .to_str()
        .unwrap();
    assert_eq!(
        filename,
        batch["data"]["plan"]["archives"][0]["filename"]
            .as_str()
            .unwrap()
    );
    assert_eq!(filename, "Send-Café.txt.zip");
}
