use super::*;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::process::Stdio;

fn packet(source: &Path, other: &[u8], selection: &[u8]) -> Vec<u8> {
    let mut packet = source.as_os_str().as_bytes().to_vec();
    packet.extend_from_slice(b"\n|other|\n");
    packet.extend_from_slice(other);
    packet.extend_from_slice(b"\n|selection|\n");
    packet.extend_from_slice(selection);
    packet.push(b'\n');
    packet
}

fn menu_action(fixture: &Fixture, options: &[&std::ffi::OsStr], packet: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .arg("__mc-extract")
        .args(options)
        .current_dir(&fixture.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(packet).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn mc_extract_keeps_the_selection_identity_after_an_escaped_newline() {
    let fixture = Fixture::new();
    let source = fs::canonicalize(&fixture.0).unwrap();
    let exact = source.join("a\nb.zip");
    fs::rename(fixture.path(), &exact).unwrap();
    let original = fs::read(&exact).unwrap();
    fs::write(source.join("ab.zip"), b"the colliding file is not selected").unwrap();
    let target = source.join("destination");
    fs::create_dir(&target).unwrap();
    let packet = packet(&source, target.as_os_str().as_bytes(), b"a\\\nb.zip");

    let result = menu_action(&fixture, &["--other-panel".as_ref()], &packet);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(target.join("a\nb/hello.txt").is_file());
    assert!(!target.join("ab").exists());
    assert_eq!(fs::read(exact).unwrap(), original);
}

#[test]
fn mc_extract_rejects_a_vfs_path_even_if_the_collapsed_path_is_local() {
    let fixture = Fixture::new();
    let source = fs::canonicalize(&fixture.0).unwrap();
    let shadow = source.join("other.tar/utar:/inside");
    fs::create_dir_all(&shadow).unwrap();
    let vfs = source.join("other.tar/utar://inside");
    let packet = packet(&source, vfs.as_os_str().as_bytes(), b"sample.zip");
    let result = menu_action(&fixture, &["--other-panel".as_ref()], &packet);
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("local"));
    assert_eq!(fs::read_dir(shadow).unwrap().count(), 0);
}

#[test]
fn mc_extract_keeps_good_outputs_and_reports_a_mixed_marked_batch() {
    let fixture = Fixture::new();
    let source = fs::canonicalize(&fixture.0).unwrap();
    fs::rename(fixture.path(), source.join("-good file.zip")).unwrap();
    fs::write(source.join("bad.zip"), b"invalid archive").unwrap();
    let target = source.join("destination");
    fs::create_dir(&target).unwrap();
    let packet = packet(&source, b"", b"./-good\\ file.zip bad.zip ");

    let result = menu_action(
        &fixture,
        &["--destination".as_ref(), target.as_os_str()],
        &packet,
    );
    assert_eq!(result.status.code(), Some(4));
    let report = String::from_utf8_lossy(&result.stderr);
    assert!(report.contains("1 succeeded, 1 failed"));
    assert!(report.contains("bad.zip"));
    assert!(target.join("-good file/hello.txt").is_file());
    assert!(!target.join("bad").exists());
}

#[test]
fn mc_extract_rejects_overlong_packets_before_creating_output() {
    let fixture = Fixture::new();
    let target = fixture.0.join("destination");
    fs::create_dir(&target).unwrap();
    let packet = vec![b'x'; 1_048_577];
    let result = menu_action(
        &fixture,
        &["--destination".as_ref(), target.as_os_str()],
        &packet,
    );
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("too large"));
    assert_eq!(fs::read_dir(target).unwrap().count(), 0);
}
