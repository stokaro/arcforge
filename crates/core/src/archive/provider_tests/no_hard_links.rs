//! New files on a file system without hard links, such as FAT and exFAT
//! (#84): they are published with an exclusive rename or, where there is
//! none, a verified copy, and a file that has the name is never replaced.
//! The tests make the file system lack them; `fat_volume_publication`
//! runs the same operations on a real FAT or exFAT volume.

use super::super::destination::DestinationParent;
use super::super::free_space::{FREE_SPACE_RESERVE, test_space};
use super::super::provider::test_file_system::{self, Lacks};
use super::super::provider::{INTRUDE_BEFORE_RENAME, Placement, StagingZip};
use super::super::rar::{RarVersion, RarWriteOptions};
use super::super::source::FileKey;
use super::super::stream::StreamFormat;
use super::*;

const MODES: [Lacks; 3] = [
    Lacks::Nothing,
    Lacks::HardLinks,
    Lacks::HardLinksAndExclusiveRename,
];

/// A folder with a few files to archive.
pub(super) fn inputs(root: &Path) -> PathBuf {
    let folder = root.join("input");
    fs::create_dir_all(folder.join("docs")).unwrap();
    fs::write(folder.join("docs/readme.txt"), b"plain text\n".repeat(400)).unwrap();
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let noise: Vec<u8> = (0..70_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        })
        .collect();
    fs::write(folder.join("noise.bin"), noise).unwrap();
    folder
}

pub(super) fn plan(paths: &[PathBuf]) -> NewArchiveInputs {
    plan_new_archive_inputs(paths, &InputLimits::default(), &CancellationToken::new()).unwrap()
}

/// Every entry of `snapshot` decodes, and checks out where the format has
/// a checksum.
pub(super) fn tests_clean(snapshot: &ArchiveSnapshot, case: &str) {
    let report = test_archive(
        snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap_or_else(|error| panic!("{case}: {error}"));
    assert_eq!(report.damaged, 0, "{case}");
    assert!(report.verified + report.unverified > 0, "{case}");
}

/// No stage is left in `folder`, and it holds exactly `names`. On FAT
/// and exFAT macOS keeps a file's extended attributes in a `._` file
/// beside it, which is not ArcForge's.
pub(super) fn holds_only(folder: &Path, names: &[&str], case: &str) {
    let mut listed: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with("._"))
        .collect();
    listed.sort();
    let mut expected: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    expected.sort();
    assert_eq!(listed, expected, "{case}");
}

pub(super) fn create(
    inputs: &NewArchiveInputs,
    destination: &Path,
    format: CreateFormat,
) -> Result<CreatedArchive, ArchiveError> {
    create_archive(
        inputs,
        destination,
        &CreateOptions {
            format,
            ..CreateOptions::default()
        },
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

pub(super) fn rar(volume_size: Option<u64>) -> CreateFormat {
    CreateFormat::Rar(RarWriteOptions {
        version: RarVersion::Rar5,
        level: 1,
        solid: false,
        volume_size,
        recovery_record: None,
        recovery_volumes: None,
    })
}

/// Create, save, split and join into `folder`, checking each result.
fn every_publication(folder: &Path, case: &str) {
    let input = inputs(folder);
    let out = folder.join("out");
    fs::create_dir(&out).unwrap();
    let all = plan(std::slice::from_ref(&input));

    let zip = out.join("new.zip");
    let created = create(&all, &zip, CreateFormat::Zip).unwrap_or_else(|e| panic!("{case}: {e}"));
    tests_clean(&created.snapshot, &format!("{case} zip"));

    let sevenz = out.join("new.7z");
    let format = CreateFormat::SevenZip(crate::archive::sevenz::SevenZipWriteOptions::level(5));
    let created = create(&all, &sevenz, format).unwrap_or_else(|e| panic!("{case}: {e}"));
    tests_clean(&created.snapshot, &format!("{case} 7z"));

    let one = plan(&[input.join("noise.bin")]);
    let gzip = out.join("noise.bin.gz");
    let format = CreateFormat::stream(StreamFormat::Gzip).unwrap();
    let created = create(&one, &gzip, format).unwrap_or_else(|e| panic!("{case}: {e}"));
    tests_clean(&created.snapshot, &format!("{case} gzip"));

    let single = out.join("single.rar");
    let created = create(&all, &single, rar(None)).unwrap_or_else(|e| panic!("{case}: {e}"));
    tests_clean(&created.snapshot, &format!("{case} rar"));

    let set = out.join("set.rar");
    let created =
        create(&all, &set, rar(Some(16 * 1024))).unwrap_or_else(|e| panic!("{case}: {e}"));
    assert!(created.report.volumes.len() > 2, "{case}");
    tests_clean(&created.snapshot, &format!("{case} rar set"));
    let volumes: Vec<String> = created
        .report
        .volumes
        .iter()
        .map(|path| {
            Path::new(path)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();

    let copy = out.join("copy.zip");
    provider::save_with_publish_hook(
        &zip,
        &BTreeSet::from([0]),
        &copy,
        &StreamLimits::default(),
        &CancellationToken::new(),
        || {},
    )
    .unwrap_or_else(|_| panic!("{case}: saving the archive failed"));

    let parts = out.join("noise.bin");
    let split = split_file(
        &input.join("noise.bin"),
        &parts,
        30_000,
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .unwrap_or_else(|e| panic!("{case} split: {e}"));
    assert_eq!(split.written.len(), 3, "{case}");
    let joined = out.join("joined.bin");
    join_parts(
        Path::new(&split.written[1]),
        &joined,
        None,
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .unwrap_or_else(|e| panic!("{case} join: {e}"));
    assert_eq!(
        fs::read(&joined).unwrap(),
        fs::read(input.join("noise.bin")).unwrap(),
        "{case}"
    );

    let mut names = vec![
        "new.zip",
        "new.7z",
        "noise.bin.gz",
        "single.rar",
        "copy.zip",
        "noise.bin.001",
        "noise.bin.002",
        "noise.bin.003",
        "joined.bin",
    ];
    names.extend(volumes.iter().map(String::as_str));
    holds_only(&out, &names, case);
}

/// The document each operation returns reads the published file, however
/// it was published.
#[test]
fn new_files_are_published_where_the_file_system_has_no_hard_links() {
    for lacks in MODES {
        let _lacking = test_file_system::lack(lacks);
        let file = TempArchive::new(b"");
        every_publication(&file.directory, &format!("{lacks:?}"));
    }
}

/// A file staged as `name` in a new stage beside `destination`.
fn staged(staging: &StagingZip<'_>, name: &str, bytes: &[u8]) -> FileKey {
    let mut file = staging.create_named(Path::new(name)).unwrap();
    file.write_all(bytes).unwrap();
    FileKey::of(&file).unwrap()
}

#[test]
fn a_file_that_has_the_name_is_never_replaced_whatever_the_file_system_lacks() {
    for lacks in MODES {
        let _lacking = test_file_system::lack(lacks);
        let file = TempArchive::new(b"");
        let taken = file.directory.join("taken.bin");
        fs::write(&taken, b"someone else's file").unwrap();
        let target = DestinationParent::open_file(&taken, "test").unwrap();
        let staging = StagingZip::new(&target).unwrap();
        let key = staged(&staging, "new.bin", b"new bytes");
        let refused = staging.publish_named(Path::new("new.bin"), Path::new("taken.bin"), key);
        assert!(
            matches!(refused, Err(ArchiveError::DestinationExists(_))),
            "{lacks:?}: {refused:?}"
        );
        assert_eq!(
            fs::read(&taken).unwrap(),
            b"someone else's file",
            "{lacks:?}"
        );
        // The staged file is still there to publish under another name.
        let published = staging
            .publish_named(Path::new("new.bin"), Path::new("free.bin"), key)
            .unwrap();
        assert_eq!(
            published.placement,
            match lacks {
                Lacks::Nothing => Placement::Linked,
                Lacks::HardLinks
                    if test_file_system::system_renames_exclusively(&file.directory) =>
                {
                    Placement::Renamed
                }
                Lacks::HardLinks | Lacks::HardLinksAndExclusiveRename => {
                    Placement::OverPlaceholder
                }
            }
        );
        assert_eq!(
            fs::read(file.directory.join("free.bin")).unwrap(),
            b"new bytes"
        );
        // Removing it again checks that the name still names it.
        fs::remove_file(file.directory.join("free.bin")).unwrap();
        fs::write(file.directory.join("free.bin"), b"another file").unwrap();
        assert!(!staging.unpublish_named(Path::new("free.bin"), &published));
        assert_eq!(
            fs::read(file.directory.join("free.bin")).unwrap(),
            b"another file"
        );
    }
}

/// When one file of several cannot be published, the ones already
/// published are removed again through what holds each: the stage's link,
/// or an open handle for a file moved out of the stage. A publication
/// holds at most 32 handles, so a file published past them is left where
/// it is and named, never removed by a name that might no longer be its
/// own (#84).
#[test]
fn a_failed_publication_of_several_removes_only_the_files_it_holds() {
    for lacks in MODES {
        let _lacking = test_file_system::lack(lacks);
        let file = TempArchive::new(b"");
        let target =
            DestinationParent::open_file(&file.directory.join("part.001"), "test").unwrap();
        let staging = StagingZip::new(&target).unwrap();
        let mut files: Vec<(PathBuf, FileKey)> = (1..=34)
            .map(|index| {
                let name = format!("part.{index:03}");
                let key = staged(&staging, &name, name.as_bytes());
                (PathBuf::from(name), key)
            })
            .collect();
        // The last name's staged file is not the one the caller checked.
        files[33].1 = files[0].1;
        let failed = staging.publish_all(&files);
        drop(staging);
        if lacks == Lacks::Nothing {
            assert_eq!(failed.unwrap_err(), ArchiveError::DestinationChanged);
            holds_only(&file.directory, &["fixture.zip"], "linked");
        } else {
            let error = failed.unwrap_err().to_string();
            assert!(
                error.contains("could not be removed again") && error.contains("part.033"),
                "{lacks:?}: {error}"
            );
            assert!(!error.contains("part.032"), "{lacks:?}: {error}");
            holds_only(
                &file.directory,
                &["fixture.zip", "part.033"],
                &format!("{lacks:?}"),
            );
        }
    }
}

/// Where there is neither a hard link nor an exclusive rename, the staged
/// file is renamed over an empty placeholder: the name holds nothing else
/// until the rename and the whole file after it, and no second copy of the
/// file needs room, so files that fill most of the free space publish
/// (#84).
#[test]
fn a_placeholder_takes_the_name_and_the_files_need_no_room_twice() {
    let _lacking = test_file_system::lack(Lacks::HardLinksAndExclusiveRename);
    let file = TempArchive::new(b"");
    let target = DestinationParent::open_file(&file.directory.join("one.bin"), "test").unwrap();
    let staging = StagingZip::new(&target).unwrap();
    let first = staged(&staging, "one.bin", &[1; 1_000]);
    let second = staged(&staging, "two.bin", &[2; 100_000]);
    // Room beside the reserve for less than the second file.
    let _space = test_space::set(FREE_SPACE_RESERVE + 50_000);
    INTRUDE_BEFORE_RENAME.with(|hook| {
        hook.set(Some(|path| {
            assert_eq!(fs::metadata(path).unwrap().len(), 0, "{}", path.display());
        }));
    });
    let published = staging
        .publish_all(&[
            (PathBuf::from("one.bin"), first),
            (PathBuf::from("two.bin"), second),
        ])
        .unwrap();
    assert!(INTRUDE_BEFORE_RENAME.with(std::cell::Cell::take).is_none());
    assert!(
        published
            .iter()
            .all(|file| file.placement == Placement::OverPlaceholder),
        "{published:?}"
    );
    drop(staging);
    assert_eq!(
        fs::read(file.directory.join("one.bin")).unwrap(),
        [1; 1_000]
    );
    assert_eq!(
        fs::read(file.directory.join("two.bin")).unwrap(),
        [2; 100_000]
    );
}

/// Another program's file put under the name in place of the placeholder
/// is never replaced, and the staged file stays to publish under another
/// name; a rename that fails leaves no placeholder behind.
#[test]
fn a_file_put_in_place_of_the_placeholder_is_kept() {
    let _lacking = test_file_system::lack(Lacks::HardLinksAndExclusiveRename);
    let file = TempArchive::new(b"");
    let target = DestinationParent::open_file(&file.directory.join("taken.bin"), "test").unwrap();
    let staging = StagingZip::new(&target).unwrap();
    let key = staged(&staging, "new.bin", b"new bytes");
    INTRUDE_BEFORE_RENAME.with(|hook| {
        hook.set(Some(|path| {
            fs::remove_file(path).unwrap();
            fs::write(path, b"someone else's file").unwrap();
        }));
    });
    let refused = staging.publish_named(Path::new("new.bin"), Path::new("taken.bin"), key);
    assert!(
        matches!(refused, Err(ArchiveError::DestinationChanged)),
        "{refused:?}"
    );
    assert_eq!(
        fs::read(file.directory.join("taken.bin")).unwrap(),
        b"someone else's file"
    );
    let published = staging
        .publish_named(Path::new("new.bin"), Path::new("free.bin"), key)
        .unwrap();
    assert_eq!(published.placement, Placement::OverPlaceholder);
    assert_eq!(
        fs::read(file.directory.join("free.bin")).unwrap(),
        b"new bytes"
    );

    // The staged file is gone when the rename comes: the rename fails and
    // its placeholder is removed again.
    let key = staged(&staging, "gone.bin", b"gone");
    INTRUDE_BEFORE_RENAME.with(|hook| {
        hook.set(Some(|path| {
            for entry in fs::read_dir(path.parent().unwrap()).unwrap() {
                let staged = entry.unwrap().path().join("gone.bin");
                if staged.exists() {
                    fs::remove_file(staged).unwrap();
                }
            }
        }));
    });
    let failed = staging.publish_named(Path::new("gone.bin"), Path::new("gone.bin"), key);
    assert!(failed.is_err(), "{failed:?}");
    assert!(!file.directory.join("gone.bin").exists());
}

/// A list of the entries is one more new file (#1058).
#[test]
fn a_listing_is_published_where_the_file_system_has_no_hard_links() {
    use super::super::listing::{
        ListingFormat, ListingLimits, ListingRequest, export_listing_inner,
    };

    let bytes = zip_fixture(&[EntryFixture::stored(b"file.txt", b"payload")], b"").bytes;
    for lacks in MODES {
        let _lacking = test_file_system::lack(lacks);
        let file = TempArchive::new(&bytes);
        let snapshot = file.open();
        let output = file.directory.join("list.csv");
        let export = |before_publish: &dyn Fn()| {
            export_listing_inner(
                &snapshot,
                &ListingRequest::all(&snapshot),
                ListingFormat::Csv,
                &output,
                &ListingLimits::default(),
                &CancellationToken::new(),
                &WorkProgressSink::default(),
                before_publish,
            )
        };
        let taken = export(&|| fs::write(&output, b"someone else's file").unwrap());
        assert!(
            matches!(taken, Err(ArchiveError::DestinationExists(_))),
            "{lacks:?}: {taken:?}"
        );
        assert_eq!(
            fs::read(&output).unwrap(),
            b"someone else's file",
            "{lacks:?}"
        );
        fs::remove_file(&output).unwrap();
        export(&|| {}).unwrap_or_else(|error| panic!("{lacks:?}: {error}"));
        assert!(!fs::read(&output).unwrap().is_empty(), "{lacks:?}");
        let source = file.path.file_name().unwrap().to_string_lossy();
        holds_only(
            &file.directory,
            &[&source, "list.csv"],
            &format!("{lacks:?}"),
        );
    }
}

/// Run the operations on a real volume: set `ARCFORGE_FAT_TEST_DIR` to an
/// empty folder on FAT or exFAT, or on NFS, SMB or FUSE, where a file that
/// is open keeps its folder, and run the ignored tests. FAT on macOS:
/// `hdiutil create -size 200m -fs MS-DOS -volname T t.dmg` (or `-fs ExFAT`),
/// `hdiutil attach t.dmg`. On Linux: `mkfs.vfat` on an image mounted with
/// `-o loop`.
#[test]
#[ignore = "needs ARCFORGE_FAT_TEST_DIR, a folder on a FAT, exFAT or network volume"]
fn fat_volume_publication() {
    let root = PathBuf::from(
        std::env::var_os("ARCFORGE_FAT_TEST_DIR").expect("ARCFORGE_FAT_TEST_DIR is set"),
    );
    let folder = root.join(format!(
        "arcforge-fat-{}-{}",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&folder).unwrap();
    every_publication(&folder, "FAT");
    let second = folder.join("every writer");
    fs::create_dir(&second).unwrap();
    super::private_folders::every_writer(&second, "volume");
    remove_tree(&folder);
}

/// Remove a test's folder from a real volume. NFS on macOS leaves names out
/// of a listing while other names are removed, so one pass can leave files.
pub(super) fn remove_tree(folder: &Path) {
    let mut passes = 0;
    while let Err(error) = fs::remove_dir_all(folder) {
        passes += 1;
        assert!(
            error.kind() == std::io::ErrorKind::DirectoryNotEmpty && passes < 20,
            "{error}"
        );
    }
}
