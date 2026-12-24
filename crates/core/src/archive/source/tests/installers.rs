//! install4j, Wise and CreateInstall installers as files, inside other
//! files, and with other files inside them.
use super::*;
use crate::archive::installers::tests::{Zipped, zip as packed};

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/installers")
        .join(name);
    fs::read(path).unwrap()
}

const FILES: [(&str, &str, &str); 4] = [
    ("install4j.exe", "install4j", "bin/lines.txt"),
    ("install4j.sh", "install4j", "bin/lines.txt"),
    ("wise.exe", "wise", "MAINDIR/lines.txt"),
    ("createinstall.exe", "createinstall", "setup/lines.txt"),
];

/// The program itself stays available, and nothing else reads a script.
#[test]
fn an_installer_opens_as_its_files_and_keeps_the_program_as_a_choice() {
    let folder = Folder::new();
    for (name, format, _) in FILES {
        // The name says nothing.
        let path = folder.write("test.bin", &fixture(name));
        let found = detect_file(&path, &budget()).unwrap();
        let default = found.default.map(|at| &found.interpretations[at]).unwrap();
        assert_eq!(default.format, format, "{name}: {found:?}");
        assert_eq!(default.confidence, Confidence::Contents);
        let program = found.interpretations.iter().any(|item| item.format == "pe");
        assert_eq!(program, name.ends_with("exe"), "{name}: {found:?}");
    }
}

#[test]
fn an_installer_opens_inside_a_zip() {
    let folder = Folder::new();
    for (name, format, member) in FILES {
        let path = folder.write("outer.zip", &zip(&[(name, &fixture(name))]));
        let traversal = budget();
        let parent = open(&path, &traversal, None).unwrap();
        let doc = nested(&parent, entry(&parent, name), &traversal, None).unwrap();
        assert_eq!(doc.capabilities.format.id, format);
        assert_eq!(read_entry(&doc, entry(&doc, member)).unwrap().len(), 5050);
    }
}

/// What a script unpacks for Java is an archive, and so is a library that
/// is installed.
#[test]
fn an_archive_inside_an_installer_opens() {
    let folder = Folder::new();
    let library = packed(&[Zipped::new("A.class", b"class")]);
    let data = packed(&[Zipped::new("lib/a.jar", &library).deflated()]);
    let mut list = 0xe8e4_13d5_u32.to_be_bytes().to_vec();
    list.extend([0, 0, 0, 1, 0, 5]);
    list.extend(b"0.dat");
    list.extend((data.len() as u64).to_be_bytes());
    list.extend(data);
    let runtime = b"\x1f\x8b";
    let mut bytes = format!(
        "#!/bin/sh\ntail -c {} \"$0\"\n: -Dexe4j.totalDataLength={}\n",
        runtime.len(),
        list.len() + runtime.len()
    )
    .into_bytes();
    bytes.extend(list);
    bytes.extend(runtime);
    let path = folder.write("setup.sh", &bytes);
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, "lib/a.jar"), &traversal, None).unwrap();
    assert_eq!(read_entry(&doc, entry(&doc, "A.class")).unwrap(), b"class");
}

/// The data files of a macOS installer are in its disk image without a
/// wrapper. Their folders end in a backslash and a slash.
#[test]
fn a_data_file_of_a_macos_installer_opens_as_the_zip_it_is() {
    let folder = Folder::new();
    let data = zip(&[("bin\\/", b""), ("bin/a.txt", b"a")]);
    let path = folder.write("outer.zip", &zip(&[("app/0.dat", &data)]));
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, "app/0.dat"), &traversal, None).unwrap();
    assert_eq!(doc.capabilities.provider, "zip-rs");
    assert_eq!(read_entry(&doc, entry(&doc, "bin/a.txt")).unwrap(), b"a");
}

/// A script that is no installer is what it was before.
#[test]
fn a_script_before_a_zip_is_not_an_installer() {
    let folder = Folder::new();
    let script = b"#!/bin/sh\nexec java -jar \"$0\"\n";
    let mut bytes = script.to_vec();
    bytes.extend(zip_based(&[("a.txt", b"a")], script.len() as u32));
    let path = folder.write("app", &bytes);
    let found = detect_file(&path, &budget()).unwrap();
    assert!(
        found
            .interpretations
            .iter()
            .all(|item| item.format == "zip"),
        "{found:?}"
    );
}
