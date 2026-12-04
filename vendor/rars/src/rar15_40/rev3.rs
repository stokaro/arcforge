//! RAR 3 recovery volumes (`.rev`), and rebuilding a volume set from them.
//!
//! A recovery volume holds Reed-Solomon parity over the set's data volumes,
//! one byte column at a time ([`crate::recovery::rar3`]). RAR 3.10 and later
//! end each one in 7 bytes the parity does not cover: the number of data
//! volumes less one, the number of recovery volumes less one, the volume's
//! own place among them from 0, and a CRC32 of every byte before the CRC32.
//! The data volumes of such a set end in 7 reserved bytes inside their end
//! blocks, zero when the parity is made, which it does not cover either.
//! RAR 3.0 wrote no trailer: the numbers are in the names
//! (`name_V_R_F.rev`), and nothing records a CRC32.
//!
//! The layout is the one the rar-research notes give (`doc/INTEGRITY_WRITE_SIDE.md`
//! section 3.5), checked against the RAR 3.00 and RAR 4.20 sets in
//! `tests/fixtures/rar15_40/rar300`.

#[cfg(feature = "recovery")]
use super::{first_encrypted_header_offset, Archive, Block, EndHeader};
use crate::crc32::crc32;
#[cfg(feature = "recovery")]
use crate::detect::{find_archive_start, RAR15_SIGNATURE, SFX_SCAN_LIMIT};
use crate::error::{Error, Result};
#[cfg(feature = "recovery")]
use crate::version::ArchiveFamily;

/// The trailer of a RAR 3.10 and later recovery volume.
const TRAILER: usize = 7;

/// The 8-bit code's codeword: data and recovery volumes together.
const MAX_VOLUMES: usize = 255;

/// A RAR 3 recovery volume: its place in its set, and its recovery data.
///
/// Its fields are read through methods, so the numbers the repair relies on
/// are the ones [`Self::parse`] or [`Self::old_style`] checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rev3Volume<'a> {
    data_count: usize,
    recovery_count: usize,
    recovery_index: usize,
    crc32: Option<u32>,
    payload: &'a [u8],
}

impl<'a> Rev3Volume<'a> {
    /// The data volumes in the set.
    pub fn data_count(&self) -> usize {
        self.data_count
    }

    /// The recovery volumes in the set.
    pub fn recovery_count(&self) -> usize {
        self.recovery_count
    }

    /// This volume's place among the recovery volumes, from 0.
    pub fn recovery_index(&self) -> usize {
        self.recovery_index
    }

    /// The CRC32 the trailer records, which this volume matched; `None` for
    /// a RAR 3.0 volume, which records none.
    pub fn crc32(&self) -> Option<u32> {
        self.crc32
    }

    /// The recovery data, without the trailer.
    pub fn payload(&self) -> &'a [u8] {
        self.payload
    }

    /// Reads a recovery volume that RAR 3.10 or later wrote, from the trailer
    /// at its end. A volume whose bytes do not match the trailer's CRC32 is
    /// refused with [`Error::Crc32Mismatch`]; leave it out of the repair.
    pub fn parse(input: &'a [u8]) -> Result<Self> {
        let payload_len = input
            .len()
            .checked_sub(TRAILER)
            .filter(|&len| len > 0)
            .ok_or(Error::TooShort)?;
        let (checked, recorded) = input.split_at(input.len() - 4);
        let expected = u32::from_le_bytes(recorded.try_into().expect("four CRC32 bytes"));
        let actual = crc32(checked);
        if actual != expected {
            return Err(Error::Crc32Mismatch { expected, actual });
        }
        let fields = &input[payload_len..payload_len + 3];
        Self::new(
            &input[..payload_len],
            usize::from(fields[0]) + 1,
            usize::from(fields[1]) + 1,
            usize::from(fields[2]),
            Some(expected),
        )
    }

    /// A recovery volume that RAR 3.0 wrote, which records nothing about
    /// itself: its name, `name_V_R_F.rev`, gives the number of data volumes
    /// `V`, of recovery volumes `R`, and its place `F` counting from 1, so
    /// `recovery_index` is `F - 1`. Nothing in such a volume can show that it
    /// is damaged.
    ///
    /// A volume that ends in a trailer matching its CRC32 is a later one and
    /// is refused, since its trailer would be taken for recovery data.
    pub fn old_style(
        input: &'a [u8],
        data_count: usize,
        recovery_count: usize,
        recovery_index: usize,
    ) -> Result<Self> {
        if Self::parse(input).is_ok() {
            return Err(Error::InvalidArgument(
                "RAR 3 recovery volume has a trailer; read it with Rev3Volume::parse",
            ));
        }
        Self::new(input, data_count, recovery_count, recovery_index, None)
    }

    fn new(
        payload: &'a [u8],
        data_count: usize,
        recovery_count: usize,
        recovery_index: usize,
        crc32: Option<u32>,
    ) -> Result<Self> {
        if payload.is_empty() {
            return Err(Error::TooShort);
        }
        let volume = Self {
            data_count,
            recovery_count,
            recovery_index,
            crc32,
            payload,
        };
        if !volume.numbers_valid() {
            return Err(invalid_numbers());
        }
        Ok(volume)
    }

    /// Whether the set has a data volume, this volume a place among the
    /// recovery volumes, and the whole set no more volumes than RAR 3 counts.
    fn numbers_valid(&self) -> bool {
        self.data_count > 0
            && self.recovery_index < self.recovery_count
            && self
                .data_count
                .checked_add(self.recovery_count)
                .is_some_and(|volumes| volumes <= MAX_VOLUMES)
    }
}

fn invalid_numbers() -> Error {
    Error::InvalidHeader("RAR 3 recovery volume numbers are invalid")
}

/// Rebuilds a RAR 3 volume set from its recovery volumes and hands every data
/// volume to `write`, in order.
///
/// `data_volumes` has one place for each data volume of the set, `None` for
/// one that is missing. A volume given is checked against what its end block
/// records, as versions after RAR 3.00 write it: the CRC32 of its bytes
/// before the end block and its number in the set. In a set whose recovery
/// volumes end in a trailer, every data volume ends in such a block, so one
/// without it, or without either record, is damaged. One that does not match, or whose headers are damaged, is
/// rebuilt like a missing one. Give only recovery volumes that
/// [`Rev3Volume::parse`] accepted, or RAR 3.0 ones; when too few remain for
/// what is missing, the repair is refused.
///
/// Each rebuilt volume is checked the same way, and the repair fails without
/// writing anything if one does not match. A volume given that checks out is
/// written as given. The rebuilt volumes are held in memory until all of
/// them are checked; when they would take more than `max_rebuilt_bytes`,
/// the repair is refused with [`Error::TotalOutputLimitExceeded`].
///
/// A set whose headers are encrypted is refused: without the password its
/// volumes cannot be checked at all. RAR 3.00 writes neither a CRC32 nor a
/// number in its end blocks, so its volumes are checked only as far as their
/// headers, and its recovery volumes not at all. Damage elsewhere in those
/// goes into the result undetected.
pub fn repair_rev3_volumes_to<F>(
    data_volumes: &[Option<&[u8]>],
    recovery_volumes: &[Rev3Volume<'_>],
    max_rebuilt_bytes: u64,
    mut write: F,
) -> Result<()>
where
    F: FnMut(usize, &[u8]) -> Result<()>,
{
    #[cfg(not(feature = "recovery"))]
    {
        let _ = (
            data_volumes,
            recovery_volumes,
            max_rebuilt_bytes,
            &mut write,
        );
        Err(Error::FeatureDisabled {
            feature: "recovery",
        })
    }
    #[cfg(feature = "recovery")]
    {
        let first = recovery_volumes
            .first()
            .ok_or(Error::InvalidHeader("RAR 3 recovery volume set is empty"))?;
        // The constructors check these; a volume made any other way is not
        // trusted with an index into the set or an allocation.
        if recovery_volumes.iter().any(|rev| !rev.numbers_valid()) {
            return Err(invalid_numbers());
        }
        if recovery_volumes.iter().any(|rev| {
            rev.data_count != first.data_count
                || rev.recovery_count != first.recovery_count
                || rev.payload.len() != first.payload.len()
                || rev.crc32.is_some() != first.crc32.is_some()
        }) {
            return Err(Error::InvalidHeader(
                "RAR 3 recovery volumes belong to different sets",
            ));
        }
        if data_volumes.len() != first.data_count {
            return Err(Error::InvalidHeader(
                "RAR 3 recovery volumes cover a different number of data volumes",
            ));
        }
        if data_volumes
            .iter()
            .enumerate()
            .any(|(index, volume)| volume.is_some_and(|volume| headers_encrypted(volume, index)))
        {
            return Err(encrypted_headers());
        }
        let mut seen = vec![false; first.recovery_count];
        if recovery_volumes
            .iter()
            .any(|rev| std::mem::replace(&mut seen[rev.recovery_index], true))
        {
            return Err(Error::InvalidHeader(
                "RAR 3 recovery volume set contains a recovery volume twice",
            ));
        }

        let shard_len = first.payload.len();
        // A set with trailers: past the parity, the end block's reserved
        // bytes, and an end block in every data volume.
        let trailers = first.crc32.is_some();
        let reserved = if trailers { TRAILER } else { 0 };
        let volume_len = shard_len + reserved;
        let shards: Vec<Option<&[u8]>> = data_volumes
            .iter()
            .enumerate()
            .map(|(index, volume)| {
                volume
                    .filter(|volume| {
                        volume.len() <= volume_len
                            && check_data_volume(volume, index, trailers).is_ok()
                    })
                    .map(|volume| &volume[..volume.len().min(shard_len)])
            })
            .collect();
        let missing = shards.iter().filter(|shard| shard.is_none()).count();
        let required = (missing as u64).saturating_mul(volume_len as u64);
        // Too many to rebuild is refused below, with that reason.
        if missing <= recovery_volumes.len() && required > max_rebuilt_bytes {
            return Err(Error::TotalOutputLimitExceeded {
                limit: max_rebuilt_bytes,
                required,
                used: 0,
            });
        }
        let rows: Vec<(usize, &[u8])> = recovery_volumes
            .iter()
            .map(|rev| (rev.recovery_index, rev.payload))
            .collect();
        let decoded = crate::recovery::rar3::reconstruct_missing_data_volumes(
            &shards,
            first.recovery_count,
            &rows,
        )
        .map_err(Error::from)?;

        let mut rebuilt = Vec::with_capacity(data_volumes.len());
        for (index, bytes) in decoded.into_iter().enumerate() {
            let Some(mut bytes) = bytes else {
                rebuilt.push(None);
                continue;
            };
            bytes.resize(volume_len, 0);
            let bytes = truncate_repaired_rev3_volume(bytes);
            check_data_volume(&bytes, index, trailers).map_err(|error| Error::InVolume {
                index,
                source: Box::new(error),
            })?;
            rebuilt.push(Some(bytes));
        }
        for (index, (rebuilt, given)) in rebuilt.iter().zip(data_volumes).enumerate() {
            let bytes = rebuilt
                .as_deref()
                .or(*given)
                .expect("a volume is either given whole or rebuilt");
            write(index, bytes)?;
        }
        Ok(())
    }
}

/// Whether `volume` is the data volume at `index` as it was written, as far
/// as it records: its end block's number in the set and the CRC32 of the
/// bytes before that block, which versions after RAR 3.00 write in a volume
/// (the RAR 4.20 and 6.24 volumes record both). A volume with neither, as
/// RAR 3.00 writes them, passes if its headers do. With `end_required`, as
/// in a set whose recovery volumes have trailers, a volume without an end
/// block, or whose end block records neither, is damaged. One with encrypted
/// headers cannot be read without the password and never passes.
#[cfg(feature = "recovery")]
fn check_data_volume(volume: &[u8], index: usize, end_required: bool) -> Result<()> {
    if headers_encrypted(volume, index) {
        return Err(encrypted_headers());
    }
    let archive = Archive::parse(volume)?;
    if archive.truncation().is_some() || !archive.header_damage().is_empty() {
        return Err(Error::TooShort);
    }
    let Some(end) = archive.blocks.iter().find_map(|block| match block {
        Block::End(end) => Some(end),
        _ => None,
    }) else {
        return if end_required {
            Err(Error::TooShort)
        } else {
            Ok(())
        };
    };
    if end_required && (end.volume_number.is_none() || end.data_crc.is_none()) {
        return Err(Error::InvalidHeader(
            "RAR volume end block records no number or CRC32",
        ));
    }
    if end
        .volume_number
        .is_some_and(|number| usize::from(number) != index)
    {
        return Err(Error::VolumeOutOfOrder);
    }
    if let Some(expected) = end.data_crc {
        let start = archive.sfx_offset + end.block.offset;
        let actual = crc32(volume.get(..start).ok_or(Error::TooShort)?);
        if actual != expected {
            return Err(Error::Crc32Mismatch { expected, actual });
        }
    }
    Ok(())
}

/// Whether `volume` is a RAR 1.5 to 4 volume with encrypted headers. Only
/// the first volume of a set can start with a self-extracting program; a
/// later one is looked at from its first byte, so an archive stored inside
/// it is not taken for it.
#[cfg(feature = "recovery")]
fn headers_encrypted(volume: &[u8], index: usize) -> bool {
    let start = if index == 0 {
        match find_archive_start(volume, SFX_SCAN_LIMIT) {
            Some(start) if start.family == ArchiveFamily::Rar15To40 => start.offset,
            _ => return false,
        }
    } else if volume.starts_with(RAR15_SIGNATURE) {
        0
    } else {
        return false;
    };
    matches!(first_encrypted_header_offset(&volume[start..]), Ok(Some(_)))
}

#[cfg(feature = "recovery")]
fn encrypted_headers() -> Error {
    Error::UnsupportedFamilyFeature {
        family: ArchiveFamily::Rar15To40,
        feature: "rebuilding a volume set with encrypted headers without its password",
    }
}

/// A rebuilt last volume is as long as the longest; RAR wrote nothing past its end block.
#[cfg(feature = "recovery")]
pub(super) fn truncate_repaired_rev3_volume(mut bytes: Vec<u8>) -> Vec<u8> {
    let Ok(archive) = Archive::parse(&bytes) else {
        return bytes;
    };
    let Some(end) = archive.blocks.iter().find_map(|block| match block {
        Block::End(EndHeader { block: end, .. }) => Some(end),
        _ => None,
    }) else {
        return bytes;
    };
    // Successful parsing admitted this end block and its full physical extent.
    let end_size = (u64::from(end.head_size) + end.add_size.unwrap_or(0)) as usize;
    let end_pos = archive.sfx_offset + end.offset + end_size;
    if end_pos < bytes.len() && bytes[end_pos..].iter().all(|&byte| byte == 0) {
        bytes.truncate(end_pos);
    }
    bytes
}

#[cfg(all(test, feature = "recovery"))]
mod tests {
    use super::{invalid_numbers, repair_rev3_volumes_to, Rev3Volume};

    /// Numbers its constructors would refuse are refused by the repair too:
    /// an index past the recovery volumes, a count no set can have, and a
    /// set without data volumes. Before, the first panicked on the index and
    /// the second aborted on the allocation.
    #[test]
    fn the_repair_checks_the_numbers_it_indexes_with() {
        let payload = [0u8; 16];
        let volume = Rev3Volume::old_style(&payload, 2, 1, 0).unwrap();
        let data: [Option<&[u8]>; 2] = [None, Some(&payload)];
        for bad in [
            Rev3Volume {
                recovery_index: 5,
                ..volume
            },
            Rev3Volume {
                recovery_count: usize::MAX,
                ..volume
            },
            Rev3Volume {
                data_count: 0,
                ..volume
            },
        ] {
            let error = repair_rev3_volumes_to(&data, &[bad], u64::MAX, |_, _| {
                panic!("a refused repair wrote a volume")
            })
            .unwrap_err();
            assert_eq!(error, invalid_numbers(), "{bad:?}");
        }
    }
}
