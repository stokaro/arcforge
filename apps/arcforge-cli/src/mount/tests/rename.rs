//! A move must preserve file handles and directory cookies together.

use std::io::Write as _;
use std::os::unix::fs::FileExt as _;

use super::*;

#[test]
fn a_rename_preserves_open_files_and_the_listing_without_reusing_old_readers() {
    for compression in [
        CreateCompression::Stored,
        CreateCompression::Deflate { level: 6 },
    ] {
        let tmp = private();
        let archive = fixture(tmp.path(), compression);
        let token = CancellationToken::new();
        let volume = Volume::open(&archive, &token).unwrap();
        let dir = volume.lookup(INodeNo(1), "docs".as_ref()).unwrap();
        let node = volume.lookup(dir, "a.txt".as_ref()).unwrap();
        let file = volume.open_file(node, &token).unwrap();
        let mut cookie = 0;
        volume
            .list(dir, 0, |_, next, name| {
                cookie = next;
                name == "a.txt"
            })
            .unwrap();
        assert_ne!(cookie, 0);
        assert_eq!(volume.read(&file, 0, 3, &token).unwrap(), b"xxx");
        let later = tmp.path().join("renamed.zip");
        fs::rename(&archive, &later).unwrap();
        std::thread::scope(|scope| {
            let other = scope.spawn(|| volume.read(&file, 199_997, 8, &token));
            assert_eq!(volume.lookup(dir, "a.txt".as_ref()), Ok(node));
            assert_eq!(other.join().unwrap().unwrap(), b"xxy");
        });
        let mut rest = Vec::new();
        volume
            .list(dir, cookie, |_, _, name| {
                rest.push(name.to_owned());
                false
            })
            .unwrap();
        assert_eq!(rest, ["z.txt"]);
        let next = volume.open_file(node, &token).unwrap();
        let sub = tmp.path().join("another");
        fs::create_dir(&sub).unwrap();
        let last = sub.join("archive.zip");
        fs::rename(later, &last).unwrap();
        assert_eq!(volume.check_source(), Ok(()));
        for reader in [&file, &next, &volume.open_file(node, &token).unwrap()] {
            assert_eq!(volume.read(reader, 199_998, 20, &token).unwrap(), b"xy");
        }
        // A new file at the original spelling is not this mount's source.
        fs::copy(&last, &archive).unwrap();
        assert_eq!(volume.check_source(), Err(Errno::ESTALE));
        fs::remove_file(archive).unwrap();
        assert_eq!(volume.read(&file, 0, 1, &token), Err(Errno::ESTALE));
    }
}

#[test]
fn a_running_read_holds_up_neither_a_move_nor_the_end_of_the_mount() {
    let tmp = private();
    let archive = fixture(tmp.path(), CreateCompression::Deflate { level: 6 });
    let token = CancellationToken::new();
    let volume = Volume::open(&archive, &token).unwrap();
    let dir = volume.lookup(INodeNo(1), "docs".as_ref()).unwrap();
    let node = volume.lookup(dir, "a.txt".as_ref()).unwrap();
    let later = tmp.path().join("later.zip");
    // Look a name up from another thread, as another program would.
    let lookup = |volume: &Volume| {
        std::thread::scope(|scope| {
            let (sent, received) = mpsc::channel();
            scope.spawn(move || sent.send(volume.lookup(dir, "a.txt".as_ref())));
            received.recv_timeout(Duration::from_secs(5)).unwrap()
        })
    };
    let mut starts = 0;
    let size = volume.unlocked(node, |view| {
        starts += 1;
        if starts == 1 {
            fs::rename(&archive, &later).unwrap();
            assert_eq!(lookup(&volume), Ok(node));
        }
        view.attr(node).map(|attr| attr.size)
    });
    assert_eq!((size, starts), (Ok(200_000), 2));
    let end = volume.unlocked(node, |_| {
        fs::copy(&later, &archive).unwrap();
        assert_eq!(lookup(&volume), Err(Errno::ESTALE));
        fs::remove_file(&archive).unwrap();
        Ok(())
    });
    assert_eq!(end, Err(Errno::ESTALE));
}

#[test]
fn a_move_with_an_ambiguous_source_cannot_refresh_an_open_file() {
    for event in ["delete", "changed", "aliased", "replaced"] {
        let tmp = private();
        let archive = fixture(tmp.path(), CreateCompression::Deflate { level: 6 });
        let token = CancellationToken::new();
        let volume = Volume::open(&archive, &token).unwrap();
        let dir = volume.lookup(INodeNo(1), "docs".as_ref()).unwrap();
        let node = volume.lookup(dir, "a.txt".as_ref()).unwrap();
        let file = volume.open_file(node, &token).unwrap();
        assert_eq!(volume.read(&file, 0, 1, &token).unwrap(), b"x");
        let later = tmp.path().join("new.zip");
        match event {
            "delete" => fs::remove_file(&archive).unwrap(),
            "changed" => {
                let mut writer = fs::File::options().write(true).open(&archive).unwrap();
                let modified = writer.metadata().unwrap().modified().unwrap();
                writer.write_all_at(b"X", 64).unwrap();
                writer.flush().unwrap();
                writer.set_modified(modified).unwrap();
                fs::rename(&archive, &later).unwrap();
            }
            "aliased" => {
                fs::hard_link(&archive, tmp.path().join("alias")).unwrap();
                fs::rename(&archive, &later).unwrap();
            }
            "replaced" => {
                fs::copy(&archive, &later).unwrap();
                fs::rename(&later, &archive).unwrap();
            }
            _ => unreachable!(),
        }
        assert_eq!(
            volume.read(&file, 1, 7, &token),
            Err(Errno::ESTALE),
            "{event}"
        );
        assert_eq!(volume.lookup(dir, "a.txt".as_ref()), Err(Errno::ESTALE));
    }
}

/// A link left at the old path leads to the file that was opened, and its data
/// is the same. There is nothing to refresh.
#[test]
fn a_moved_source_with_a_link_at_its_old_path_goes_on() {
    let tmp = private();
    let archive = fixture(tmp.path(), CreateCompression::Deflate { level: 6 });
    let token = CancellationToken::new();
    let volume = Volume::open(&archive, &token).unwrap();
    let dir = volume.lookup(INodeNo(1), "docs".as_ref()).unwrap();
    let node = volume.lookup(dir, "a.txt".as_ref()).unwrap();
    let file = volume.open_file(node, &token).unwrap();
    assert_eq!(volume.read(&file, 0, 1, &token).unwrap(), b"x");
    let later = tmp.path().join("new.zip");
    fs::rename(&archive, &later).unwrap();
    symlink(&later, &archive).unwrap();
    assert_eq!(volume.read(&file, 1, 7, &token).unwrap(), b"xxxxxxx");
    assert_eq!(volume.lookup(dir, "a.txt".as_ref()), Ok(node));
    // The link now leads to another file.
    fs::copy(&later, tmp.path().join("copy.zip")).unwrap();
    fs::remove_file(&archive).unwrap();
    symlink(tmp.path().join("copy.zip"), &archive).unwrap();
    assert_eq!(volume.lookup(dir, "a.txt".as_ref()), Err(Errno::ESTALE));
}

#[test]
fn idle_file_handles_release_previous_providers_immediately_on_each_move() {
    let tmp = private();
    let mut path = fixture(tmp.path(), CreateCompression::Stored);
    let cancel = CancellationToken::new();
    let volume = Volume::open(&path, &cancel).unwrap();
    let dir = volume.lookup(INodeNo(1), "docs".as_ref()).unwrap();
    let node = volume.lookup(dir, "a.txt".as_ref()).unwrap();
    let mut idle = Vec::new();
    for index in 0..10 {
        let handle = volume.open_file(node, &cancel).unwrap();
        let held = handle.reader_probe();
        assert!(held.upgrade().is_some());
        idle.push(handle);
        let next = tmp.path().join(format!("move-{index}.zip"));
        fs::rename(&path, &next).unwrap();
        volume.check_source().unwrap();
        assert!(held.upgrade().is_none(), "retained generation {index}");
        path = next;
    }
    let mut live = vec![];
    for handle in &idle {
        assert_eq!(volume.read(handle, 199_998, 3, &cancel).unwrap(), b"xy");
        live.push(handle.reader_probe());
    }
    assert!(live.iter().all(|member| member.upgrade().is_some()));
    drop(idle);
    assert!(live.iter().all(|member| member.upgrade().is_none()));
}

#[test]
fn canceling_a_move_retains_the_interrupted_result() {
    let tmp = private();
    let path = fixture(tmp.path(), CreateCompression::Stored);
    let cancel = CancellationToken::new();
    let volume = Volume::open(&path, &cancel).unwrap();
    fs::rename(path, tmp.path().join("moved.zip")).unwrap();
    cancel.cancel();
    assert_eq!(volume.check_source(), Err(Errno::EINTR));
    assert!(matches!(volume.check_mount(), Err(ArchiveError::Cancelled)));
}

#[test]
fn a_reader_finishing_its_release_cannot_supply_a_stale_provider() {
    let tmp = private();
    let path = fixture(tmp.path(), CreateCompression::Stored);
    let cancel = CancellationToken::new();
    let volume = Volume::open(&path, &cancel).unwrap();
    let dir = volume.lookup(INodeNo(1), "docs".as_ref()).unwrap();
    let node = volume.lookup(dir, "a.txt".as_ref()).unwrap();
    let file = volume.open_file(node, &cancel).unwrap();
    // Closing a different file can briefly hold the entire old table.
    let old = file.reader_probe().upgrade().unwrap();
    fs::rename(path, tmp.path().join("moved.zip")).unwrap();
    volume.check_source().unwrap();
    assert_eq!(volume.read(&file, 0, 3, &cancel).unwrap(), b"xxx");
    drop(old);
}

#[test]
fn the_mount_label_follows_only_confirmed_names() {
    let tmp = private();
    let path = fixture(tmp.path(), CreateCompression::Stored);
    let cancel = CancellationToken::new();
    let volume = Volume::open(&path, &cancel).unwrap();
    let mut point = MountPoint::new(tmp.path()).unwrap();
    let label = label_path(&point.path);
    volume.attach_label(point.label(&path).unwrap());
    let next = tmp.path().join("b.zip");
    fs::rename(&path, &next).unwrap();
    volume.check_mount().unwrap();
    assert_eq!(fs::read_to_string(&label).unwrap(), "b.zip");
    fs::copy(&next, &path).unwrap();
    assert!(matches!(
        volume.check_mount(),
        Err(ArchiveError::SourceChanged)
    ));
    assert_eq!(fs::read_to_string(&label).unwrap(), "b.zip");
    drop(point);
    assert!(!label.exists());
}
