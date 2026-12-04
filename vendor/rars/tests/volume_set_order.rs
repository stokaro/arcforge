//! A volume set given whole, with a volume left out, two swapped or one given
//! twice, is refused by every extraction entry point with the volume-order
//! error `test_volumes_with_options` gives, before any member is opened.
//!
//! The sets are copied from `tests/fixtures` into a scratch directory and
//! damaged there, so the volumes are read from files as a caller would.

#[path = "support/fixtures.rs"]
mod fixtures;
#[path = "support/scratch.rs"]
mod scratch;

use fixtures::fixture;
use rars::{
    Archive, ArchiveMember, ArchiveReadOptions, ArchiveReader, Error, ExtractDirOptions,
    ExtractedLink, ExtractionErrorAction,
};
use std::cell::Cell;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Mutex;

/// RAR 5 sets, one stored and split, one solid with a member before the split one.
const RAR50_SETS: [&[&str]; 2] = [
    &[
        "rar50/htb_multivol.part1.rar",
        "rar50/htb_multivol.part2.rar",
        "rar50/htb_multivol.part3.rar",
    ],
    &[
        "rar50/solid_multivol.part01.rar",
        "rar50/solid_multivol.part02.rar",
        "rar50/solid_multivol.part03.rar",
        "rar50/solid_multivol.part04.rar",
        "rar50/solid_multivol.part05.rar",
        "rar50/solid_multivol.part06.rar",
    ],
];

/// RAR 4.20 records each volume's number in its end block; RAR 3.00 does not.
const RAR40_SET: &[&str] = &[
    "rar15_40/rar300/rev_newstyle.part1.rar",
    "rar15_40/rar300/rev_newstyle.part2.rar",
    "rar15_40/rar300/rev_newstyle.part3.rar",
    "rar15_40/rar300/rev_newstyle.part4.rar",
];

#[derive(Debug, Clone, Copy)]
enum Damage {
    /// The second volume is deleted.
    Missing,
    /// The second and third volumes trade places.
    Swapped,
    /// A copy of the second volume follows it.
    Duplicated,
}

impl Damage {
    const ALL: [Self; 3] = [Self::Missing, Self::Swapped, Self::Duplicated];

    /// The volume, counting from 0, that does not follow the one before.
    fn first_wrong(self) -> usize {
        match self {
            Self::Missing | Self::Swapped => 1,
            Self::Duplicated => 2,
        }
    }
}

/// Copies a fixture set into `dir`, damages it there and returns the files in
/// the order a caller would hand them over.
fn damaged_copy(dir: &Path, set: &[&str], damage: Damage) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = set
        .iter()
        .map(|name| {
            let source = fixture(name);
            let copy = dir.join(source.file_name().unwrap());
            std::fs::copy(&source, &copy).unwrap();
            copy
        })
        .collect();
    match damage {
        Damage::Missing => {
            std::fs::remove_file(paths.remove(1)).unwrap();
        }
        Damage::Swapped => paths.swap(1, 2),
        Damage::Duplicated => {
            let copy = dir.join("copy of the second volume.rar");
            std::fs::copy(&paths[1], &copy).unwrap();
            paths.insert(2, copy);
        }
    }
    paths
}

fn open_all(paths: &[PathBuf]) -> Vec<Archive> {
    paths
        .iter()
        .map(|path| ArchiveReader::read_path(path).unwrap())
        .collect()
}

fn assert_out_of_order(result: rars::Result<()>, index: usize, what: &str) {
    match &result {
        Err(error @ Error::InVolume { index: at, .. })
            if *at == index && error.root_cause() == &Error::VolumeOutOfOrder => {}
        _ => panic!("{what}: expected volume {index} out of order, got {result:?}"),
    }
}

/// Counts the members an entry point asks to write.
struct Opened(Cell<usize>);

impl Opened {
    fn new() -> Self {
        Self(Cell::new(0))
    }

    fn open(&self) -> rars::Result<Box<dyn Write>> {
        self.0.set(self.0.get() + 1);
        Ok(Box::new(std::io::sink()))
    }

    fn assert_none(&self, what: &str) {
        assert_eq!(
            self.0.get(),
            0,
            "{what}: a member was opened before the refusal"
        );
    }
}

/// The entry points that take any family.
fn check_common(archives: &[Archive], dir: &Path, damage: Damage, what: &str) {
    let index = damage.first_wrong();
    let tested = rars::test_volumes_with_options(archives, ArchiveReadOptions::new());
    assert_out_of_order(
        tested.clone(),
        index,
        &format!("{what}: test_volumes_with_options"),
    );

    let opened = Opened::new();
    let links = Cell::new(0);
    let result = rars::extract_volumes_with_links(
        archives,
        ArchiveReadOptions::new(),
        |_| opened.open(),
        |_, _: ExtractedLink<'_>| {
            links.set(links.get() + 1);
            Ok(())
        },
    );
    assert_eq!(result, tested, "{what}: extract_volumes_with_links");
    opened.assert_none(&format!("{what}: extract_volumes_with_links"));
    assert_eq!(
        links.get(),
        0,
        "{what}: extract_volumes_with_links made a link"
    );

    let opened = Opened::new();
    let result = rars::extract_volumes_to(archives, None, |_| opened.open());
    assert_eq!(result, tested, "{what}: extract_volumes_to");
    opened.assert_none(&format!("{what}: extract_volumes_to"));

    let out = dir.join("out");
    let result = rars::extract_volumes_to_dir(archives, &out, &ExtractDirOptions::default());
    assert_eq!(result.map(drop), tested, "{what}: extract_volumes_to_dir");
    let written = std::fs::read_dir(&out).map_or(0, |entries| entries.count());
    assert_eq!(
        written, 0,
        "{what}: extract_volumes_to_dir wrote into {out:?}"
    );
}

#[test]
fn a_rar5_set_with_a_volume_missing_swapped_or_twice_is_refused_before_decoding() {
    for set in RAR50_SETS {
        for damage in Damage::ALL {
            let what = format!("{} {damage:?}", set[0]);
            let dir = scratch::case("rar5-volume-order");
            let archives = open_all(&damaged_copy(&dir, set, damage));
            check_common(&archives, &dir, damage, &what);

            let typed: Vec<rars::rar50::Archive> = archives
                .iter()
                .map(|archive| match archive {
                    Archive::Rar50Plus(archive) => archive.clone(),
                    _ => panic!("{what}: a RAR 5 volume"),
                })
                .collect();
            let index = damage.first_wrong();
            let opened = Opened::new();
            let result = rars::rar50::extract_volumes_to(&typed, ArchiveReadOptions::new(), |_| {
                opened.open()
            });
            assert_out_of_order(result, index, &format!("{what}: rar50::extract_volumes_to"));
            opened.assert_none(&format!("{what}: rar50::extract_volumes_to"));

            let opened = Opened::new();
            let result = rars::rar50::extract_volumes_to_with_redirections(
                &typed,
                ArchiveReadOptions::new(),
                |_| opened.open(),
                |_, _| Ok(()),
            );
            assert_out_of_order(
                result,
                index,
                &format!("{what}: rar50::extract_volumes_to_with_redirections"),
            );
            opened.assert_none(&format!(
                "{what}: rar50::extract_volumes_to_with_redirections"
            ));
        }
    }
}

#[test]
fn a_numbered_rar4_set_with_a_volume_missing_swapped_or_twice_is_refused_before_decoding() {
    for damage in Damage::ALL {
        let what = format!("{} {damage:?}", RAR40_SET[0]);
        let dir = scratch::case("rar4-volume-order");
        let archives = open_all(&damaged_copy(&dir, RAR40_SET, damage));
        check_common(&archives, &dir, damage, &what);

        let typed: Vec<rars::rar15_40::Archive> = archives
            .iter()
            .map(|archive| match archive {
                Archive::Rar15To40(archive) => archive.clone(),
                _ => panic!("{what}: a RAR 4 volume"),
            })
            .collect();
        let opened = Opened::new();
        let result = rars::rar15_40::extract_volumes_to(&typed, ArchiveReadOptions::new(), |_| {
            opened.open()
        });
        assert_out_of_order(
            result,
            damage.first_wrong(),
            &format!("{what}: rar15_40::extract_volumes_to"),
        );
        opened.assert_none(&format!("{what}: rar15_40::extract_volumes_to"));
    }
}

#[test]
fn the_undamaged_sets_still_extract_through_every_entry_point() {
    for set in RAR50_SETS.into_iter().chain([RAR40_SET]) {
        let dir = scratch::case("volume-order-intact");
        let paths: Vec<PathBuf> = set.iter().map(fixture).collect();
        let archives = open_all(&paths);
        rars::test_volumes_with_options(&archives, ArchiveReadOptions::new()).unwrap();
        let opened = Opened::new();
        rars::extract_volumes_with_links(
            &archives,
            ArchiveReadOptions::new(),
            |_| opened.open(),
            |_, _| Ok(()),
        )
        .unwrap();
        assert!(opened.0.get() > 0, "{}", set[0]);
        let extracted =
            rars::extract_volumes_to_dir(&archives, dir.join("out"), &ExtractDirOptions::default())
                .unwrap();
        assert!(!extracted.paths.is_empty(), "{}", set[0]);
    }
}

fn rar50(archives: &[Archive]) -> Vec<rars::rar50::Archive> {
    archives
        .iter()
        .map(|archive| match archive {
            Archive::Rar50Plus(archive) => archive.clone(),
            _ => panic!("a RAR 5 volume"),
        })
        .collect()
}

fn rar15_40(archives: &[Archive]) -> Vec<rars::rar15_40::Archive> {
    archives
        .iter()
        .map(|archive| match archive {
            Archive::Rar15To40(archive) => archive.clone(),
            _ => panic!("a RAR 4 volume"),
        })
        .collect()
}

/// A RAR 5 first volume records no number. Given again later in its set it
/// does not follow the volume before, and the error names it, not the volume
/// after it.
#[test]
fn a_rar5_first_volume_given_again_later_is_out_of_order() {
    let set = RAR50_SETS[0];
    for (order, wrong) in [
        (&[0, 0, 1, 2][..], 1),
        (&[0, 0][..], 1),
        (&[0, 1, 0, 2][..], 2),
    ] {
        let what = format!("htb_multivol volumes {order:?}");
        let archives: Vec<Archive> = order
            .iter()
            .map(|&index| ArchiveReader::read_path(fixture(set[index])).unwrap())
            .collect();
        assert_out_of_order(
            rars::test_volumes_with_options(&archives, ArchiveReadOptions::new()),
            wrong,
            &format!("{what}: test_volumes_with_options"),
        );
        let opened = Opened::new();
        let result =
            rars::rar50::extract_volumes_to(&rar50(&archives), ArchiveReadOptions::new(), |_| {
                opened.open()
            });
        assert_out_of_order(result, wrong, &format!("{what}: rar50::extract_volumes_to"));
        opened.assert_none(&format!("{what}: rar50::extract_volumes_to"));
    }
}

/// Counts the bytes written to every member output.
#[derive(Clone, Default)]
struct Counted(Rc<Cell<u64>>);

impl Write for Counted {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.set(self.0.get() + buf.len() as u64);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Runs `extract` with every member written to one counter, and checks that
/// a member was opened and given bytes before the gap's error came, to the
/// handler or as the call's result.
fn assert_salvaged(
    what: &str,
    errors: &Mutex<Vec<Error>>,
    extract: impl FnOnce(&mut dyn FnMut() -> Box<dyn Write>) -> rars::Result<()>,
) {
    let written = Counted::default();
    let opened = Cell::new(0);
    let mut open = || -> Box<dyn Write> {
        opened.set(opened.get() + 1);
        Box::new(written.clone())
    };
    let result = extract(&mut open);
    assert!(opened.get() > 0, "{what}: the split member was not opened");
    assert!(
        written.0.get() > 0,
        "{what}: nothing before the gap was delivered"
    );
    let mut errors = std::mem::take(&mut *errors.lock().unwrap());
    errors.extend(result.err());
    assert!(
        errors
            .iter()
            .any(|error| error.root_cause() == &Error::VolumeOutOfOrder),
        "{what}: the gap was not reported: {errors:?}"
    );
}

/// Salvaging, a set with a volume missing is not refused before decoding: the
/// member split across the gap gets what decodes from the volumes before it,
/// then the gap's error, as `ArchiveReadOptions::with_salvage` promises.
/// Before, the check before decoding refused the set and nothing was opened.
#[test]
fn salvaging_a_set_with_a_volume_missing_reads_up_to_the_gap() {
    for set in [RAR50_SETS[0], RAR40_SET] {
        let dir = scratch::case("volume-order-salvage");
        let archives = open_all(&damaged_copy(&dir, set, Damage::Missing));
        let errors = Mutex::new(Vec::new());
        let handler = |_: &ArchiveMember, error: &Error| {
            errors.lock().unwrap().push(error.clone());
            Ok(ExtractionErrorAction::Continue)
        };
        let options = ArchiveReadOptions::new()
            .with_salvage(true)
            .with_member_error_handler(&handler);
        assert_salvaged(
            &format!("{} extract_volumes_with_links", set[0]),
            &errors,
            |open| {
                rars::extract_volumes_with_links(&archives, options, |_| Ok(open()), |_, _| Ok(()))
            },
        );
        let what = format!("{} typed extract_volumes_to", set[0]);
        match &archives[0] {
            Archive::Rar50Plus(_) => assert_salvaged(&what, &errors, |open| {
                rars::rar50::extract_volumes_to(&rar50(&archives), options, |_| Ok(open()))
            }),
            _ => assert_salvaged(&what, &errors, |open| {
                rars::rar15_40::extract_volumes_to(&rar15_40(&archives), options, |_| Ok(open()))
            }),
        }
    }
}
