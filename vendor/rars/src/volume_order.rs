use crate::{Archive, Error, Result};

/// Checks a set's volumes in turn against the numbers their headers record.
pub struct VolumeOrder {
    index: u64,
    /// RAR 5's number for the first volume given, so a run starting later in a set still reads.
    start: u64,
    previous: Option<u16>,
}

impl VolumeOrder {
    pub fn after(first: &Archive) -> Self {
        let start = match first {
            Archive::Rar50Plus(archive) => archive.main.volume_number.unwrap_or(0),
            _ => 0,
        };
        Self {
            index: 0,
            start,
            previous: legacy_number(first),
        }
    }

    /// RAR 5 numbers each volume from the set's start; RAR 1.5-4 counts on from the one before, wrapping at 16 bits.
    pub fn next(&mut self, volume: &Archive) -> Result<()> {
        self.index += 1;
        let number = legacy_number(volume);
        let previous = std::mem::replace(&mut self.previous, number);
        let follows = match volume {
            Archive::Rar50Plus(archive) => {
                rar50_follows(self.start, self.index, archive.main.volume_number)
            }
            _ => legacy_follows(previous, number),
        };
        if follows {
            Ok(())
        } else {
            Err(Error::VolumeOutOfOrder)
        }
    }
}

/// RAR 1.3 and 2.0 volumes, and later ones without a numbered end block, record nothing to check.
fn legacy_number(archive: &Archive) -> Option<u16> {
    match archive {
        Archive::Rar15To40(archive) => archive.end_volume_number(),
        _ => None,
    }
}

/// A RAR 5 volume follows when its number, if it records one, is `index` after the first's.
fn rar50_follows(start: u64, index: u64, number: Option<u64>) -> bool {
    number.is_none_or(|number| number == start.wrapping_add(index))
}

/// A RAR 1.5-4 volume follows unless both it and the one before record numbers that are not one apart.
fn legacy_follows(previous: Option<u16>, number: Option<u16>) -> bool {
    !matches!((previous, number), (Some(previous), Some(number))
        if number != previous.wrapping_add(1))
}

fn out_of_order(index: usize) -> Error {
    Error::InVolume {
        index,
        source: Box::new(Error::VolumeOutOfOrder),
    }
}

/// [`check_set`] for volumes already known to be RAR 5, for the extraction
/// paths that take them typed.
pub(crate) fn check_rar50_set(volumes: &[crate::rar50::Archive]) -> Result<()> {
    let Some((first, later)) = volumes.split_first() else {
        return Ok(());
    };
    let start = first.main.volume_number.unwrap_or(0);
    later.iter().enumerate().try_for_each(|(index, volume)| {
        let index = index + 1;
        if rar50_follows(start, index as u64, volume.main.volume_number) {
            Ok(())
        } else {
            Err(out_of_order(index))
        }
    })
}

/// [`check_set`] for volumes already known to be RAR 1.5-4.
pub(crate) fn check_rar15_40_set(volumes: &[crate::rar15_40::Archive]) -> Result<()> {
    volumes
        .windows(2)
        .enumerate()
        .try_for_each(|(index, pair)| {
            if legacy_follows(pair[0].end_volume_number(), pair[1].end_volume_number()) {
                Ok(())
            } else {
                Err(out_of_order(index + 1))
            }
        })
}

/// Checks a whole set before anything is decoded, so a volume that is
/// missing, swapped or given twice is named rather than read across.
pub(crate) fn check_set(archives: &[Archive]) -> Result<()> {
    let Some((first, later)) = archives.split_first() else {
        return Ok(());
    };
    let mut order = VolumeOrder::after(first);
    later
        .iter()
        .enumerate()
        .try_for_each(|(index, volume)| order.next(volume).map_err(|_| out_of_order(index + 1)))
}
