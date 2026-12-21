//! Abrupt termination on either side of an in-place ZIP replacement.
//! Use a separate process to scan the journal after the writer is gone.

use super::*;

pub(super) fn step(name: &str) -> Step {
    match name {
        "written" => Step::Written,
        "verified" => Step::Verified,
        "placed" => Step::Placed,
        _ => panic!("unexpected save checkpoint {name}"),
    }
}

#[test]
fn a_new_process_distinguishes_an_unrecorded_write_a_recoverable_save_and_a_replacement() {
    for name in ["written", "verified", "placed"] {
        let place = Place::new();
        let archive = place.archives().join("report.zip");
        create(&place.inputs(), &archive, zip()).unwrap();
        let original = fs::read(&archive).unwrap();
        kill_save_helper(&place, &archive, &format!("replace-{name}"));
        let after_kill = fs::read(&archive).unwrap();
        assert_eq!(after_kill != original, name == "placed", "{name}");
        let result = save_helper(&place, &archive, &format!("inspect-{name}"))
            .output()
            .unwrap();
        assert!(
            result.status.success()
                && String::from_utf8_lossy(&result.stdout).contains("RESTART checked"),
            "{name}: {result:?}"
        );
        assert_eq!(fs::read(&archive).unwrap(), after_kill, "{name}");
        let recovered = || {
            listed(&place.rescued())
                .into_iter()
                .map(|leaf| (fs::read(place.rescued().join(&leaf)).unwrap(), leaf))
                .collect::<Vec<_>>()
        };
        let rescued = recovered();
        assert_eq!(rescued.len(), usize::from(name == "verified"));
        let (_session, again) = next_start(&place.root());
        assert!(
            again.problems.is_empty() && again.sessions.is_empty(),
            "{again:?}"
        );
        assert_eq!(listed(&place.archives()), ["report.zip"]);
        assert_eq!(fs::read(&archive).unwrap(), after_kill, "{name}");
        assert_eq!(recovered(), rescued, "{name}");
    }
}

pub(super) fn inspect(root: &Path, archive: &Path, name: &str) {
    let fixture = root.parent().unwrap();
    let (_session, mut scan) = next_start(root);
    assert!(scan.problems.is_empty(), "{scan:?}");
    if step(name) == Step::Verified {
        let [interrupted] = scan.sessions.as_slice() else {
            panic!("expected one recoverable save: {scan:?}");
        };
        let [saved] = interrupted.saves.as_slice() else {
            panic!("{scan:?}")
        };
        assert_eq!(saved.target, archive);
        assert!(saved.target_present && !saved.retained);
        let recovered = scan
            .sessions
            .pop()
            .unwrap()
            .recover_into(&fixture.join("rescued"));
        assert!(recovered.failed.is_empty(), "{recovered:?}");
        let [moved] = recovered.moved.as_slice() else {
            panic!("{recovered:?}")
        };
        check_files(fixture, moved, false);
    } else {
        assert!(scan.sessions.is_empty(), "{scan:?}");
        assert_eq!(scan.cleared, 1, "{scan:?}");
    }
    check_files(fixture, archive, step(name) != Step::Placed);
    println!("RESTART checked");
}

/// Read every non-directory member directly with the ZIP library. The
/// expected bytes come from the inputs, independently of the save report.
fn check_files(fixture: &Path, path: &Path, original: bool) {
    use std::io::Read as _;

    let mut expected = BTreeSet::from(["input/docs/readme.txt"]);
    if original {
        expected.insert("input/noise.bin");
    }
    let mut reader = zip::ZipArchive::new(File::open(path).unwrap()).unwrap();
    for index in 0..reader.len() {
        let mut file = reader.by_index(index).unwrap();
        if file.is_dir() {
            continue;
        }
        let name = file.name().unwrap().into_owned();
        assert!(expected.remove(name.as_str()), "unexpected file {name}");
        let mut actual = Vec::new();
        file.read_to_end(&mut actual).unwrap();
        assert_eq!(actual, fs::read(fixture.join(name)).unwrap());
    }
    assert!(expected.is_empty(), "missing files: {expected:?}");
    assert_eq!(open_path(path).entries.len(), reader.len());
}
