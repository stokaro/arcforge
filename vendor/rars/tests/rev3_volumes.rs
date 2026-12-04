//! Rebuilding RAR 3 volume sets from their recovery volumes (`.rev`).
//!
//! `rev_newstyle` is a RAR 4.20 set of four data volumes and two recovery
//! volumes with trailers; `rev_oldstyle` a RAR 3.00 one, whose recovery
//! volumes have none; `rev_header_encrypted` a RAR 6.24 set with encrypted
//! headers. Damage is applied to copies at test time.
#![cfg(feature = "recovery")]

#[path = "support/fixtures.rs"]
mod fixtures;

use fixtures::fixture;
use rars::crc32::crc32;
use rars::rar15_40::{repair_rev3_volumes_to, Archive, Block, Rev3Volume};
use rars::Error;

fn read(name: &str) -> Vec<u8> {
    std::fs::read(fixture(format!("rar15_40/rar300/{name}"))).unwrap()
}

fn new_style_volumes() -> Vec<Vec<u8>> {
    (1..=4)
        .map(|part| read(&format!("rev_newstyle.part{part}.rar")))
        .collect()
}

fn new_style_recovery() -> [Vec<u8>; 2] {
    [
        read("rev_newstyle.part1.rev"),
        read("rev_newstyle.part2.rev"),
    ]
}

/// Inverts `len` bytes from the middle of `bytes`.
fn damage(bytes: &mut [u8], len: usize) {
    let start = bytes.len() / 2 - len / 2;
    for byte in &mut bytes[start..start + len] {
        *byte = !*byte;
    }
}

fn repair(
    data_volumes: &[Option<&[u8]>],
    recovery_volumes: &[Rev3Volume<'_>],
) -> rars::Result<Vec<Vec<u8>>> {
    repair_within(data_volumes, recovery_volumes, u64::MAX)
}

fn repair_within(
    data_volumes: &[Option<&[u8]>],
    recovery_volumes: &[Rev3Volume<'_>],
    max_rebuilt_bytes: u64,
) -> rars::Result<Vec<Vec<u8>>> {
    let mut written = Vec::new();
    repair_rev3_volumes_to(
        data_volumes,
        recovery_volumes,
        max_rebuilt_bytes,
        |index, bytes| {
            assert_eq!(index, written.len(), "volumes are written in order");
            written.push(bytes.to_vec());
            Ok(())
        },
    )?;
    Ok(written)
}

/// Repairs, and checks that nothing was written when it fails.
fn refused(data_volumes: &[Option<&[u8]>], recovery_volumes: &[Rev3Volume<'_>]) -> Error {
    repair_rev3_volumes_to(data_volumes, recovery_volumes, u64::MAX, |index, _| {
        panic!("volume {index} written by a refused repair")
    })
    .unwrap_err()
}

fn given(volumes: &[Vec<u8>]) -> Vec<Option<&[u8]>> {
    volumes
        .iter()
        .map(|volume| Some(volume.as_slice()))
        .collect()
}

#[test]
fn the_trailer_gives_the_set_the_place_and_a_checked_crc32() {
    let [first, second] = new_style_recovery();
    let parsed = Rev3Volume::parse(&first).unwrap();
    assert_eq!(parsed.data_count(), 4);
    assert_eq!(parsed.recovery_count(), 2);
    assert_eq!(parsed.recovery_index(), 0);
    assert_eq!(parsed.crc32(), Some(0xb0d6_2673));
    assert_eq!(parsed.payload(), &first[..first.len() - 7]);
    assert_eq!(Rev3Volume::parse(&second).unwrap().recovery_index(), 1);

    let mut damaged = first.clone();
    damage(&mut damaged, 64);
    assert!(matches!(
        Rev3Volume::parse(&damaged),
        Err(Error::Crc32Mismatch {
            expected: 0xb0d6_2673,
            ..
        })
    ));
    assert_eq!(Rev3Volume::parse(&first[..7]), Err(Error::TooShort));
}

#[test]
fn a_deleted_volume_is_rebuilt_byte_for_byte_from_a_whole_recovery_volume() {
    let volumes = new_style_volumes();
    let [first, second] = new_style_recovery();
    for rev in [&first, &second] {
        let mut data = given(&volumes);
        data[1] = None;
        let repaired = repair(&data, &[Rev3Volume::parse(rev).unwrap()]).unwrap();
        assert_eq!(repaired, volumes);
    }
    // The last volume is shorter than the recovery data.
    let mut data = given(&volumes);
    data[3] = None;
    let repaired = repair(&data, &[Rev3Volume::parse(&first).unwrap()]).unwrap();
    assert_eq!(repaired, volumes);
}

#[test]
fn a_damaged_recovery_volume_is_left_out_and_the_other_one_used() {
    let volumes = new_style_volumes();
    let [mut first, second] = new_style_recovery();
    damage(&mut first, 64);
    let recovery: Vec<Rev3Volume<'_>> = [&first, &second]
        .into_iter()
        .filter_map(|rev| Rev3Volume::parse(rev).ok())
        .collect();
    assert_eq!(recovery.len(), 1);

    let mut data = given(&volumes);
    data[1] = None;
    assert_eq!(repair(&data, &recovery).unwrap(), volumes);
}

#[test]
fn a_damaged_data_volume_is_rebuilt_like_a_missing_one() {
    let volumes = new_style_volumes();
    let [first, second] = new_style_recovery();
    let recovery = [
        Rev3Volume::parse(&first).unwrap(),
        Rev3Volume::parse(&second).unwrap(),
    ];

    // Damage in the packed data, which only the end block's CRC32 covers.
    let mut damaged = volumes[2].clone();
    damage(&mut damaged, 64);
    Archive::parse(&damaged).expect("the headers are intact");
    let mut data = given(&volumes);
    data[2] = Some(&damaged);
    assert_eq!(repair(&data, &recovery[1..]).unwrap(), volumes);

    // With a volume deleted as well, both recovery volumes are needed.
    data[0] = None;
    assert_eq!(repair(&data, &recovery).unwrap(), volumes);

    // Damage in a header.
    let mut header = volumes[1].clone();
    header[10] ^= 0x40;
    let mut data = given(&volumes);
    data[1] = Some(&header);
    assert_eq!(repair(&data, &recovery[..1]).unwrap(), volumes);
}

#[test]
fn volumes_given_in_each_others_places_are_rebuilt_in_their_own() {
    let volumes = new_style_volumes();
    let [first, second] = new_style_recovery();
    let recovery = [
        Rev3Volume::parse(&first).unwrap(),
        Rev3Volume::parse(&second).unwrap(),
    ];
    let mut data = given(&volumes);
    data.swap(1, 2);
    assert_eq!(repair(&data, &recovery).unwrap(), volumes);
}

#[test]
fn damage_that_leaves_too_few_recovery_volumes_is_refused() {
    let volumes = new_style_volumes();
    let [mut first, second] = new_style_recovery();
    damage(&mut first, 64);
    let recovery: Vec<Rev3Volume<'_>> = [&first, &second]
        .into_iter()
        .filter_map(|rev| Rev3Volume::parse(rev).ok())
        .collect();
    let mut damaged = volumes[2].clone();
    damage(&mut damaged, 64);
    let mut data = given(&volumes);
    data[1] = None;
    data[2] = Some(&damaged);

    let error = refused(&data, &recovery);
    assert_eq!(
        error.to_string(),
        "RAR 3 recovery data cannot repair this many erasures"
    );
}

/// A volume can carry a CRC32 that matches although it is not the one the
/// recovery data was made from. The volume rebuilt from it is checked too.
#[test]
fn a_rebuilt_volume_that_fails_its_own_crc32_is_refused() {
    let volumes = new_style_volumes();
    let [first, _] = new_style_recovery();
    // The last volume is short, so what changes in it lands in the second
    // volume's packed data, past its headers.
    let mut altered = volumes[3].clone();
    let archive = Archive::parse(&altered).unwrap();
    let end = archive
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::End(end) => Some(end.block.offset),
            _ => None,
        })
        .unwrap();
    let packed = archive.files().next().unwrap().packed_range.clone();
    altered[packed.start + 10] ^= 1;
    // The end block's data CRC32, then its own header CRC.
    let data_crc = crc32(&altered[..end]);
    altered[end + 7..end + 11].copy_from_slice(&data_crc.to_le_bytes());
    let head_size = usize::from(u16::from_le_bytes([altered[end + 5], altered[end + 6]]));
    let head_crc = (crc32(&altered[end + 2..end + head_size]) & 0xffff) as u16;
    altered[end..end + 2].copy_from_slice(&head_crc.to_le_bytes());
    Archive::parse(&altered).expect("a volume that checks out");

    let mut data = given(&volumes);
    data[1] = None;
    data[3] = Some(&altered);
    let error = refused(&data, &[Rev3Volume::parse(&first).unwrap()]);
    assert!(
        matches!(&error, Error::InVolume { index: 1, source }
            if matches!(**source, Error::Crc32Mismatch { .. })),
        "{error:?}"
    );
}

#[test]
fn recovery_volumes_must_describe_the_set_they_are_given_with() {
    let volumes = new_style_volumes();
    let [first, second] = new_style_recovery();
    let parsed = Rev3Volume::parse(&first).unwrap();
    let mut data = given(&volumes);
    data[1] = None;

    assert_eq!(
        refused(&data[..3], &[parsed]),
        Error::InvalidHeader("RAR 3 recovery volumes cover a different number of data volumes")
    );
    assert_eq!(
        refused(&data, &[parsed, parsed]),
        Error::InvalidHeader("RAR 3 recovery volume set contains a recovery volume twice")
    );
    let old = read("rev_oldstyle.part4_2_1.rev");
    let old = Rev3Volume::old_style(&old, 4, 2, 1).unwrap();
    assert_eq!(
        refused(&data, &[Rev3Volume::parse(&second).unwrap(), old]),
        Error::InvalidHeader("RAR 3 recovery volumes belong to different sets")
    );
    assert_eq!(
        refused(&data, &[]),
        Error::InvalidHeader("RAR 3 recovery volume set is empty")
    );
}

#[test]
fn a_rar3_0_recovery_volume_takes_its_numbers_from_its_name() {
    let volumes: Vec<Vec<u8>> = (1..=4)
        .map(|part| read(&format!("rev_oldstyle.part{part}.rar")))
        .collect();
    let first = read("rev_oldstyle.part4_2_1.rev");
    let second = read("rev_oldstyle.part4_2_2.rev");
    let recovery = [
        Rev3Volume::old_style(&first, 4, 2, 0).unwrap(),
        Rev3Volume::old_style(&second, 4, 2, 1).unwrap(),
    ];
    assert_eq!(recovery[0].crc32(), None);
    assert_eq!(recovery[0].payload(), first.as_slice());

    let mut data = given(&volumes);
    data[1] = None;
    data[3] = None;
    assert_eq!(repair(&data, &recovery).unwrap(), volumes);

    // A recovery volume with a trailer is not taken as one without.
    let [new_style, _] = new_style_recovery();
    assert!(matches!(
        Rev3Volume::old_style(&new_style, 4, 2, 0),
        Err(Error::InvalidArgument(_))
    ));
    assert!(matches!(
        Rev3Volume::old_style(&first, 4, 2, 2),
        Err(Error::InvalidHeader(_))
    ));
    assert!(matches!(
        Rev3Volume::old_style(&first, 250, 6, 0),
        Err(Error::InvalidHeader(_))
    ));
}

/// RAR 3.0 volumes record no CRC32, so a rebuilt one is checked as far as
/// its headers. Damage to a recovery volume over a header shows there.
#[test]
fn a_rar3_0_volume_rebuilt_with_broken_headers_is_refused() {
    let volumes: Vec<Vec<u8>> = (1..=4)
        .map(|part| read(&format!("rev_oldstyle.part{part}.rar")))
        .collect();
    let mut first = read("rev_oldstyle.part4_2_1.rev");
    first[..32].iter_mut().for_each(|byte| *byte = !*byte);
    let recovery = [Rev3Volume::old_style(&first, 4, 2, 0).unwrap()];
    let mut data = given(&volumes);
    data[1] = None;

    let error = refused(&data, &recovery);
    assert!(
        matches!(&error, Error::InVolume { index: 1, .. }),
        "{error:?}"
    );
}

/// Where the end block of a RAR 1.5 to 4 volume starts.
fn end_block_offset(volume: &[u8]) -> usize {
    Archive::parse(volume)
        .unwrap()
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::End(end) => Some(end.block.offset),
            _ => None,
        })
        .unwrap()
}

/// In a set whose recovery volumes have trailers, every data volume ends in
/// an end block. A volume cut just before it still has whole headers, but it
/// is damaged and is rebuilt, alone or with another volume missing.
#[test]
fn a_volume_cut_at_its_end_block_is_rebuilt() {
    let volumes = new_style_volumes();
    let [first, second] = new_style_recovery();
    let recovery = [
        Rev3Volume::parse(&first).unwrap(),
        Rev3Volume::parse(&second).unwrap(),
    ];
    let cut = &volumes[1][..end_block_offset(&volumes[1])];
    Archive::parse(cut).expect("the headers before the end block are whole");

    let mut data = given(&volumes);
    data[1] = Some(cut);
    assert_eq!(repair(&data, &recovery[..1]).unwrap(), volumes);
    // Before, the cut volume was taken as whole: alone it was written back
    // as it was, and with another missing the rebuild failed as too short.
    data[3] = None;
    assert_eq!(repair(&data, &recovery).unwrap(), volumes);
}

fn encrypted(name: &str) -> Vec<u8> {
    std::fs::read(fixture(format!("rar15_40/encrypted/{name}"))).unwrap()
}

/// Without the password nothing in a set with encrypted headers can be
/// checked, so the repair refuses it rather than return bytes it could not
/// check: a missing volume, a damaged one given as present, an intact set,
/// and one whose first volume follows a self-extracting program.
#[test]
fn a_set_with_encrypted_headers_is_refused() {
    let volumes: Vec<Vec<u8>> = (1..=3)
        .map(|part| encrypted(&format!("rev_header_encrypted.part{part}.rar")))
        .collect();
    let recovery_bytes = [
        encrypted("rev_header_encrypted.part1.rev"),
        encrypted("rev_header_encrypted.part2.rev"),
    ];
    let recovery: Vec<Rev3Volume<'_>> = recovery_bytes
        .iter()
        .map(|rev| Rev3Volume::parse(rev).unwrap())
        .collect();
    let assert_refused = |data: &[Option<&[u8]>], what: &str| {
        let error = refused(data, &recovery);
        assert!(
            matches!(error, Error::UnsupportedFamilyFeature { .. }),
            "{what}: {error:?}"
        );
        assert!(
            error.to_string().contains("encrypted headers"),
            "{what}: {error}"
        );
    };

    // Before, the last volume came back as 2048 bytes, not RAR's 1308.
    let mut data = given(&volumes);
    data[2] = None;
    assert_refused(&data, "last volume deleted");

    // Before, this was written back unchanged.
    let mut damaged = volumes[1].clone();
    damage(&mut damaged, 64);
    let mut data = given(&volumes);
    data[1] = Some(&damaged);
    assert_refused(&data, "damaged volume given");

    assert_refused(&given(&volumes), "every volume given");

    let mut sfx = b"MZ".to_vec();
    sfx.resize(4096, 0x90);
    sfx.extend_from_slice(&volumes[0]);
    let mut data = given(&volumes);
    data[0] = Some(&sfx);
    data[2] = None;
    assert_refused(&data, "self-extracting first volume");
}

/// The volumes rebuilt are held until all of them are checked, so the caller
/// bounds them; the volumes given are borrowed and do not count.
#[test]
fn the_rebuilt_volumes_stay_within_the_callers_limit() {
    let volumes = new_style_volumes();
    let [first, second] = new_style_recovery();
    let recovery = [
        Rev3Volume::parse(&first).unwrap(),
        Rev3Volume::parse(&second).unwrap(),
    ];
    let volume_len = first.len() as u64;
    let mut data = given(&volumes);
    data[0] = None;
    data[2] = None;

    let error = repair_within(&data, &recovery, 2 * volume_len - 1).unwrap_err();
    assert_eq!(
        error,
        Error::TotalOutputLimitExceeded {
            limit: 2 * volume_len - 1,
            required: 2 * volume_len,
            used: 0,
        }
    );
    assert_eq!(
        repair_within(&data, &recovery, 2 * volume_len).unwrap(),
        volumes
    );
    // Nothing to rebuild needs no memory.
    assert_eq!(
        repair_within(&given(&volumes), &recovery, 0).unwrap(),
        volumes
    );
}
