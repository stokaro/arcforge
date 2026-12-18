//! What the host refuses before anything runs.

use arcforge_plugins_research::manifest::{ModuleRecord, ProviderManifest};
use arcforge_plugins_research::pe::{self, Machine};
use serde_json::{Value, json};

fn manifest() -> Value {
    json!({
        "schema": "arcforge.provider-manifest",
        "version": 1,
        "id": "org.example.toy",
        "provider_version": "1.0.0",
        "name": "Toy archives",
        "license": "MIT",
        "protocol": {"min": 1, "max": 1},
        "formats": [{
            "id": "org.example.toy.archive",
            "name": "Toy archive",
            "extensions": ["toy"],
            "signatures": [{"offset": 0, "hex": "4146544f59310d0a"}],
            "operations": ["list", "read"],
        }],
        "programs": [{"os": "linux", "arch": "x86_64", "path": "toy", "sha256": "0".repeat(64)}],
    })
}

#[track_caller]
fn refused(pointer: &str, value: Value, reason: &str) {
    let mut manifest = manifest();
    *manifest.pointer_mut(pointer).expect("a member") = value;
    let error = ProviderManifest::parse(manifest.to_string().as_bytes()).unwrap_err();
    assert!(error.contains(reason), "{pointer}: {error}");
}

#[test]
fn a_manifest_is_checked_member_by_member() {
    assert!(ProviderManifest::parse(manifest().to_string().as_bytes()).is_ok());
    refused("/version", json!(2), "schema");
    refused("/schema", json!("arcforge.windows-module"), "schema");
    refused("/id", json!("zip"), "not a provider ID");
    refused("/id", json!("Org.Example"), "not a provider ID");
    refused("/protocol", json!({"min": 2, "max": 3}), "versions 2 to 3");
    refused("/protocol", json!({"min": 2, "max": 1}), "range is empty");
    refused("/formats", json!([]), "no format");
    refused("/formats/0/operations", json!(["read"]), "without \"list\"");
    refused(
        "/formats/0/operations",
        json!(["list", "write"]),
        "unknown variant",
    );
    refused("/formats/0/extensions", json!(["../x"]), "extension");
    refused("/formats/0/signatures/0/hex", json!("41"), "shorter than 2");
    refused(
        "/formats/0/signatures/0/offset",
        json!(511),
        "past byte 512",
    );
    refused("/programs/0/sha256", json!("00"), "SHA-256");
    let paths = [
        "../toy", "/bin/sh", "a/toy", "a\\toy", "C:toy", "toy:x", "", ".", "..", "-toy", "toy.",
    ];
    for path in paths {
        refused("/programs/0/path", json!(path), "plain file name");
    }
    let mut unknown = manifest();
    unknown["sandbox"] = json!(false);
    let error = ProviderManifest::parse(unknown.to_string().as_bytes()).unwrap_err();
    assert!(error.contains("unknown field"), "{error}");
}

/// The smallest header that names a machine.
fn library(machine: u16, characteristics: u16) -> Vec<u8> {
    let mut file = vec![0; 0x60];
    file[..2].copy_from_slice(b"MZ");
    file[0x3c] = 0x40;
    file[0x40..0x44].copy_from_slice(b"PE\0\0");
    file[0x44..0x46].copy_from_slice(&machine.to_le_bytes());
    file[0x56..0x58].copy_from_slice(&characteristics.to_le_bytes());
    file
}

#[test]
fn the_machine_of_a_module_comes_from_its_header() {
    for (number, machine) in [
        (0x014c, Machine::X86),
        (0x8664, Machine::X86_64),
        (0xaa64, Machine::Aarch64),
    ] {
        assert_eq!(pe::library_machine(&library(number, 0x2000)), Ok(machine));
    }
    assert!(pe::library_machine(&library(0x8664, 0)).is_err());
    assert!(pe::library_machine(&library(0x0200, 0x2000)).is_err());
    let whole = library(0x8664, 0x2000);
    for cut in 0..0x58 {
        assert!(pe::library_machine(&whole[..cut]).is_err(), "{cut}");
    }
    let mut outside = whole;
    outside[0x3c..0x40].fill(0xff);
    assert!(pe::library_machine(&outside).is_err());
}

#[test]
fn a_module_is_refused_when_it_changed_or_is_for_another_machine() {
    let folder = std::env::temp_dir().join(format!("arcforge-manifest-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let path = folder.join("toy.wcx64");
    std::fs::write(&path, library(0x8664, 0x2000)).unwrap();
    let record = ModuleRecord::for_module(&path, "org.example.toy-wcx", &["toy"]).unwrap();
    assert!(record.load(&folder, Machine::X86_64).is_ok());
    let error = record.load(&folder, Machine::X86).unwrap_err();
    assert!(
        error.contains("for x86_64 and the worker for x86"),
        "{error}"
    );
    let other = ModuleRecord {
        abi: "observer".into(),
        abi_version: "6".into(),
        ..record.clone()
    };
    assert!(
        other
            .load(&folder, Machine::X86_64)
            .unwrap_err()
            .contains("observer 6")
    );
    std::fs::write(&path, library(0x8664, 0x2001)).unwrap();
    let error = record.load(&folder, Machine::X86_64).unwrap_err();
    assert!(error.contains("changed since"), "{error}");
    std::fs::remove_dir_all(&folder).unwrap();
}
