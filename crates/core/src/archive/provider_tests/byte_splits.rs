//! Numbered byte splits of a ZIP and of a 7z (#84): a part cut short is
//! named, and swapped or repeated parts of the right length make an
//! archive that is refused before anything is extracted, as for RAR.

use super::*;

/// Bytes that do not compress.
fn noise(length: usize, seed: u32) -> Vec<u8> {
    let mut state = seed.wrapping_mul(2_654_435_761) | 1;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect()
}

/// `bytes` split into three parts named `base.001` on in a folder of
/// their own, and the folder's owner.
fn three_parts(bytes: &[u8], base: &str) -> (TempArchive, Vec<PathBuf>) {
    let source = TempArchive::new(bytes);
    let report = split_file(
        &source.path,
        &source.directory.join(base),
        (bytes.len() as u64).div_ceil(3),
        &CancellationToken::new(),
        &crate::archive::WorkProgressSink::default(),
    )
    .unwrap();
    fs::remove_file(&source.path).unwrap();
    let parts: Vec<PathBuf> = report.written.iter().map(Into::into).collect();
    assert_eq!(parts.len(), 3);
    (source, parts)
}

fn zip_bytes() -> Vec<u8> {
    zip_fixture(
        &[
            EntryFixture::stored(b"first.bin", &noise(3000, 1)),
            EntryFixture::stored(b"second.bin", &noise(3000, 2)),
            EntryFixture::stored(b"third.bin", &noise(3000, 3)),
        ],
        b"",
    )
    .bytes
}

fn sevenz_bytes() -> Vec<u8> {
    super::sevenz::sevenz_of(&[
        ("first.bin", &noise(3000, 1)),
        ("second.bin", &noise(3000, 2)),
        ("third.bin", &noise(3000, 3)),
    ])
}

/// What a damaged split of `base` does from each of its parts: it does
/// not open, or it opens and Test finds the damage, and extraction stops
/// at the first entry whose data fails its check, reporting that entry as
/// incomplete and completing none after it.
fn refused(base: &str, damage: &str, owner: &TempArchive, parts: &[PathBuf]) {
    for part in parts {
        let label = format!("{base} {damage} from {}", part.display());
        let snapshot = match open_with_limits(part, &ArchiveLimits::user_started()) {
            Err(error) => {
                assert!(!matches!(error, ArchiveError::Io(_)), "{label}: {error:?}");
                continue;
            }
            Ok(snapshot) => snapshot,
        };
        let report = test_archive(
            &snapshot,
            &std::collections::BTreeSet::new(),
            IntegrityMode::Test,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert!(report.damaged > 0, "{label}: {report:?}");
        let out = owner.directory.join("out");
        let _ = fs::remove_dir_all(&out);
        let extracted = extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &out,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(extracted.status, ExtractionStatus::Failed, "{label}");
        let incomplete = extracted
            .incomplete
            .clone()
            .expect("the damaged entry is named");
        assert!(
            extracted
                .completed_entries
                .iter()
                .all(|&id| id < incomplete.entry_id),
            "{label}: {extracted:?}"
        );
    }
}

/// A ZIP and a 7z split into numbered byte parts, as 7-Zip writes 7z
/// volumes: a part cut short is named from every part; swapped parts and
/// a part repeated in place of another have the right lengths, so the
/// archive they make is what fails, by its directory, its signature or
/// its checksums (#84).
#[test]
fn a_cut_swapped_or_repeated_part_of_a_zip_or_7z_split_is_refused() {
    for (base, bytes) in [("Notes.zip", zip_bytes()), ("Notes.7z", sevenz_bytes())] {
        let (_owner, parts) = three_parts(&bytes, base);
        let second = fs::read(&parts[1]).unwrap();
        fs::write(&parts[1], &second[..second.len() - 7]).unwrap();
        for part in &parts {
            match open_with_limits(part, &ArchiveLimits::user_started()) {
                Err(ArchiveError::InvalidArchive(message)) => assert!(
                    message.starts_with(&format!("part 2 (“{base}.002”) is ")),
                    "{message}"
                ),
                other => panic!("{base}: {:?}", other.map(|snapshot| snapshot.entries.len())),
            }
        }
        for damage in [
            "first and second swapped",
            "second and third swapped",
            "first repeated",
            "second repeated",
        ] {
            let (owner, parts) = three_parts(&bytes, base);
            let swap = |one: usize, two: usize| {
                let first = fs::read(&parts[one]).unwrap();
                fs::copy(&parts[two], &parts[one]).unwrap();
                fs::write(&parts[two], first).unwrap();
            };
            match damage {
                "first and second swapped" => swap(0, 1),
                "second and third swapped" => swap(1, 2),
                "first repeated" => {
                    fs::copy(&parts[0], &parts[1]).unwrap();
                }
                _ => {
                    fs::copy(&parts[1], &parts[2]).unwrap();
                }
            }
            refused(base, damage, &owner, &parts);
        }
        // The parts as written open from each of them.
        let (_owner, parts) = three_parts(&bytes, base);
        for part in &parts {
            let snapshot = open_with_limits(part, &ArchiveLimits::user_started()).unwrap();
            assert_eq!(snapshot.entries.len(), 3, "{}", part.display());
        }
    }
}
