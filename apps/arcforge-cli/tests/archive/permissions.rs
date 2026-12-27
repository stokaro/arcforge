//! The permissions of what `afc` writes, under the umask of the shell
//! (#1159).

use std::os::unix::fs::PermissionsExt as _;

use super::*;

/// Run `afc` in `folder` under the umask `umask`.
fn afc(folder: &Path, umask: &str, line: &str) -> String {
    let output = Command::new("/bin/sh")
        .arg("-c")
        .arg(format!("umask {umask}; exec \"$AFC\" {line}"))
        .env("AFC", env!("CARGO_BIN_EXE_afc"))
        .current_dir(folder)
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{line}: {error}");
    String::from_utf8(output.stdout).unwrap()
}

fn mode(folder: &Path, name: &str) -> u32 {
    let metadata = fs::metadata(folder.join(name)).unwrap();
    metadata.permissions().mode() & 0o7777
}

fn set(folder: &Path, name: &str, mode: u32) {
    fs::set_permissions(folder.join(name), fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn files_and_archives_have_the_permissions_that_the_umask_leaves() {
    let fixture = Fixture::new();
    let place = &fixture.0;
    fs::create_dir_all(place.join("in/open")).unwrap();
    fs::write(place.join("in/open/run"), b"#!/bin/sh\necho ran\n").unwrap();
    fs::write(place.join("in/note"), b"a note").unwrap();
    set(place, "in/open/run", 0o777);
    set(place, "in/open", 0o777);
    set(place, "in/note", 0o664);
    for name in ["a.zip", "a.tar", "a.tar.gz", "a.7z"] {
        for (umask, archive, program, note) in [
            ("022", 0o644, 0o755, 0o644),
            ("002", 0o664, 0o775, 0o664),
            ("077", 0o600, 0o700, 0o600),
        ] {
            let case = format!("{name} {umask}");
            afc(place, umask, &format!("create {name} in"));
            assert_eq!(mode(place, name), archive, "{case}");
            afc(place, umask, &format!("extract {name} -o out"));
            assert_eq!(mode(place, "out/in/open/run"), program, "{case}");
            assert_eq!(mode(place, "out/in/open"), program, "{case}");
            assert_eq!(mode(place, "out/in/note"), note, "{case}");
            let ran = Command::new(place.join("out/in/open/run"))
                .output()
                .unwrap();
            assert_eq!(ran.stdout, b"ran\n", "{case}");
            fs::remove_dir_all(place.join("out")).unwrap();

            afc(place, umask, &format!("extract {name} -o out --private"));
            assert_eq!(mode(place, "out/in/open/run"), 0o600, "{case}");
            assert_eq!(mode(place, "out/in/open"), 0o700, "{case}");
            fs::remove_dir_all(place.join("out")).unwrap();

            afc(
                place,
                umask,
                &format!("extract {name} -o out --preserve-metadata"),
            );
            assert_eq!(mode(place, "out/in/open/run"), 0o777, "{case}");
            assert_eq!(mode(place, "out/in/open"), 0o777, "{case}");
            assert_eq!(mode(place, "out/in/note"), 0o664, "{case}");
            fs::remove_dir_all(place.join("out")).unwrap();
            fs::remove_file(place.join(name)).unwrap();
        }
    }
}

/// What else writes an archive or a file: each is as any new file.
#[test]
fn copies_conversions_parts_and_exports_are_as_any_new_file() {
    let fixture = Fixture::new();
    let place = &fixture.0;
    fs::create_dir(place.join("in")).unwrap();
    fs::write(place.join("in/note"), b"a note").unwrap();
    afc(place, "077", "create a.zip in");
    for (line, written) in [
        ("convert a.zip -o b.tar", "b.tar"),
        ("rename a.zip --folder in --name out -o c.zip", "c.zip"),
        ("export listing a.zip -o list.csv", "list.csv"),
        ("split a.zip --part-size 100", "a.zip.001"),
        ("join a.zip.001 -o whole.zip", "whole.zip"),
        ("create --each each --format zip in", "each/in.zip"),
    ] {
        if line.starts_with("create --each") {
            fs::create_dir(place.join("each")).unwrap();
        }
        afc(place, "027", line);
        assert_eq!(mode(place, written), 0o640, "{line}");
    }
    // Save in place keeps what the archive has.
    assert_eq!(mode(place, "a.zip"), 0o600);
    afc(place, "022", "comment a.zip --text text --in-place");
    assert_eq!(mode(place, "a.zip"), 0o600);
}
