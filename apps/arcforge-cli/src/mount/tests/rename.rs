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
fn a_move_with_an_ambiguous_source_cannot_refresh_an_open_file() {
    for event in ["delete", "changed", "aliased", "renamed link", "replaced"] {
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
            "renamed link" => {
                fs::rename(&archive, &later).unwrap();
                symlink(&later, &archive).unwrap();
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
