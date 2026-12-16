use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

fn fixture(root: &Path) -> Link {
    let source = root.join("Builder's Sample.app/Contents/MacOS/arcforge-cli");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, b"example").unwrap();
    fs::set_permissions(&source, fs::Permissions::from_mode(0o755)).unwrap();
    Link {
        scope: Scope::User,
        folder: root.join("Test Account/.local/bin"),
        source,
    }
}

#[test]
fn install_recognize_and_remove_only_the_link() {
    let root = tempfile::tempdir().unwrap();
    let link = fixture(root.path());
    assert_eq!(link.inspect(), Ok(State::Missing));
    assert!(!link.folder.exists());
    link.apply(&Change::Install).unwrap();
    assert_eq!(fs::read_link(link.path()).unwrap(), link.source);
    let State::Current(identity) = link.inspect().unwrap() else {
        panic!("not ours")
    };
    assert_eq!(link.apply(&Change::Install), Err(Problem::Conflict));
    link.apply(&Change::Remove(identity)).unwrap();
    assert_eq!(link.inspect(), Ok(State::Missing));
    assert_eq!(fs::read_dir(&link.folder).unwrap().count(), 0);
    assert_eq!(fs::read(&link.source).unwrap(), b"example");
}

#[test]
fn files_directories_and_manual_links_even_to_this_bundle_are_conflicts() {
    let root = tempfile::tempdir().unwrap();
    let link = fixture(root.path());
    fs::create_dir_all(&link.folder).unwrap();
    let path = link.path();
    fs::write(&path, "other program").unwrap();
    assert_eq!(link.inspect(), Err(Problem::Conflict));
    assert_eq!(link.apply(&Change::Install), Err(Problem::Conflict));
    assert_eq!(fs::read_to_string(&path).unwrap(), "other program");
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(link.apply(&Change::Install), Err(Problem::Conflict));
    assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
    fs::remove_dir(&path).unwrap();
    for target in [
        &link.source,
        &root.path().join("Missing.app/Contents/MacOS/arcforge-cli"),
    ] {
        symlink(target, &path).unwrap();
        assert_eq!(link.inspect(), Err(Problem::Conflict));
        assert_eq!(link.apply(&Change::Install), Err(Problem::Conflict));
        assert_eq!(&fs::read_link(&path).unwrap(), target);
        fs::remove_file(&path).unwrap();
    }
}

#[test]
fn the_answer_for_an_old_link_cannot_remove_or_repair_its_replacement() {
    let root = tempfile::tempdir().unwrap();
    let link = fixture(root.path());
    link.apply(&Change::Install).unwrap();
    let State::Current(identity) = link.inspect().unwrap() else {
        panic!("not current")
    };
    fs::remove_file(link.path()).unwrap();
    symlink(&link.source, link.path()).unwrap();
    assert_eq!(
        link.apply(&Change::Remove(identity.clone())),
        Err(Problem::Conflict)
    );
    assert_eq!(
        link.apply(&Change::Repair(identity)),
        Err(Problem::Conflict)
    );
    assert_eq!(fs::read_link(link.path()).unwrap(), link.source);
}

#[test]
fn repair_only_after_the_user_chooses_the_moved_app() {
    let root = tempfile::tempdir().unwrap();
    let old = fixture(root.path());
    old.apply(&Change::Install).unwrap();
    let new = Link {
        source: root.path().join("New.app/Contents/MacOS/arcforge-cli"),
        ..old.clone()
    };
    fs::create_dir_all(new.source.parent().unwrap()).unwrap();
    fs::copy(&old.source, &new.source).unwrap();
    assert!(matches!(new.inspect(), Ok(State::Other(_))));
    assert_eq!(fs::read_link(new.path()).unwrap(), old.source);
    fs::remove_file(&old.source).unwrap();
    let State::Stale(previous) = new.inspect().unwrap() else {
        panic!("not stale")
    };
    new.apply(&Change::Repair(previous.clone())).unwrap();
    assert_eq!(new.apply(&Change::Remove(previous)), Err(Problem::Conflict));
    assert_eq!(fs::read_link(new.path()).unwrap(), new.source);
    fs::remove_file(&new.source).unwrap();
    let State::Stale(stale) = new.inspect().unwrap() else {
        panic!("not stale")
    };
    new.apply(&Change::Remove(stale)).unwrap();
    assert_eq!(new.inspect(), Ok(State::Missing));
}

#[test]
fn a_redirected_bin_folder_is_not_an_install_destination() {
    let root = tempfile::tempdir().unwrap();
    let link = fixture(root.path());
    let other = root.path().join("Elsewhere");
    fs::create_dir(&other).unwrap();
    fs::create_dir_all(link.folder.parent().unwrap()).unwrap();
    symlink(&other, &link.folder).unwrap();
    assert_eq!(link.apply(&Change::Install), Err(Problem::Folder));
    assert_eq!(fs::read_dir(other).unwrap().count(), 0);
}

#[test]
fn a_missing_or_translocated_executable_does_not_leave_a_link() {
    let root = tempfile::tempdir().unwrap();
    let mut link = fixture(&root.path().join("AppTranslocation/session"));
    assert_eq!(link.apply(&Change::Install), Err(Problem::Transient));
    link.source = root.path().join("Missing.app/Contents/MacOS/arcforge-cli");
    assert_eq!(link.apply(&Change::Install), Err(Problem::NoTool));
    assert!(!link.folder.exists());
}

#[test]
fn a_fresh_shell_needs_the_directory_as_a_whole_path_component() {
    let root = tempfile::tempdir().unwrap();
    let link = fixture(root.path());
    assert!(link.in_path(link.folder.as_os_str()));
    assert!(!link.in_path(link.folder.join("other").as_os_str()));
    assert!(!link.in_path(std::ffi::OsStr::new("/usr/bin:/bin")));
}

#[test]
fn system_cancellation_is_not_an_installation_or_a_failure_prompt() {
    assert_eq!(parse_answer("canceled\n"), Err(Problem::Canceled));
    assert_eq!(parse_answer(""), Err(Problem::Failed));
}
