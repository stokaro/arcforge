//! CD sectors as ECMA-130 records them. A raw data sector starts with a
//! 12-byte sync pattern and a header: the address as BCD minutes, seconds
//! and frames, then the mode. Mode 1 keeps 2048 user bytes at 16 and an
//! EDC over bytes 0..2064. Mode 2 Form 1 has an 8-byte subheader, written
//! twice, then 2048 user bytes and an EDC over the subheader and the data.
//! A Form 2 sector carries 2324 user bytes, such as Video CD MPEG data,
//! and an EDC that may be zero when its writer left it out.
use super::super::super::index::{bad, le32};
use crate::archive::ArchiveError;

/// Checks one stored sector, given its index in the track and the address
/// of the track's first sector.
pub(super) type Check = fn(&[u8], u64, u32) -> Result<(), ArchiveError>;

const SYNC: [u8; 12] = [0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0];
/// The Mode 2 submode bit that marks a Form 2 sector.
const FORM2: u8 = 0x20;

/// The reflected EDC polynomial x^32 + x^31 + x^16 + x^15 + x^4 + x^3 + x + 1.
const EDC: [u32; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut edc = i as u32;
        let mut k = 0;
        while k < 8 {
            edc = (edc >> 1) ^ if edc & 1 != 0 { 0xd801_8001 } else { 0 };
            k += 1;
        }
        table[i] = edc;
        i += 1;
    }
    table
};

pub(super) fn edc(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .fold(0, |e, &b| (e >> 8) ^ EDC[usize::from(e as u8 ^ b)])
}

fn bcd(b: u8) -> Option<u32> {
    let (high, low) = (b >> 4, b & 15);
    (high < 10 && low < 10).then_some(u32::from(high * 10 + low))
}

/// Whether a raw data sector starts here.
pub(super) fn is_synced(sector: &[u8]) -> bool {
    sector.starts_with(&SYNC)
}

/// The header address of a raw sector as a frame number, 75 a second.
pub(super) fn address(sector: &[u8]) -> Option<u32> {
    let (m, s, f) = (bcd(sector[12])?, bcd(sector[13])?, bcd(sector[14])?);
    (s < 60 && f < 75).then_some((m * 60 + s) * 75 + f)
}

fn header(s: &[u8], index: u64, first: u32, mode: u8) -> Result<(), ArchiveError> {
    if s[..12] != SYNC {
        return Err(bad(&format!("sector {index} has no sync pattern")));
    }
    if s[15] != mode {
        return Err(bad(&format!("sector {index} is not a Mode {mode} sector")));
    }
    if address(s).map(u64::from) != u64::from(first).checked_add(index) {
        return Err(bad(&format!("sector {index} has the wrong address")));
    }
    Ok(())
}

/// The subheader and, when `whole`, the form and the EDC of a Mode 2
/// sector that starts at its subheader.
fn form1(s: &[u8], index: u64, whole: bool) -> Result<(), ArchiveError> {
    if s[..4] != s[4..8] {
        return Err(bad(&format!("the two subheaders of sector {index} differ")));
    }
    if !whole {
        return Ok(());
    }
    if is_form2(s) {
        return Err(ArchiveError::Unsupported(format!(
            "Sector {index} is a Mode 2 Form 2 sector in a track of Form 1 sectors."
        )));
    }
    if u64::from(edc(&s[..2056])) != le32(s, 2056) {
        return Err(bad(&format!("sector {index} fails its EDC check")));
    }
    Ok(())
}

/// Whether a Mode 2 sector that starts at its subheader is Form 2.
pub(super) fn is_form2(s: &[u8]) -> bool {
    s[2] & FORM2 != 0
}

/// The subheader, form and optional EDC of a Form 2 sector that starts
/// at its subheader.
fn form2(s: &[u8], index: u64) -> Result<(), ArchiveError> {
    if s[..4] != s[4..8] {
        return Err(bad(&format!("the two subheaders of sector {index} differ")));
    }
    if !is_form2(s) {
        return Err(ArchiveError::Unsupported(format!(
            "Sector {index} is a Mode 2 Form 1 sector in a track of Form 2 sectors."
        )));
    }
    let sum = le32(s, 2332);
    if sum != 0 && u64::from(edc(&s[..2332])) != sum {
        return Err(bad(&format!("sector {index} fails its EDC check")));
    }
    Ok(())
}

/// What reading checks of an audio frame: nothing, as audio carries no
/// check bytes.
pub(super) fn none(_: &[u8], _: u64, _: u32) -> Result<(), ArchiveError> {
    Ok(())
}

pub(super) fn mode1(s: &[u8], index: u64, first: u32) -> Result<(), ArchiveError> {
    header(s, index, first, 1)?;
    if u64::from(edc(&s[..2064])) != le32(s, 2064) {
        return Err(bad(&format!("sector {index} fails its EDC check")));
    }
    Ok(())
}

pub(super) fn mode2(s: &[u8], index: u64, first: u32) -> Result<(), ArchiveError> {
    header(s, index, first, 2)?;
    form1(&s[16..], index, true)
}

pub(super) fn mode2_bare(s: &[u8], index: u64, _: u32) -> Result<(), ArchiveError> {
    form1(s, index, true)
}

pub(super) fn mode2_form2(s: &[u8], index: u64, first: u32) -> Result<(), ArchiveError> {
    header(s, index, first, 2)?;
    form2(&s[16..], index)
}

pub(super) fn mode2_bare_form2(s: &[u8], index: u64, _: u32) -> Result<(), ArchiveError> {
    form2(s, index)
}

/// What opening checks of a Mode 2 sector: its header and subheader. A
/// sector of the other form fails only when it is read.
pub(super) fn mode2_layout(s: &[u8], index: u64, first: u32) -> Result<(), ArchiveError> {
    header(s, index, first, 2)?;
    form1(&s[16..], index, false)
}

pub(super) fn mode2_bare_layout(s: &[u8], index: u64, _: u32) -> Result<(), ArchiveError> {
    form1(s, index, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_1_sector_needs_its_address_and_edc() {
        // The fixtures carry EDCs that libmirage verified; this checks the
        // reader's own use of them.
        let mut s = vec![0; 2352];
        s[..12].copy_from_slice(&SYNC);
        s[12..16].copy_from_slice(&[0x00, 0x02, 0x00, 1]);
        let sum = edc(&s[..2064]);
        s[2064..2068].copy_from_slice(&sum.to_le_bytes());
        assert_eq!(address(&s), Some(150));
        mode1(&s, 0, 150).unwrap();
        assert!(mode1(&s, 1, 150).is_err());
        s[100] = 1;
        assert!(mode1(&s, 0, 150).is_err());
    }
}
