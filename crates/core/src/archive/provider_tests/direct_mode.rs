//! Which archives Direct Mode is offered for (#102): those whose verified
//! save over their own file ArcForge repeats after each edit at about the
//! cost of the change. Solid archives, volume sets and compressed TARs are
//! left out, with the reason the desktop app and the CLI show.

use super::super::rar::{RarVersion, RarWriteOptions};
use super::super::sevenz::SevenZipWriteOptions;
use super::super::tar::{TarVariant, TarWriteOptions};
use super::*;

/// Two files to archive, one of them too random to compress, in a folder
/// of the test's own.
fn inputs(folder: &Path) -> NewArchiveInputs {
    let input = folder.join("input");
    fs::create_dir_all(input.join("docs")).unwrap();
    fs::write(input.join("docs/readme.txt"), b"plain text\n".repeat(400)).unwrap();
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let noise: Vec<u8> = (0..40_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        })
        .collect();
    fs::write(input.join("noise.bin"), noise).unwrap();
    plan_new_archive_inputs(&[input], &InputLimits::default(), &CancellationToken::new()).unwrap()
}

fn created(folder: &Path, name: &str, format: CreateFormat) -> ArchiveSnapshot {
    let destination = folder.join(name);
    let created = create_archive(
        &inputs(folder),
        &destination,
        &CreateOptions {
            format,
            ..CreateOptions::default()
        },
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap_or_else(|error| panic!("create {name}: {error}"));
    // A volume set is opened from its first volume.
    let opened = created
        .report
        .volumes
        .first()
        .cloned()
        .unwrap_or(destination);
    open_archive(
        &opened,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap_or_else(|error| panic!("open {name}: {error}"))
}

fn rar(solid: bool, volume_size: Option<u64>) -> CreateFormat {
    CreateFormat::Rar(RarWriteOptions {
        version: RarVersion::Rar5,
        level: 1,
        solid,
        volume_size,
        recovery_record: None,
        recovery_volumes: None,
    })
}

fn sevenz(solid: bool) -> CreateFormat {
    CreateFormat::SevenZip(SevenZipWriteOptions {
        solid,
        ..SevenZipWriteOptions::level(1)
    })
}

fn reason(snapshot: &ArchiveSnapshot) -> String {
    let direct = snapshot.direct_mode();
    assert!(!direct.available, "{direct:?}");
    direct.reason.expect("an unavailable Direct Mode says why")
}

#[test]
fn direct_mode_is_offered_where_a_save_costs_about_the_change() {
    let place = TempArchive::new(b"");
    let folder = &place.directory;
    let tar = CreateFormat::Tar(TarWriteOptions {
        variant: TarVariant::Pax,
        compression: None,
    });
    for (name, format) in [
        ("plain.zip", CreateFormat::Zip),
        ("plain.tar", tar),
        ("files.7z", sevenz(false)),
        ("files.rar", rar(false, None)),
    ] {
        let snapshot = created(folder, name, format);
        assert_eq!(
            snapshot.direct_mode(),
            DirectMode {
                available: true,
                reason: None
            },
            "{name}"
        );
    }
}

#[test]
fn direct_mode_is_not_offered_where_each_save_rewrites_much_more() {
    let place = TempArchive::new(b"");
    let folder = &place.directory;
    let solid = reason(&created(folder, "solid.7z", sevenz(true)));
    assert!(solid.starts_with("The archive is solid"), "{solid}");
    assert!(solid.ends_with('.'), "{solid}");

    let solid_rar = reason(&created(folder, "solid.rar", rar(true, None)));
    assert!(solid_rar.contains("solid"), "{solid_rar}");

    let compressed = reason(&created(
        folder,
        "files.tar.gz",
        CreateFormat::Tar(TarWriteOptions::default()),
    ));
    assert_eq!(
        compressed,
        "The archive is a TAR compressed with gzip, so each save would compress all of it again."
    );

    // ArcForge reads a RAR volume set but does not edit it; Direct Mode
    // gives the reason the provider gives.
    let volumes = reason(&created(folder, "set.rar", rar(false, Some(20_000))));
    assert!(volumes.contains("volume set"), "{volumes}");
}

#[test]
fn direct_mode_is_not_offered_inside_another_archive() {
    let inner = zip_fixture(&[EntryFixture::stored(b"a.txt", b"inner payload")], b"");
    let outer = zip_fixture(&[EntryFixture::stored(b"inner.zip", &inner.bytes)], b"");
    let file = TempArchive::new(&outer.bytes);
    let snapshot = file.open();
    assert!(snapshot.direct_mode().available);
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let budget = source::TraversalBudget::new(
        source::TraversalLimits::default(),
        &CancellationToken::new(),
    );
    let request = source::OpenRequest::new(&policy, &limits, &budget);
    let nested = builtin_registry()
        .open_nested(&snapshot, snapshot.entries[0].id, &request)
        .expect("open the inner ZIP");
    let reason = reason(&nested);
    assert!(reason.contains("inside"), "{reason}");
}
