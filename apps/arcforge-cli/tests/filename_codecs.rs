use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use arcforge_core::archive::{FilenameChoice, FilenameEncoding, FilenamePolicy};
use serde_json::{Value, json};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let directory =
            std::env::temp_dir().join(format!("arcforge-codecs-{}-{number}", std::process::id()));
        fs::create_dir(&directory).expect("isolated codec fixture directory");
        let hex: String = include_str!("../../../tests/fixtures/python-zipfile.hex")
            .split_whitespace()
            .collect();
        let mut bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|offset| u8::from_str_radix(&hex[offset..offset + 2], 16).unwrap())
            .collect();
        // Change only the two equal-width names in independently generated headers.
        // The first record has no EFS flag, filename extra or comment.
        let offsets: Vec<_> = bytes
            .windows(9)
            .enumerate()
            .filter_map(|(offset, window)| (window == b"hello.txt").then_some(offset))
            .collect();
        assert_eq!(offsets.len(), 2);
        for offset in offsets {
            bytes[offset..offset + 9].copy_from_slice(b"hell\x9b.txt");
        }
        fs::write(directory.join("legacy.zip"), bytes).unwrap();
        Self(directory)
    }

    fn path(&self) -> PathBuf {
        self.0.join("legacy.zip")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn cp850_cli_interpretation_is_locale_independent_and_does_not_recode_payloads() {
    let fixture = Fixture::new();
    let original = fs::read(fixture.path()).unwrap();
    for locale in ["C", "C.UTF-8", "tr_TR.UTF-8"] {
        for alias in [
            "cp850",
            "ibm850",
            "IBM850",
            "850",
            "csPC850Multilingual",
            "CSPC850MULTILINGUAL",
        ] {
            let output = Command::new(env!("CARGO_BIN_EXE_afc"))
                .args(["list", "--json", "--filename-encoding", alias])
                .arg(fixture.path())
                .env("LC_ALL", locale)
                .env("LANG", locale)
                .env_remove("DISPLAY")
                .env_remove("WAYLAND_DISPLAY")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(output.stderr.is_empty());
            let listing: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(
                listing["data"]["entries"][0]["name"]["display"],
                "hellø.txt"
            );
            assert_eq!(listing["data"]["entries"][0]["name"]["encoding"], "cp850");
            assert_eq!(
                listing["data"]["entries"][0]["raw_name_hex"],
                "68656c6c9b2e747874"
            );
            assert_eq!(listing["data"]["policy"]["archive"]["encoding"], "cp850");
            assert_eq!(
                listing["data"]["entries"][1]["name"]["display"],
                "folder/Привет.txt"
            );
        }
    }
    let output = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args([
            "preview",
            "--json",
            "--entry",
            "0",
            "--filename-encoding",
            "cp850",
        ])
        .arg(fixture.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let preview: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(preview["data"]["preview"]["text"], "Hello from ArcForge.\n");
    assert_eq!(preview["data"]["preview"]["crc32_verified"], true);
    assert_eq!(fs::read(fixture.path()).unwrap(), original);
}

/// The first name of the archive is "hell" with the byte 9b, ".txt".
#[test]
fn every_new_code_page_is_accepted_by_its_name_and_its_alias() {
    let fixture = Fixture::new();
    for (number, letter) in [
        (737, "δ"),
        (775, "ø"),
        (852, "Ť"),
        (857, "ø"),
        (862, "¢"),
        (874, "\u{9b}"),
        (1250, "›"),
        (1253, "›"),
        (1254, "›"),
        (1255, "›"),
        (1256, "›"),
        (1257, "›"),
        (1258, "›"),
    ] {
        let windows = number == 874 || number > 1000;
        let names = if windows {
            [format!("windows-{number}"), format!("CP{number}")]
        } else {
            [format!("cp{number}"), format!("ibm{number}")]
        };
        for name in &names {
            let output = Command::new(env!("CARGO_BIN_EXE_afc"))
                .args(["list", "--json", "--filename-encoding", name])
                .arg(fixture.path())
                .output()
                .unwrap();
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{name}: {error}");
            let listing: Value = serde_json::from_slice(&output.stdout).unwrap();
            let found = &listing["data"]["entries"][0]["name"];
            assert_eq!(found["encoding"], names[0]);
            assert_eq!(found["display"], format!("hell{letter}.txt"), "{name}");
        }
    }
}

#[test]
fn help_and_unknown_encoding_diagnostics_use_the_selector_registry() {
    let output = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["list", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    let choices = help
        .split_once("--filename-encoding <encoding>")
        .unwrap()
        .1
        .split_once("One of ")
        .unwrap()
        .1
        .split_once('.')
        .unwrap()
        .0;
    let actual: Vec<_> = choices.split(',').map(str::trim).collect();
    let expected: Vec<_> = std::iter::once("auto")
        .chain(
            FilenameEncoding::ALL
                .iter()
                .map(|encoding| encoding.as_str()),
        )
        .collect();
    assert_eq!(actual, expected);
    for label in ["cp932", "cp936", "cp949", "cp950", "iso-8859-1", "unknown"] {
        let output = Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(["list", "missing.zip", "--filename-encoding", label])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        let message = String::from_utf8(output.stderr).unwrap();
        let (last, others) = expected.split_last().unwrap();
        assert!(
            message.contains(&format!(
                "'--filename-encoding' takes {} or {last}, not '{label}'",
                others.join(", ")
            )),
            "{message}"
        );
    }
}

#[test]
fn registry_serialization_preserves_existing_policy_names() {
    let existing = [
        (FilenameEncoding::Utf8, "utf-8"),
        (FilenameEncoding::Cp437, "cp437"),
        (FilenameEncoding::Cp866, "cp866"),
        (FilenameEncoding::Windows1251, "windows-1251"),
        (FilenameEncoding::Windows1252, "windows-1252"),
        (FilenameEncoding::Koi8R, "koi8-r"),
        (FilenameEncoding::Koi8U, "koi8-u"),
        (FilenameEncoding::ShiftJis, "shift-jis"),
        (FilenameEncoding::Gbk, "gbk"),
        (FilenameEncoding::Big5, "big5"),
        (FilenameEncoding::EucKr, "euc-kr"),
        (FilenameEncoding::Cp850, "cp850"),
        (FilenameEncoding::Cp737, "cp737"),
        (FilenameEncoding::Cp775, "cp775"),
        (FilenameEncoding::Cp852, "cp852"),
        (FilenameEncoding::Cp857, "cp857"),
        (FilenameEncoding::Cp862, "cp862"),
        (FilenameEncoding::Windows874, "windows-874"),
        (FilenameEncoding::Windows1250, "windows-1250"),
        (FilenameEncoding::Windows1253, "windows-1253"),
        (FilenameEncoding::Windows1254, "windows-1254"),
        (FilenameEncoding::Windows1255, "windows-1255"),
        (FilenameEncoding::Windows1256, "windows-1256"),
        (FilenameEncoding::Windows1257, "windows-1257"),
        (FilenameEncoding::Windows1258, "windows-1258"),
    ];
    assert_eq!(existing.len(), FilenameEncoding::ALL.len());
    for (encoding, expected) in existing {
        let policy = FilenamePolicy {
            archive: FilenameChoice {
                encoding: Some(encoding),
                recovery: false,
                ..FilenameChoice::default()
            },
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(policy).unwrap()["archive"]["encoding"],
            json!(expected)
        );
        for alias in encoding.codec().aliases {
            assert_eq!(
                serde_json::to_value(FilenameEncoding::parse(alias).unwrap()).unwrap(),
                json!(expected)
            );
        }
    }
}
