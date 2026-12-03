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
use crate::detect::RAR15_SIGNATURE;
use crate::error::{Error, Result};

/// The trailer of a RAR 3.10 and later recovery volume.
const TRAILER: usize = 7;

/// The 8-bit code's codeword: data and recovery volumes together.
const MAX_VOLUMES: usize = 255;

/// A RAR 3 recovery volume: its place in its set, and its recovery data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Rev3Volume<'a> {
    /// The data volumes in the set.
    pub data_count: usize,
    /// The recovery volumes in the set.
    pub recovery_count: usize,
    /// This volume's place among the recovery volumes, from 0.
    pub recovery_index: usize,
    /// The CRC32 the trailer records, which this volume matched; `None` for
    /// a RAR 3.0 volume, which records none.
    pub crc32: Option<u32>,
    /// The recovery data, without the trailer.
    pub payload: &'a [u8],
}

impl<'a> Rev3Volume<'a> {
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
        let volumes = data_count.checked_add(recovery_count);
        if data_count == 0
            || recovery_index >= recovery_count
            || volumes.is_none_or(|volumes| volumes > MAX_VOLUMES)
        {
            return Err(Error::InvalidHeader(
                "RAR 3 recovery volume numbers are invalid",
            ));
        }
        Ok(Self {
            data_count,
            recovery_count,
            recovery_index,
            crc32,
            payload,
        })
    }
}

/// Rebuilds a RAR 3 volume set from its recovery volumes and hands every data
/// volume to `write`, in order.
///
/// `data_volumes` has one place for each data volume of the set, `None` for
/// one that is missing. A volume given is checked against what its end block
/// records, as RAR 3.0 and later write it: the CRC32 of its bytes before the
/// end block and its number in the set. One that does not match, or whose
/// headers are damaged, is rebuilt like a missing one. Give only recovery
/// volumes that [`Rev3Volume::parse`] accepted, or RAR 3.0 ones; when too few
/// remain for what is missing, the repair is refused.
///
/// Each rebuilt volume is checked the same way, and the repair fails without
/// writing anything if one does not match. A volume given that checks out is
/// written as given.
///
/// Volumes that record no CRC32, as RAR 3.0 writes them, and volumes whose
/// headers are encrypted, can be checked only as far as their headers, and
/// RAR 3.0 recovery volumes not at all. Damage elsewhere in those goes into
/// the result undetected.
pub fn repair_rev3_volumes_to<F>(
    data_volumes: &[Option<&[u8]>],
    recovery_volumes: &[Rev3Volume<'_>],
    mut write: F,
) -> Result<()>
where
    F: FnMut(usize, &[u8]) -> Result<()>,
{
    #[cfg(not(feature = "recovery"))]
    {
        let _ = (data_volumes, recovery_volumes, &mut write);
        Err(Error::FeatureDisabled {
            feature: "recovery",
        })
    }
    #[cfg(feature = "recovery")]
    {
        let first = recovery_volumes
            .first()
            .ok_or(Error::InvalidHeader("RAR 3 recovery volume set is empty"))?;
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
        // Past the parity: the end block's reserved bytes, in a set with trailers.
        let reserved = if first.crc32.is_some() { TRAILER } else { 0 };
        let volume_len = shard_len + reserved;
        let shards: Vec<Option<&[u8]>> = data_volumes
            .iter()
            .enumerate()
            .map(|(index, volume)| {
                volume
                    .filter(|volume| {
                        volume.len() <= volume_len && check_data_volume(volume, index).is_ok()
                    })
                    .map(|volume| &volume[..volume.len().min(shard_len)])
            })
            .collect();
        let rows: Vec<(usize, &[u8])> = recovery_volumes
            .iter()
            .map(|rev| (rev.recovery_index, rev.payload))
            .collect();
        let decoded =
            crate::recovery::rar3::reconstruct_data_volumes(&shards, first.recovery_count, &rows)
                .map_err(Error::from)?;

        let mut rebuilt = Vec::with_capacity(data_volumes.len());
        for (index, (shard, mut bytes)) in shards.iter().zip(decoded).enumerate() {
            if shard.is_some() {
                rebuilt.push(None);
                continue;
            }
            bytes.resize(volume_len, 0);
            let bytes = truncate_repaired_rev3_volume(bytes);
            check_data_volume(&bytes, index).map_err(|error| Error::InVolume {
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
/// bytes before that block, which RAR 3.0 and later write in a volume. A
/// volume with neither passes if its headers do; one with encrypted headers
/// cannot be read without the password and passes unchecked.
#[cfg(feature = "recovery")]
fn check_data_volume(volume: &[u8], index: usize) -> Result<()> {
    let archive = match Archive::parse(volume) {
        Ok(archive) => archive,
        Err(_) if headers_encrypted(volume) => return Ok(()),
        Err(error) => return Err(error),
    };
    if archive.truncation().is_some() || !archive.header_damage().is_empty() {
        return Err(Error::TooShort);
    }
    let Some(end) = archive.blocks.iter().find_map(|block| match block {
        Block::End(end) => Some(end),
        _ => None,
    }) else {
        return Ok(());
    };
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

#[cfg(feature = "recovery")]
fn headers_encrypted(volume: &[u8]) -> bool {
    volume.starts_with(RAR15_SIGNATURE)
        && matches!(first_encrypted_header_offset(volume), Ok(Some(_)))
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
