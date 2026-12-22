//! These use the same path lookups, attributes, and reads as the FUSE callbacks.

use super::*;

fn pack(source: &Path, destination: &Path) {
    let cancel = CancellationToken::new();
    let plan =
        plan_new_archive_inputs(&[source.to_owned()], &InputLimits::default(), &cancel).unwrap();
    create_archive(
        &plan,
        destination,
        &CreateOptions {
            compression: CreateCompression::Deflate { level: 6 },
            ..Default::default()
        },
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
}

fn child(folder: &Volume, parent: INodeNo, name: &str) -> INodeNo {
    folder.lookup(parent, name.as_ref()).unwrap()
}

fn names(folder: &Volume, ino: INodeNo) -> Vec<(String, INodeNo)> {
    let mut entries = Vec::new();
    folder
        .list(ino, 0, |attr, _, name| {
            entries.push((name.to_owned(), attr.ino));
            false
        })
        .unwrap();
    entries
}

#[test]
fn the_member_is_still_a_file_and_only_the_explicit_address_enters_it() {
    let tmp = private();
    let inner = fixture(tmp.path(), CreateCompression::Deflate { level: 6 });
    let group = tmp.path().join("Guides");
    fs::create_dir(&group).unwrap();
    fs::copy(&inner, group.join("Map.zip")).unwrap();
    let outer = tmp.path().join("outer.zip");
    pack(&group, &outer);
    let unchanged = fs::read(&outer).unwrap();
    let cancel = CancellationToken::new();
    let volume = Volume::open(&outer, &cancel).unwrap();
    let root = INodeNo(1);
    let guides = child(&volume, root, "Guides");
    let file = child(&volume, guides, "Map.zip");
    let original = volume.open_file(file, &cancel).unwrap();
    let before = names(&volume, guides);
    assert_eq!(
        before,
        [
            (".".into(), guides),
            ("..".into(), root),
            ("Map.zip".into(), file)
        ]
    );
    assert_eq!(volume.attr(file).unwrap().kind, FileType::RegularFile);

    let stopped = CancellationToken::new();
    stopped.cancel();
    assert_eq!(
        volume
            .lookup_attr(guides, "Map.zip!".as_ref(), &stopped)
            .unwrap_err(),
        Errno::EINTR,
    );
    let inside = child(&volume, guides, "Map.zip!");
    assert_ne!(inside, file);
    assert_eq!(volume.attr(inside).unwrap().kind, FileType::Directory);
    assert_eq!(child(&volume, guides, "Map.zip!"), inside);
    assert_eq!(volume.open_file(inside, &cancel).err(), Some(Errno::EISDIR));
    let docs = child(&volume, inside, "docs");
    assert_eq!(
        names(&volume, inside),
        [
            (".".into(), inside),
            ("..".into(), guides),
            ("docs".into(), docs)
        ]
    );
    let note = child(&volume, docs, "a.txt");
    let held = volume.open_file(note, &cancel).unwrap();
    assert_eq!(held.ino, note);
    assert_eq!(volume.read(&held, 199_998, 10, &cancel).unwrap(), b"xy");
    assert_eq!(names(&volume, guides), before);
    assert_eq!(
        volume.read(&original, 0, 1 << 20, &cancel).unwrap(),
        fs::read(inner).unwrap()
    );
    assert_eq!(fs::read(&outer).unwrap(), unchanged);
    let moved = tmp.path().join("old.zip");
    // The archive moves while a read inside the nested folder runs.
    let mut starts = 0;
    let part = volume.unlocked(note, |view| {
        starts += 1;
        if starts == 1 {
            fs::rename(&outer, &moved).unwrap();
            let other = std::thread::scope(|scope| {
                let lookup = scope.spawn(|| child(&volume, docs, "a.txt"));
                lookup.join().unwrap()
            });
            assert_eq!(other, note);
        }
        view.read(&held, 199_998, 2, &cancel)
    });
    assert_eq!((part, starts), (Ok(b"xy".to_vec()), 2));
    volume.check_source().unwrap();
    assert_eq!(volume.read(&held, 199_998, 2, &cancel).unwrap(), b"xy");
    assert_eq!(child(&volume, guides, "Map.zip!"), inside);
    assert_eq!(child(&volume, docs, "a.txt"), note);
    assert_eq!(names(&volume, guides), before);
    fs::copy(&moved, &outer).unwrap();
    assert_eq!(volume.read(&held, 0, 1, &cancel), Err(Errno::ESTALE));
    assert_eq!(volume.attr(inside).unwrap_err(), Errno::ESTALE);
    assert_eq!(volume.read(&original, 0, 1, &cancel), Err(Errno::ESTALE));
}

#[test]
fn a_real_member_with_the_suffix_always_wins() {
    let tmp = private();
    let group = tmp.path().join("Guides");
    fs::create_dir(&group).unwrap();
    let inner = fixture(tmp.path(), CreateCompression::Stored);
    fs::copy(inner, group.join("Map.zip")).unwrap();
    fs::write(group.join("Map.zip!"), b"original").unwrap();
    let outer = tmp.path().join("outer.zip");
    pack(&group, &outer);
    let cancel = CancellationToken::new();
    let volume = Volume::open(&outer, &cancel).unwrap();
    let guides = child(&volume, INodeNo(1), "Guides");
    let real = child(&volume, guides, "Map.zip!");
    let file = volume.open_file(real, &cancel).unwrap();
    assert_eq!(volume.read(&file, 0, 12, &cancel).unwrap(), b"original");
    assert_eq!(
        volume.lookup(guides, "unknown.zip!".as_ref()),
        Err(Errno::ENOENT)
    );
}

#[test]
fn an_omitted_symlink_still_reserves_its_address() {
    let tmp = private();
    let group = tmp.path().join("Guides");
    fs::create_dir(&group).unwrap();
    let inner = fixture(tmp.path(), CreateCompression::Stored);
    fs::copy(&inner, group.join("Map.zip")).unwrap();
    fs::write(group.join("Map.zip!"), b"Map.zip").unwrap();
    let outer = tmp.path().join("outer.zip");
    pack(&group, &outer);
    // Mark the second member as a Unix symlink. Its target cannot be
    // resolved from the directory so it has no projected item.
    let mut bytes = fs::read(&outer).unwrap();
    let pos = bytes
        .windows(46 + b"Guides/Map.zip!".len())
        .position(|w| w.starts_with(b"PK\x01\x02") && &w[46..] == b"Guides/Map.zip!")
        .unwrap();
    bytes[pos + 5] = 3;
    bytes[pos + 38..pos + 42].copy_from_slice(&(0o120_777_u32 << 16).to_le_bytes());
    fs::write(&outer, bytes).unwrap();

    let cancel = CancellationToken::new();
    let volume = Volume::open(&outer, &cancel).unwrap();
    let guides = child(&volume, INodeNo(1), "Guides");
    let file = child(&volume, guides, "Map.zip");
    assert_eq!(names(&volume, guides).len(), 3);
    assert_eq!(
        volume.lookup(guides, "Map.zip!".as_ref()),
        Err(Errno::ENOTSUP)
    );
    let handle = volume.open_file(file, &cancel).unwrap();
    assert_eq!(
        volume.read(&handle, 0, 1 << 20, &cancel).unwrap(),
        fs::read(inner).unwrap()
    );
}
