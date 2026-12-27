use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::*;
use crate::archive::credentials::StoreKind;
use crate::archive::post_action::{ProgramAction, ProgramArgument, SourceAction};
use crate::archive::rar::RarVersion;
use crate::archive::stream::StreamFormat;
use crate::archive::{
    AppleDoubleChoice, FilterRule, TextRule, TextTest, VolumeKind, VolumeOptions,
};
use crate::settings::{Settings, ZipWriteProfile};

const SECRET: &str = "correct horse battery staple";

/// A full path on this system.
fn full(path: &str) -> PathBuf {
    std::env::temp_dir().join(path)
}

fn every_create_setting() -> CreatePreset {
    CreatePreset {
        format: Some(PresetFormat::Rar(RarVersion::Rar5)),
        level: Some(PresetLevel::Smallest),
        compression: None,
        zip64: None,
        tar_format: None,
        solid: Some(true),
        dictionary_size: None,
        threads: None,
        solid_block_size: None,
        volume_size: Some(100_000_000),
        volume_kind: None,
        recovery_record: Some(5),
        recovery_volumes: Some(RarRecoveryVolumes::Percent(10)),
        outputs: Some(CreateOutputs::One),
        name_pattern: None,
        destination: Some(DestinationPolicy::Folder(full("backup"))),
        filter: Some(
            FilterRules::from_json(
                br#"{"version":1,"include":{"name":{"test":"glob","value":"*.txt"}}}"#,
            )
            .unwrap(),
        ),
        gitignore: Some(true),
        password: Some(PasswordPolicy::Stored(
            CredentialId::parse("0123456789abcdef0123456789abcdef").unwrap(),
        )),
        encrypt_names: Some(true),
        after: Some(PostActionPlan {
            programs: vec![ProgramAction {
                arguments: vec![ProgramArgument::parse("{archive}").unwrap()],
                ..ProgramAction::new(full("upload"))
            }],
            sources: SourceAction::Trash,
            reveal: true,
            notify: true,
        }),
    }
}

fn every_extract_setting() -> ExtractPreset {
    ExtractPreset {
        destination: Some(DestinationPolicy::Beside),
        placement: Some(Placement::ExistingDirectory),
        existing_files: Some(ConflictChoice::KeepNewer),
        existing_folders: Some(ConflictChoice::KeepBoth),
        flat: Some(true),
        skip_empty_folders: Some(true),
        preserve_metadata: Some(true),
        apple_double: Some(AppleDoublePolicy::Always(AppleDoubleChoice::Keep)),
        leave_out_download_mark: Some(true),
        filter: every_create_setting().filter,
        password: Some(PasswordPolicy::Ask),
        after: Some(PostActionPlan {
            reveal: true,
            ..PostActionPlan::default()
        }),
    }
}

fn create<'a>(values: &'a CreatePreset, inputs: &'a [PathBuf]) -> CreateRequest<'a> {
    CreateRequest {
        preset: Some(UsedPreset {
            name: "Release",
            values,
            programs_approved: false,
        }),
        inputs,
        ..CreateRequest::default()
    }
}

fn extract<'a>(values: &'a ExtractPreset, archive: &'a Path) -> ExtractRequest<'a> {
    ExtractRequest {
        explicit: ExtractPreset::default(),
        path: None,
        password_given: false,
        preset: Some(UsedPreset {
            name: "Inbox",
            values,
            programs_approved: false,
        }),
        archive,
    }
}

fn problem_at(problems: &[PresetProblem], setting: PresetSetting) -> &str {
    problems
        .iter()
        .find(|problem| problem.setting == setting)
        .map(|problem| problem.reason.as_str())
        .unwrap_or_else(|| panic!("no problem at {setting:?}: {problems:?}"))
}

fn from(values: &[ResolvedValue], setting: PresetSetting) -> (Value, Origin) {
    values
        .iter()
        .find(|value| value.setting == setting)
        .map(|value| (value.value.clone(), value.from))
        .unwrap_or_else(|| panic!("{setting:?} is not shown"))
}

#[test]
fn every_setting_survives_json() {
    for preset in [
        Preset::Create(every_create_setting()),
        Preset::Create(CreatePreset::default()),
        Preset::Create(CreatePreset {
            compression: Some(ZipCompression::Stored),
            zip64: Some(false),
            tar_format: Some(TarVariant::Gnu),
            level: Some(PresetLevel::Number(9)),
            recovery_volumes: Some(RarRecoveryVolumes::Count(2)),
            outputs: Some(CreateOutputs::Each),
            destination: Some(DestinationPolicy::Ask),
            password: Some(PasswordPolicy::None),
            ..CreatePreset::default()
        }),
        Preset::Extract(every_extract_setting()),
        Preset::Extract(ExtractPreset::default()),
    ] {
        let text = preset.to_value().to_string();
        let read: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(Preset::from_value(&read), Ok(preset), "{text}");
    }
}

/// Files with these words are on people's disks.
#[test]
fn the_words_in_the_json_stay() {
    let mut create = every_create_setting();
    create.destination = Some(DestinationPolicy::Beside);
    create.filter = None;
    create.after = None;
    assert_eq!(
        Preset::Create(create).to_value(),
        json!({
            "version": 1,
            "kind": "create",
            "format": "rar",
            "level": "smallest",
            "solid": true,
            "volume_size": 100_000_000,
            "recovery_record": 5,
            "recovery_volumes": {"percent": 10},
            "outputs": "one",
            "destination": {"place": "beside"},
            "password": {"use": "stored", "id": "0123456789abcdef0123456789abcdef"},
            "encrypt_names": true,
            "gitignore": true,
        })
    );
    let mut extract = every_extract_setting();
    extract.filter = None;
    extract.after = None;
    assert_eq!(
        Preset::Extract(extract).to_value(),
        json!({
            "version": 1,
            "kind": "extract",
            "destination": {"place": "beside"},
            "placement": "existing_folder",
            "existing_files": "keep_newer",
            "existing_folders": "keep_both",
            "flat": true,
            "skip_empty_folders": true,
            "preserve_metadata": true,
            "apple_double": "keep",
            "leave_out_download_mark": true,
            "password": {"use": "ask"},
        })
    );
    let words: Vec<_> = PresetFormat::writable()
        .into_iter()
        .map(PresetFormat::name)
        .collect();
    for word in ["zip", "7z", "rar", "rar4", "tar", "tar.gz", "tar.zst"] {
        assert!(words.iter().any(|known| known == word), "{word}: {words:?}");
    }
    for format in PresetFormat::all() {
        assert_eq!(PresetFormat::parse(&format.name()), Some(format));
    }
}

#[test]
fn what_is_not_a_preset_is_refused_with_the_setting() {
    for (stored, reason) in [
        (json!({"kind": "create"}), "version"),
        (json!({"version": 0, "kind": "create"}), "version"),
        (json!({"version": "1", "kind": "create"}), "version"),
        (json!({"version": 1}), "create or extract"),
        (json!({"version": 1, "kind": "rename"}), "create or extract"),
        (json!([1, 2]), "version"),
        (
            json!({"version": 1, "kind": "create", "rename": "{n}"}),
            "rename",
        ),
        // A setting of the other kind.
        (
            json!({"version": 1, "kind": "extract", "format": "zip"}),
            "format",
        ),
        (
            json!({"version": 1, "kind": "create", "format": "arj"}),
            "format",
        ),
        (
            json!({"version": 1, "kind": "create", "level": "best"}),
            "level",
        ),
        (
            json!({"version": 1, "kind": "create", "destination": {"place": "folder"}}),
            "destination",
        ),
        (
            json!({"version": 1, "kind": "create", "destination": {"place": "ask", "folder": "/a"}}),
            "destination",
        ),
        (
            json!({"version": 1, "kind": "create", "filter": {"version": 1, "include": "x"}}),
            "filter",
        ),
        (
            json!({"version": 1, "kind": "create", "after": {"version": 1, "shell": "x"}}),
            "after",
        ),
        (
            json!({"version": 3, "kind": "create", "volume_size": 100_000, "volume_kind": "numbered"}),
            "version 4",
        ),
        (
            json!({"version": 4, "kind": "create", "volume_size": 100_000, "volume_kind": "split"}),
            "native, numbered",
        ),
    ] {
        match Preset::from_value(&stored) {
            Err(PresetError::Invalid { reason: said }) => {
                assert!(said.contains(reason), "{stored}: {said}");
            }
            other => panic!("{stored}: {other:?}"),
        }
    }
    assert_eq!(
        Preset::from_value(&json!({"version": 5, "kind": "sync", "new": true})),
        Err(PresetError::NewerVersion { version: 5 })
    );
}

#[test]
fn a_password_in_a_preset_is_refused_and_not_repeated() {
    for password in [
        json!(SECRET),
        json!([SECRET]),
        json!({"use": SECRET}),
        json!({"use": "ask", "value": SECRET}),
        json!({"use": "ask", "id": SECRET}),
        json!({"use": "stored", "id": SECRET}),
        json!({"use": "stored", "id": [SECRET]}),
        json!({"use": "stored"}),
        json!({(SECRET): 1}),
        json!({}),
    ] {
        for kind in ["create", "extract"] {
            let error =
                Preset::from_value(&json!({"version": 1, "kind": kind, "password": password}))
                    .unwrap_err();
            let said = format!("{error} {error:?} {}", json!(error));
            assert!(said.contains("never holds a password"), "{said}");
            assert!(!said.contains(SECRET), "{said}");
        }
    }
}

#[test]
fn the_options_of_the_writer_make_a_preset_that_gives_them_back() {
    for format in PresetFormat::writable() {
        let mut preset = CreatePreset {
            format: Some(format),
            level: format.default_level(),
            ..CreatePreset::default()
        };
        if matches!(format, PresetFormat::Rar(_)) {
            preset.solid = Some(true);
            preset.recovery_record = Some(3);
        }
        let request = CreateRequest {
            explicit: preset,
            ..CreateRequest::default()
        };
        let resolved = resolve_create(&request, &Settings::default());
        assert_eq!(resolved.problems(None), [], "{format:?}");
        let again = CreatePreset::of(&resolved.options);
        let second = resolve_create(&create(&again, &[]), &Settings::default());
        assert_eq!(second.options, resolved.options, "{format:?}");
    }
    let options = ExtractionOptions {
        placement: Placement::ExistingDirectory,
        files: ConflictChoice::Replace,
        folders: ConflictChoice::Skip,
        flatten: true,
        ..ExtractionOptions::default()
    };
    let preset = ExtractPreset::of(&options);
    let archive = full("notes.zip");
    let resolved = resolve_extract(&extract(&preset, &archive), &Settings::default());
    assert_eq!(resolved.options, options);
}

#[test]
fn an_option_wins_over_the_preset_the_preset_over_the_settings() {
    let mut settings = Settings::default();
    settings.set_zip_write_profile(ZipWriteProfile::LargeArchives);
    settings.set_leave_out_download_mark(true);
    let values = CreatePreset {
        level: Some(PresetLevel::Number(9)),
        zip64: Some(false),
        ..CreatePreset::default()
    };
    let request = CreateRequest {
        explicit: CreatePreset {
            zip64: Some(true),
            ..CreatePreset::default()
        },
        ..create(&values, &[])
    };
    let resolved = resolve_create(&request, &settings);
    assert_eq!(resolved.options.size_mode, ZipSizeMode::AllowZip64);
    assert_eq!(
        resolved.options.compression,
        CreateCompression::Deflate { level: 9 }
    );
    assert_eq!(resolved.zip_limits, ZipWriteProfile::LargeArchives);
    let values = &resolved.values;
    assert_eq!(
        from(values, PresetSetting::Zip64),
        (json!(true), Origin::Option)
    );
    assert_eq!(
        from(values, PresetSetting::Level),
        (json!(9), Origin::Preset)
    );
    assert_eq!(
        from(values, PresetSetting::ZipWriteLimits),
        (json!("large_archives"), Origin::Settings)
    );
    assert_eq!(
        from(values, PresetSetting::Format),
        (json!("zip"), Origin::Default)
    );

    let archive = full("notes.zip");
    let values = ExtractPreset::default();
    let resolved = resolve_extract(&extract(&values, &archive), &settings);
    assert!(resolved.options.leave_out_download_mark);
    assert_eq!(
        from(&resolved.values, PresetSetting::LeaveOutDownloadMark),
        (json!(true), Origin::Settings)
    );
    let values = ExtractPreset {
        leave_out_download_mark: Some(false),
        ..ExtractPreset::default()
    };
    let resolved = resolve_extract(&extract(&values, &archive), &settings);
    assert!(!resolved.options.leave_out_download_mark);
    assert_eq!(
        from(&resolved.values, PresetSetting::LeaveOutDownloadMark),
        (json!(false), Origin::Preset)
    );
}

/// Without a preset and without settings, the plan is what the writers do
/// on their own.
#[test]
fn nothing_chosen_gives_the_defaults() {
    let resolved = resolve_create(&CreateRequest::default(), &Settings::default());
    assert_eq!(resolved.options, CreateOptions::default());
    assert_eq!(resolved.destination, Destination::Ask);
    assert_eq!(resolved.password, PasswordPolicy::None);
    assert!(resolved.after.is_empty());
    assert!(
        resolved
            .values
            .iter()
            .all(|value| value.from == Origin::Default)
    );
    let archive = full("notes.zip");
    let unused = ExtractPreset::default();
    let request = ExtractRequest {
        preset: None,
        ..extract(&unused, &archive)
    };
    let resolved = resolve_extract(&request, &Settings::default());
    assert_eq!(resolved.options, ExtractionOptions::default());
}

#[test]
fn the_format_options_of_a_preset_belong_to_its_format() {
    let values = CreatePreset {
        password: None,
        encrypt_names: None,
        after: None,
        ..every_create_setting()
    };
    let request = CreateRequest {
        explicit: CreatePreset {
            format: Some(PresetFormat::SevenZip),
            ..CreatePreset::default()
        },
        ..create(&values, &[])
    };
    let resolved = resolve_create(&request, &Settings::default());
    assert_eq!(resolved.static_problems, []);
    assert_eq!(
        from(&resolved.values, PresetSetting::Level),
        (json!(5), Origin::Default)
    );
    // The filter is not an option of the format.
    assert_eq!(resolved.filter, values.filter);

    // 7z takes the password and solid blocks of a RAR preset.
    let values = every_create_setting();
    let request = CreateRequest {
        explicit: request.explicit.clone(),
        ..create(&values, &[])
    };
    let resolved = resolve_create(&request, &Settings::default());
    assert_eq!(resolved.static_problems, []);

    // A password is not dropped without a word by a format without one.
    let tar = CreatePreset {
        format: Some(PresetFormat::Tar(None)),
        ..CreatePreset::default()
    };
    let request = CreateRequest {
        explicit: tar.clone(),
        ..create(&values, &[])
    };
    let resolved = resolve_create(&request, &Settings::default());
    let reason = problem_at(&resolved.static_problems, PresetSetting::Password);
    assert!(reason.contains("TAR"), "{reason}");

    // An option given for this operation is not dropped either.
    let request = CreateRequest {
        explicit: CreatePreset {
            solid: Some(true),
            ..tar
        },
        ..CreateRequest::default()
    };
    let resolved = resolve_create(&request, &Settings::default());
    problem_at(&resolved.static_problems, PresetSetting::Solid);
}

#[test]
fn stored_and_a_level_follow_the_choice_for_the_operation() {
    let stored = CreatePreset {
        compression: Some(ZipCompression::Stored),
        ..CreatePreset::default()
    };
    let level = CreatePreset {
        level: Some(PresetLevel::Number(3)),
        ..CreatePreset::default()
    };
    for (explicit, values, expected) in [
        (
            level.clone(),
            &stored,
            CreateCompression::Deflate { level: 3 },
        ),
        (stored.clone(), &level, CreateCompression::Stored),
    ] {
        let request = CreateRequest {
            explicit,
            ..create(values, &[])
        };
        let resolved = resolve_create(&request, &Settings::default());
        assert_eq!(resolved.options.compression, expected);
        assert_eq!(resolved.static_problems, []);
    }
    let both = CreatePreset {
        compression: Some(ZipCompression::Stored),
        ..level
    };
    let resolved = resolve_create(&create(&both, &[]), &Settings::default());
    problem_at(&resolved.static_problems, PresetSetting::Level);
}

#[test]
fn a_setting_that_cannot_be_used_is_named_before_the_work() {
    let rar5 = Some(PresetFormat::Rar(RarVersion::Rar5));
    let rar4 = Some(PresetFormat::Rar(RarVersion::Rar4));
    let empty = CreatePreset::default;
    for (values, setting, reason) in [
        (
            CreatePreset {
                format: Some(PresetFormat::Stream(StreamFormat::Compress)),
                ..empty()
            },
            PresetSetting::Format,
            "does not write",
        ),
        (
            CreatePreset {
                level: Some(PresetLevel::Number(0)),
                ..empty()
            },
            PresetSetting::Level,
            "levels 1 to 9",
        ),
        // 6 is what Smallest is inside ArcForge, not a level of RAR.
        (
            CreatePreset {
                format: rar5,
                level: Some(PresetLevel::Number(6)),
                ..empty()
            },
            PresetSetting::Level,
            "levels 0 to 5",
        ),
        (
            CreatePreset {
                format: rar4,
                level: Some(PresetLevel::Smallest),
                ..empty()
            },
            PresetSetting::Level,
            "only RAR 5",
        ),
        (
            CreatePreset {
                format: Some(PresetFormat::Tar(None)),
                level: Some(PresetLevel::Number(6)),
                ..empty()
            },
            PresetSetting::Level,
            "no level",
        ),
        (
            CreatePreset {
                volume_size: Some(1 << 10),
                ..empty()
            },
            PresetSetting::VolumeSize,
            "at least 64 KiB",
        ),
        (
            CreatePreset {
                volume_size: Some(5 << 30),
                ..empty()
            },
            PresetSetting::VolumeSize,
            "numbered parts",
        ),
        (
            CreatePreset {
                volume_kind: Some(VolumeKind::Numbered),
                ..empty()
            },
            PresetSetting::VolumeKind,
            "need a volume size",
        ),
        (
            CreatePreset {
                format: Some(PresetFormat::SevenZip),
                volume_size: Some(1 << 20),
                volume_kind: Some(VolumeKind::Native),
                ..empty()
            },
            PresetSetting::VolumeKind,
            "option of ZIP",
        ),
        (
            CreatePreset {
                format: rar5,
                volume_size: Some(0),
                ..empty()
            },
            PresetSetting::VolumeSize,
            "at least one byte",
        ),
        (
            CreatePreset {
                format: rar5,
                recovery_record: Some(101),
                ..empty()
            },
            PresetSetting::RecoveryRecord,
            "recovery record",
        ),
        (
            CreatePreset {
                format: rar5,
                recovery_volumes: Some(RarRecoveryVolumes::Count(1)),
                ..empty()
            },
            PresetSetting::RecoveryVolumes,
            "volume",
        ),
        (
            CreatePreset {
                format: rar4,
                volume_size: Some(1 << 20),
                password: Some(PasswordPolicy::Ask),
                ..empty()
            },
            PresetSetting::VolumeSize,
            "RAR 5",
        ),
        (
            CreatePreset {
                format: rar5,
                outputs: Some(CreateOutputs::Each),
                ..empty()
            },
            PresetSetting::Outputs,
            "RAR 5",
        ),
        (
            CreatePreset {
                format: Some(PresetFormat::Tar(None)),
                password: Some(PasswordPolicy::Ask),
                ..empty()
            },
            PresetSetting::Password,
            "only into ZIP, RAR and 7z archives",
        ),
        (
            CreatePreset {
                password: Some(PasswordPolicy::Ask),
                encrypt_names: Some(true),
                ..empty()
            },
            PresetSetting::EncryptNames,
            "cannot hide the names",
        ),
        (
            CreatePreset {
                format: rar5,
                encrypt_names: Some(true),
                ..empty()
            },
            PresetSetting::EncryptNames,
            "needs a password",
        ),
    ] {
        let resolved = resolve_create(&create(&values, &[]), &Settings::default());
        let problems = resolved.problems(Some(StoreKind::SecretService));
        let said = problem_at(&problems, setting);
        assert!(said.contains(reason), "{setting:?}: {said}");
        assert!(!said.ends_with('.'), "{said}");
    }

    let archive = full("notes.zip");
    for (values, setting) in [
        (
            ExtractPreset {
                existing_files: Some(ConflictChoice::Merge),
                ..ExtractPreset::default()
            },
            PresetSetting::ExistingFiles,
        ),
        (
            ExtractPreset {
                existing_folders: Some(ConflictChoice::Replace),
                ..ExtractPreset::default()
            },
            PresetSetting::ExistingFolders,
        ),
    ] {
        let resolved = resolve_extract(&extract(&values, &archive), &Settings::default());
        problem_at(&resolved.problems(None), setting);
    }
    let values = ExtractPreset {
        apple_double: Some(AppleDoublePolicy::Always(AppleDoubleChoice::Apply)),
        ..ExtractPreset::default()
    };
    let resolved = resolve_extract(&extract(&values, &archive), &Settings::default());
    assert_eq!(
        resolved.problems(None).is_empty(),
        AppleDoubleChoice::Apply.is_available()
    );
}

/// A preset may ask what happens to the macOS metadata (#1108). The plan
/// says so and has the default of the system for a host that cannot ask.
/// Only such a preset has version 3, which an older ArcForge keeps as it is.
#[test]
fn a_preset_can_ask_about_macos_metadata() {
    let archive = full("photos.zip");
    let asks = ExtractPreset {
        apple_double: Some(AppleDoublePolicy::Ask),
        ..ExtractPreset::default()
    };
    let stored = json!({"version": 3, "kind": "extract", "apple_double": "ask"});
    assert_eq!(Preset::Extract(asks.clone()).to_value(), stored);
    assert_eq!(
        Preset::from_value(&stored).unwrap(),
        Preset::Extract(asks.clone())
    );
    let older = json!({"version": 1, "kind": "extract", "apple_double": "ask"});
    assert!(
        Preset::from_value(&older)
            .unwrap_err()
            .to_string()
            .contains("version 3")
    );

    let value = |plan: &ResolvedExtract| {
        let setting = PresetSetting::AppleDouble;
        let value = plan.values.iter().find(|value| value.setting == setting);
        value
            .map(|value| (value.value.clone(), value.text.clone(), value.from))
            .unwrap()
    };
    let plan = resolve_extract(&extract(&asks, &archive), &Settings::default());
    assert!(plan.ask_apple_double);
    assert_eq!(plan.options.apple_double, AppleDoubleChoice::default());
    assert_eq!(value(&plan), (json!("ask"), "Ask".into(), Origin::Preset));

    // The settings ask, unless the preset or an option says what to do.
    let mut settings = Settings::default();
    settings.set_apple_double(AppleDoublePolicy::Ask);
    let silent = ExtractPreset::default();
    let plan = resolve_extract(&extract(&silent, &archive), &settings);
    assert!(plan.ask_apple_double);
    assert_eq!(value(&plan), (json!("ask"), "Ask".into(), Origin::Settings));
    let keeps = ExtractPreset {
        apple_double: Some(AppleDoublePolicy::Always(AppleDoubleChoice::Keep)),
        ..ExtractPreset::default()
    };
    let plan = resolve_extract(&extract(&keeps, &archive), &settings);
    assert!(!plan.ask_apple_double);
    assert_eq!(plan.options.apple_double, AppleDoubleChoice::Keep);
    let mut request = extract(&asks, &archive);
    request.explicit.apple_double = keeps.apple_double;
    let plan = resolve_extract(&request, &settings);
    assert!(!plan.ask_apple_double);
    assert_eq!(plan.options.apple_double, AppleDoubleChoice::Keep);
}

/// Reading a preset refuses such rules; an editor can still put them
/// together.
#[test]
fn a_filter_that_cannot_run_is_named() {
    let values = CreatePreset {
        filter: Some(FilterRules::new(
            FilterRule::Name(TextRule {
                test: TextTest::Regex,
                value: "(".into(),
                match_case: false,
            }),
            None,
        )),
        ..CreatePreset::default()
    };
    let resolved = resolve_create(&create(&values, &[]), &Settings::default());
    problem_at(&resolved.problems(None), PresetSetting::Filter);
}

#[test]
fn a_folder_that_is_gone_and_a_store_that_is_missing_are_named() {
    let folder = full(&format!("arcforge-preset-gone-{}", std::process::id()));
    let values = CreatePreset {
        format: Some(PresetFormat::Rar(RarVersion::Rar5)),
        destination: Some(DestinationPolicy::Folder(folder.clone())),
        password: every_create_setting().password,
        ..CreatePreset::default()
    };
    let inputs = [full("work/notes.txt")];
    let resolved = resolve_create(&create(&values, &inputs), &Settings::default());
    assert_eq!(
        resolved.destination,
        Destination::Path(folder.join("notes.txt.rar"))
    );
    let problems = resolved.problems(None);
    assert!(problem_at(&problems, PresetSetting::Destination).contains("not there"));
    assert!(problem_at(&problems, PresetSetting::Password).contains("credential store"));

    std::fs::create_dir(&folder).unwrap();
    let here = resolved.problems(Some(StoreKind::Keychain));
    std::fs::remove_dir(&folder).unwrap();
    assert_eq!(here, []);

    // Its message has the folder as the system writes it (#794).
    let missing = full("arcforge-no-such-folder").join("inside");
    let values = CreatePreset {
        destination: Some(DestinationPolicy::Folder(missing.clone())),
        ..CreatePreset::default()
    };
    let resolved = resolve_create(&create(&values, &inputs), &Settings::default());
    let problems = resolved.problems(None);
    let said = problem_at(&problems, PresetSetting::Destination);
    assert!(said.contains(&format!("“{}”", missing.display())), "{said}");

    // A path of another system, or one that depends on the current folder.
    let values = CreatePreset {
        destination: Some(DestinationPolicy::Folder("../../etc".into())),
        ..CreatePreset::default()
    };
    let resolved = resolve_create(&create(&values, &inputs), &Settings::default());
    assert!(
        problem_at(&resolved.problems(None), PresetSetting::Destination)
            .contains("not a full path")
    );

    // The folder is not used when the path is given for this operation.
    let request = CreateRequest {
        path: Some(full("out.zip")),
        ..create(&values, &inputs)
    };
    let resolved = resolve_create(&request, &Settings::default());
    assert_eq!(resolved.destination, Destination::Path(full("out.zip")));
    assert_eq!(resolved.problems(None), []);
    assert_eq!(
        from(&resolved.values, PresetSetting::Destination).1,
        Origin::Option
    );
}

#[test]
fn a_destination_beside_the_source_gets_the_name_the_desktop_proposes() {
    let beside = CreatePreset {
        destination: Some(DestinationPolicy::Beside),
        ..CreatePreset::default()
    };
    let work = full("work");
    let notes = work.join("notes.txt");
    let more = work.join("more");
    let far = full("other").join("far.txt");
    for (inputs, outputs, expected) in [
        (vec![notes.clone()], None, work.join("notes.txt.zip")),
        (
            vec![notes.clone(), more.clone()],
            None,
            work.join("work.zip"),
        ),
        (vec![notes.clone(), far], None, work.join("Archive.zip")),
        (vec![notes, more], Some(CreateOutputs::Each), work.clone()),
    ] {
        let values = CreatePreset {
            outputs,
            ..beside.clone()
        };
        let resolved = resolve_create(&create(&values, &inputs), &Settings::default());
        assert_eq!(resolved.destination, Destination::Path(expected));
    }
    let values = ExtractPreset {
        destination: Some(DestinationPolicy::Beside),
        ..ExtractPreset::default()
    };
    let archive = work.join("backup.zip");
    let mut request = extract(&values, &archive);
    let resolved = resolve_extract(&request, &Settings::default());
    assert_eq!(
        resolved.destination,
        Destination::Path(work.join("backup-extracted"))
    );
    request.explicit.placement = Some(Placement::ExistingDirectory);
    let resolved = resolve_extract(&request, &Settings::default());
    assert_eq!(resolved.destination, Destination::Path(work));
}

#[test]
fn programs_of_a_preset_wait_for_approval_and_typed_ones_do_not() {
    let values = every_create_setting();
    let mut request = create(&values, &[]);
    let programs = values.after.clone().unwrap().programs;
    let resolved = resolve_create(&request, &Settings::default());
    assert_eq!(resolved.unapproved_programs, programs);
    let shown = from(&resolved.values, PresetSetting::After);
    assert_eq!(shown.1, Origin::Preset);
    assert_eq!(shown.0["sources"]["action"], "trash");
    assert_eq!(
        resolved.to_json()["unapproved_programs"][0]["arguments"][0],
        "{archive}"
    );

    request.preset.as_mut().unwrap().programs_approved = true;
    let resolved = resolve_create(&request, &Settings::default());
    assert_eq!(resolved.unapproved_programs, []);

    request.preset.as_mut().unwrap().programs_approved = false;
    request.explicit.after = Some(PostActionPlan {
        programs: programs.clone(),
        ..PostActionPlan::default()
    });
    let resolved = resolve_create(&request, &Settings::default());
    assert_eq!(resolved.unapproved_programs, []);
    assert_eq!(resolved.after.programs, programs);
    // One plan replaces the other whole: the trash was the preset's choice.
    assert_eq!(resolved.after.sources, SourceAction::Keep);
}

#[test]
fn a_password_given_for_the_operation_is_shown_without_its_text() {
    let values = CreatePreset {
        encrypt_names: Some(true),
        ..every_create_setting()
    };
    let request = CreateRequest {
        password_given: true,
        ..create(&values, &[])
    };
    let resolved = resolve_create(&request, &Settings::default());
    assert_eq!(resolved.password, PasswordPolicy::Ask);
    assert!(resolved.encrypt_names);
    assert_eq!(
        from(&resolved.values, PresetSetting::Password),
        (json!({"use": "given"}), Origin::Option)
    );
    // No password for this operation: the names are not a problem then.
    let request = CreateRequest {
        explicit: CreatePreset {
            password: Some(PasswordPolicy::None),
            ..CreatePreset::default()
        },
        ..create(&values, &[])
    };
    let resolved = resolve_create(&request, &Settings::default());
    assert!(!resolved.encrypt_names);
    assert!(
        resolved
            .static_problems
            .iter()
            .all(|problem| problem.setting != PresetSetting::EncryptNames)
    );
}

#[test]
fn a_summary_has_what_the_preset_sets_and_nothing_else() {
    let text = |preset: &Preset, setting: PresetSetting| {
        preset
            .summary()
            .into_iter()
            .find(|value| value.setting == setting)
            .map(|value| value.text)
    };
    assert_eq!(Preset::Create(CreatePreset::default()).summary(), []);
    assert_eq!(Preset::Extract(ExtractPreset::default()).summary(), []);
    let create = Preset::Create(every_create_setting());
    // Windows shows its separator once (#794).
    assert_eq!(
        text(&create, PresetSetting::Destination).unwrap(),
        full("backup").to_string_lossy()
    );
    assert_eq!(
        text(&create, PresetSetting::Level).as_deref(),
        Some("Smallest")
    );
    let extract = Preset::Extract(every_extract_setting());
    assert_eq!(
        text(&extract, PresetSetting::Destination).as_deref(),
        Some("Beside the archive")
    );
    assert_eq!(extract.summary().len(), 12);
    let mut moves = every_extract_setting();
    if let Some(after) = &mut moves.after {
        after.sources = SourceAction::Move {
            folder: full("done"),
        };
    }
    let after = text(&Preset::Extract(moves), PresetSetting::After).unwrap();
    assert!(after.starts_with("Move the archive to “"), "{after}");
}

#[test]
fn a_file_gives_back_its_presets() {
    let mut settings = Settings::default();
    let mut presets = settings.presets();
    for (name, preset) in [
        ("Release", Preset::Create(every_create_setting())),
        ("Inbox", Preset::Extract(every_extract_setting())),
    ] {
        presets.add(name, preset).unwrap();
    }
    settings.set_presets(&presets);
    let presets = settings.presets();
    let items: Vec<_> = presets.items().iter().collect();
    let text = PresetFile::export(&items).unwrap();
    let read = PresetFile::from_json(text.as_bytes()).unwrap();
    assert_eq!(
        read.presets,
        [
            NamedPreset {
                name: "Release".into(),
                preset: Preset::Create(every_create_setting()),
            },
            NamedPreset {
                name: "Inbox".into(),
                preset: Preset::Extract(every_extract_setting()),
            },
        ]
    );
    // What belongs to this computer is not in the file.
    for item in &items {
        assert!(!text.contains(&item.id));
    }
}

/// People copy the example.
#[test]
fn the_example_in_the_docs_is_a_preset_file_that_works() {
    let docs = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/presets.md"
    ));
    let (_, example) = docs.split_once("```json").unwrap();
    let (example, _) = example.split_once("```").unwrap();
    let file = PresetFile::from_json(example.as_bytes()).unwrap();
    let Preset::Create(values) = &file.presets[0].preset else {
        panic!("the example creates");
    };
    let resolved = resolve_create(&create(values, &[]), &Settings::default());
    assert_eq!(resolved.static_problems, []);
}

#[test]
fn a_file_that_is_no_preset_file_is_refused_whole() {
    let good = json!({"name": "Good", "preset": {"version": 1, "kind": "create"}});
    for (text, reason) in [
        ("".to_owned(), "not a preset"),
        ("{\"version\":1,\"presets\":[".to_owned(), "not a preset"),
        ("[]".to_owned(), "version"),
        (json!({"version": 1}).to_string(), "no presets"),
        (
            json!({"version": 1, "presets": []}).to_string(),
            "no presets",
        ),
        (
            json!({"version": 1, "presets": [good], "run": "x"}).to_string(),
            "run",
        ),
        (
            json!({"version": 7, "sets": {}}).to_string(),
            "newer ArcForge",
        ),
        (
            json!({"version": 1, "presets": [good, {"name": " ", "preset": {}}]}).to_string(),
            "preset 2",
        ),
        (
            json!({"version": 1, "presets": [good, {
                "name": "Secret",
                "preset": {"version": 1, "kind": "create", "password": SECRET},
            }]})
            .to_string(),
            "preset 2 (“Secret”)",
        ),
        (
            json!({"version": 1, "presets": [good, {
                "name": "Later",
                "preset": {"version": 5, "kind": "create"},
            }]})
            .to_string(),
            "newer ArcForge",
        ),
        (
            json!({"version": 1, "presets": vec![good.clone(); 101]}).to_string(),
            "at most 100",
        ),
        (
            json!({"version": 1, "presets": [{"name": "x".repeat(201), "preset": {}}]}).to_string(),
            "longer than",
        ),
        (" ".repeat(MAX_PRESET_FILE_BYTES + 1), "at most 1024 KiB"),
    ] {
        let error = PresetFile::from_json(text.as_bytes()).unwrap_err();
        let said = error.to_string();
        assert!(said.contains(reason), "{reason}: {said}");
        assert!(!said.contains(SECRET), "{said}");
    }
    // Nesting that would end the stack of a reader without a limit.
    let deep = format!(
        "{{\"version\":1,\"presets\":{}{}}}",
        "[".repeat(100_000),
        "]".repeat(100_000)
    );
    assert!(PresetFile::from_json(deep.as_bytes()).is_err());
}

/// What `afc create` and `afc convert` write when nothing names a format.
#[test]
fn the_name_of_a_new_archive_says_its_format() {
    let said = |name: &str| PresetFormat::of_file_name(Path::new(name)).map(PresetFormat::name);
    for (name, format) in [
        ("photos.zip", "zip"),
        ("PHOTOS.ZIP", "zip"),
        ("a.b.7z", "7z"),
        ("set.cab", "cab"),
        ("set.rar", "rar"),
        ("set.part1.rar", "rar"),
        ("src.tar", "tar"),
        ("src.tar.gz", "tar.gz"),
        ("src.TAR.GZ", "tar.gz"),
        ("src.tgz", "tar.gz"),
        ("src.tbz2", "tar.bz2"),
        ("src.txz", "tar.xz"),
        ("src.tar.zst", "tar.zst"),
        ("notes.gz", "gzip"),
        ("notes.txt.xz", "xz"),
        // A folder in front of the name says nothing about it.
        ("old.tar/notes.gz", "gzip"),
    ] {
        assert_eq!(said(name).as_deref(), Some(format), "{name}");
    }
    for name in [
        "photos",
        ".zip",
        "photos.",
        "photos.jar",
        "photos.2026",
        ".",
    ] {
        assert_eq!(said(name), None, "{name}");
    }
    // A format that is only read is known too, and is not written.
    let compress = PresetFormat::of_file_name(Path::new("src.tar.Z")).unwrap();
    assert!(!compress.writes());
    // Each format that can be written has a name that says it, except RAR 4.
    for format in PresetFormat::writable() {
        let named = said(&format!("reports.{}", format.extension())).unwrap();
        let expected = if format.name() == "rar4" {
            "rar".to_owned()
        } else {
            format.name()
        };
        assert_eq!(named, expected);
    }
}

/// A name that is not UTF-8 still has its suffix.
#[cfg(unix)]
#[test]
fn a_name_that_is_not_utf8_says_its_format() {
    use std::os::unix::ffi::OsStrExt as _;
    let name = std::ffi::OsStr::from_bytes(b"caf\xe9.tar.gz");
    assert_eq!(
        PresetFormat::of_file_name(Path::new(name)).map(PresetFormat::name),
        Some("tar.gz".into())
    );
}

#[test]
fn a_suffix_of_another_format_is_noticed_and_one_of_no_format_is_not() {
    let wrong = |format: &str, name: &str| {
        PresetFormat::parse(format)
            .unwrap()
            .suffix_of_another(Path::new(name))
    };
    for (format, name) in [
        ("rar", "reports.zip"),
        ("rar4", "reports.7z"),
        ("zip", "reports.rar"),
        ("7z", "reports.ZIP"),
        ("tar", "reports.tar.gz"),
        ("tar", "reports.tgz"),
        ("tar.gz", "reports.tar"),
        ("tar.gz", "reports.tar.xz"),
        ("gzip", "notes.txt.bz2"),
    ] {
        let suffix = name.rsplit_once('.').unwrap().1;
        assert_eq!(
            wrong(format, name).as_deref(),
            Some(suffix),
            "{format} {name}"
        );
    }
    for (format, name) in [
        ("zip", "reports"),
        ("zip", ".rar"),
        ("zip", "reports.jar"),
        ("zip", "reports.2026"),
        ("rar", "reports.cbr"),
        ("rar", "reports.part1.rar"),
        ("rar4", "reports.RAR"),
        ("tar.gz", "reports.tgz"),
        ("tar.gz", "reports.gz"),
        ("gzip", "notes.tar.gz"),
        ("bzip2", "notes.txt.bz"),
    ] {
        assert_eq!(wrong(format, name), None, "{format} {name}");
    }
    // The suffix each format gives a new file is its own.
    for format in PresetFormat::all() {
        let name = format!("reports.{}", format.extension());
        assert_eq!(format.suffix_of_another(Path::new(&name)), None, "{name}");
    }
}

#[test]
fn compression_controls_preserve_solid_for_a_saved_creation() {
    use crate::archive::sevenz::SevenZipWriteOptions;
    let original = CreateOptions {
        format: CreateFormat::SevenZip(SevenZipWriteOptions {
            solid: true,
            ..SevenZipWriteOptions::default()
        }),
        ..Default::default()
    };
    let saved = CreatePreset::of(&original);
    let restored = resolve_create(&create(&saved, &[]), &Settings::default());
    assert_eq!(restored.options, original);
}

#[test]
fn compression_controls_round_trip_and_follow_explicit_choices() {
    use crate::archive::WriterControl::{Fixed, Selectable, Unavailable};
    let values = CreatePreset {
        format: Some(PresetFormat::SevenZip),
        solid: Some(true),
        dictionary_size: Some(64 * 1024),
        threads: Some(2),
        solid_block_size: Some(1_500_001),
        ..Default::default()
    };
    let preset = Preset::Create(values.clone());
    assert_eq!(Preset::from_value(&preset.to_value()), Ok(preset));
    let settings = Settings::default();
    let mut request = create(&values, &[]);
    request.explicit.threads = Some(3);
    let r = resolve_create(&request, &settings);
    assert_eq!(r.static_problems, []);
    assert_eq!(
        from(&r.values, PresetSetting::Threads),
        (json!(3), Origin::Option)
    );
    assert_eq!(
        from(&r.values, PresetSetting::DictionarySize),
        (json!(65536), Origin::Preset)
    );
    assert_eq!(
        from(&r.values, PresetSetting::SolidBlockSize),
        (json!(1500001), Origin::Preset)
    );
    let plan = r.options.compression_plan().unwrap();
    assert_eq!(plan.dictionary_bytes, Selectable(65536));
    assert_eq!(plan.threads, Selectable(3));
    assert_eq!(plan.solid_block_bytes, Selectable(1500001));
    assert!(matches!(plan.volume_bytes, Unavailable(_)));
    assert!(plan.encoder_memory_bytes.unwrap() > 3 * 65536);

    request.explicit = CreatePreset {
        format: Some(PresetFormat::Zip),
        ..Default::default()
    };
    let zip = resolve_create(&request, &settings);
    assert_eq!(zip.static_problems, []);
    assert_eq!(zip.options, CreateOptions::default());
    let plan = zip.options.compression_plan().unwrap();
    assert_eq!(plan.threads, Fixed(1));
    assert_eq!(plan.dictionary_bytes, Fixed(32 * 1024));
    assert!(matches!(plan.solid_block_bytes, Unavailable(_)));
    assert!(matches!(plan.volume_bytes, Unavailable(_)));
}

#[test]
fn compression_controls_reject_values_the_writer_cannot_apply() {
    use PresetSetting as S;
    let settings = Settings::default();
    let check = |values: CreatePreset, setting| {
        let r = resolve_create(&create(&values, &[]), &settings);
        assert!(!problem_at(&r.static_problems, setting).is_empty());
    };
    let seven = CreatePreset {
        format: Some(PresetFormat::SevenZip),
        ..Default::default()
    };
    for n in [0, 4095, 4097, 32 << 20, u64::MAX] {
        check(
            CreatePreset {
                dictionary_size: Some(n),
                ..seven.clone()
            },
            S::DictionarySize,
        );
    }
    for n in [0, 5, 255] {
        check(
            CreatePreset {
                threads: Some(n),
                ..seven.clone()
            },
            S::Threads,
        );
    }
    for n in [0, (256 << 20) + 1, u64::MAX] {
        check(
            CreatePreset {
                solid: Some(true),
                solid_block_size: Some(n),
                ..seven.clone()
            },
            S::SolidBlockSize,
        );
    }
    check(
        CreatePreset {
            solid_block_size: Some(4096),
            ..seven.clone()
        },
        S::SolidBlockSize,
    );
    check(
        CreatePreset {
            level: Some(PresetLevel::Number(0)),
            dictionary_size: Some(4096),
            ..seven.clone()
        },
        S::DictionarySize,
    );
    check(
        CreatePreset {
            level: Some(PresetLevel::Number(0)),
            threads: Some(2),
            ..seven.clone()
        },
        S::Threads,
    );
    check(
        CreatePreset {
            dictionary_size: Some(4096),
            ..Default::default()
        },
        S::DictionarySize,
    );
    check(
        CreatePreset {
            threads: Some(2),
            ..Default::default()
        },
        S::Threads,
    );
    check(
        CreatePreset {
            solid_block_size: Some(4096),
            ..Default::default()
        },
        S::SolidBlockSize,
    );
}

#[test]
fn a_name_pattern_covers_one_input_several_and_the_selected_folder() {
    let saved = json!({
        "version": 2, "kind": "create", "format": "7z",
        "name_pattern": "Weekly-{name}-final",
        "destination": {"place": "beside"}
    });
    let preset = Preset::from_value(&saved).unwrap();
    assert_eq!(preset.to_value(), saved);
    let Preset::Create(values) = preset else {
        unreachable!()
    };
    let folder = full("Reports");
    let inputs = [folder.join("café.txt"), folder.join("week.txt")];
    let settings = Settings::default();
    let one = resolve_create(&create(&values, &inputs[..1]), &settings);
    assert_eq!(
        one.destination,
        Destination::Path(folder.join("Weekly-café.txt-final.7z"))
    );
    assert!(one.static_problems().is_empty());
    let many = resolve_create(&create(&values, &inputs), &settings);
    assert_eq!(
        many.destination,
        Destination::Path(folder.join("Weekly-Reports-final.7z"))
    );
    let mut request = create(&values, &inputs);
    request.path = Some(full("Chosen.7z"));
    let chosen = resolve_create(&request, &settings);
    assert_eq!(chosen.destination, Destination::Path(full("Chosen.7z")));
    let legacy = json!({"version":1,"kind":"create","format":"7z"});
    assert_eq!(Preset::from_value(&legacy).unwrap().to_value(), legacy);
}

#[test]
fn a_name_pattern_never_writes_a_path_or_exceeds_one_portable_component() {
    let value = |text: &str| json!({"version":2,"kind":"create","name_pattern":text});
    for text in [
        "",
        "ambiguous",
        "{name}-{name}",
        "{other}-{name}",
        "/{name}",
        "../{name}",
        r"..\{name}",
        "C:{name}",
        "{name} ",
        "{name}.",
        "NUL.{name}",
        "{name}\n",
        "bad\u{202e}{name}",
        "{name}*",
    ] {
        assert!(Preset::from_value(&value(text)).is_err(), "{text:?}");
    }
    let mut older = value("Weekly-{name}");
    older["version"] = json!(1);
    assert!(Preset::from_value(&older).is_err());
    let Preset::Create(values) = Preset::from_value(&value("Weekly-{name}")).unwrap() else {
        unreachable!()
    };
    let inputs = [full(&"a".repeat(250))];
    let request = create(&values, &inputs);
    let plan = resolve_create(&request, &Settings::default());
    assert!(!plan.static_problems().is_empty());
    assert_eq!(plan.destination, Destination::Ask);
}

#[test]
fn a_name_pattern_checks_a_real_fallback_stem_only_after_source_selection() {
    let values = CreatePreset {
        format: Some(PresetFormat::Zip),
        name_pattern: Some(NamePattern::parse(&format!("{}{{name}}", "a".repeat(245))).unwrap()),
        ..Default::default()
    };
    let settings = Settings::default();
    let preflight = resolve_create(&create(&values, &[]), &settings);
    assert!(preflight.suggested_name.is_none());
    assert!(preflight.static_problems().is_empty());
    let sources = [full("One").join("a"), full("Two").join("b")];
    let cross_folder = resolve_create(&create(&values, &sources), &settings);
    assert!(
        cross_folder
            .static_problems()
            .iter()
            .any(|issue| issue.setting == PresetSetting::NamePattern)
    );
    assert_eq!(cross_folder.destination, Destination::Ask);
}

/// The volumes of a preset for each format, and what an older ArcForge made
/// of them: a preset for RAR stays one it reads, any other has the version
/// that says it is too new.
#[test]
fn a_preset_writes_every_format_in_volumes() {
    let resolved = |values: &CreatePreset| {
        let resolved = resolve_create(&create(values, &[]), &Settings::default());
        assert!(
            resolved.static_problems().is_empty(),
            "{:?}",
            resolved.static_problems()
        );
        resolved
    };
    let size = 100_000_000;
    let of = |kind| Some(VolumeOptions { size, kind });
    for (format, volume_kind, version, volumes) in [
        (None, None, 4, of(VolumeKind::Native)),
        (
            Some(PresetFormat::Zip),
            Some(VolumeKind::Numbered),
            4,
            of(VolumeKind::Numbered),
        ),
        (
            Some(PresetFormat::SevenZip),
            None,
            4,
            of(VolumeKind::Numbered),
        ),
        (
            Some(PresetFormat::Tar(None)),
            None,
            4,
            of(VolumeKind::Numbered),
        ),
        (
            Some(PresetFormat::Rar(RarVersion::Rar5)),
            None,
            1,
            of(VolumeKind::Native),
        ),
    ] {
        let values = CreatePreset {
            format,
            volume_size: Some(size),
            volume_kind,
            ..CreatePreset::default()
        };
        let stored = Preset::Create(values.clone()).to_value();
        assert_eq!(stored["version"], version, "{stored}");
        assert_eq!(
            Preset::from_value(&stored),
            Ok(Preset::Create(values.clone()))
        );
        let plan = resolved(&values);
        assert_eq!(plan.options.volumes(), volumes, "{stored}");
        let of_options = CreatePreset::of(&plan.options);
        assert_eq!(of_options.volume_size, Some(size));
        assert_eq!(
            of_options.volume_kind.is_some(),
            format.unwrap_or_default() == PresetFormat::Zip
        );
        let shown = |setting| {
            plan.values
                .iter()
                .find(|value| value.setting == setting)
                .map(|value| value.text.clone())
        };
        assert_eq!(shown(PresetSetting::VolumeSize).as_deref(), Some("100 MB"));
    }
    // A preset from before has no word of the kind.
    let old = json!({"version": 1, "kind": "create", "format": "rar", "volume_size": 5000});
    let Ok(Preset::Create(values)) = Preset::from_value(&old) else {
        panic!("an old preset is read");
    };
    assert_eq!(
        resolved(&values)
            .options
            .volumes()
            .map(|volumes| volumes.size),
        Some(5000)
    );
    // Another format for one operation does not take the size along.
    let mut request = create(&values, &[]);
    request.explicit.format = Some(PresetFormat::Zip);
    let other = resolve_create(&request, &Settings::default());
    assert_eq!(other.options.volumes(), None);
}
