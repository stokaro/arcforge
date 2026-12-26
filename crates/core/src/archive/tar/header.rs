//! The 512-byte TAR header block: numeric fields, the checksum, the magic
//! that tells the header formats apart, and the type flags.
//!
//! Every function here works on one block and checks its own ranges. A
//! numeric field is octal text, or a GNU base-256 number when its first
//! byte has the high bit set; both are converted with checked arithmetic.

use serde::{Deserialize, Serialize};

use super::super::stream::StreamFormat;

/// The size of a header, an extension block and the unit data is padded to.
pub(super) const BLOCK: u64 = 512;
pub(super) const BLOCK_BYTES: usize = 512;

pub(super) type Block = [u8; BLOCK_BYTES];

/// The header layout a block uses, from its magic and version fields.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) enum HeaderFormat {
    /// No magic: the Seventh Edition layout, with no prefix, owner names or
    /// device numbers.
    V7,
    /// `ustar\0` and version `00`, POSIX.1-1988.
    Ustar,
    /// `ustar ` and version ` \0`, as GNU tar writes it.
    Gnu,
    /// `ustar\0` with `tar\0` at the end of the block: Jörg Schilling's star,
    /// whose prefix is shorter and followed by access and change times.
    Star,
}

impl HeaderFormat {
    pub(super) fn of(block: &Block) -> Self {
        match (&block[257..263], &block[263..265]) {
            (b"ustar ", b" \0") => Self::Gnu,
            (b"ustar\0", _) if &block[508..512] == b"tar\0" => Self::Star,
            (b"ustar\0", _) => Self::Ustar,
            _ => Self::V7,
        }
    }
}

/// Field offsets and lengths, as in POSIX.1 and the GNU tar manual.
pub(super) mod field {
    pub const NAME: (usize, usize) = (0, 100);
    pub const MODE: (usize, usize) = (100, 8);
    pub const UID: (usize, usize) = (108, 8);
    pub const GID: (usize, usize) = (116, 8);
    pub const SIZE: (usize, usize) = (124, 12);
    pub const MTIME: (usize, usize) = (136, 12);
    pub const CHECKSUM: (usize, usize) = (148, 8);
    pub const TYPEFLAG: usize = 156;
    pub const LINKNAME: (usize, usize) = (157, 100);
    pub const UNAME: (usize, usize) = (265, 32);
    pub const GNAME: (usize, usize) = (297, 32);
    pub const DEVMAJOR: (usize, usize) = (329, 8);
    pub const DEVMINOR: (usize, usize) = (337, 8);
    pub const PREFIX: (usize, usize) = (345, 155);
    /// star keeps 131 bytes of prefix, then access and change times.
    pub const STAR_PREFIX: (usize, usize) = (345, 131);
    pub const GNU_ATIME: (usize, usize) = (345, 12);
    pub const GNU_CTIME: (usize, usize) = (357, 12);
    /// Where the rest of a file starts that a later volume has.
    pub const GNU_OFFSET: (usize, usize) = (369, 12);
    pub const GNU_SPARSE: usize = 386;
    pub const GNU_IS_EXTENDED: usize = 482;
    pub const GNU_REALSIZE: (usize, usize) = (483, 12);
}

/// A slice of the block.
pub(super) fn bytes(block: &Block, (start, length): (usize, usize)) -> &[u8] {
    &block[start..start + length]
}

/// A text field up to its first NUL.
pub(super) fn text(block: &Block, range: (usize, usize)) -> &[u8] {
    let field = bytes(block, range);
    let end = field
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(field.len());
    &field[..end]
}

/// Why a numeric field could not be read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum NumberError {
    /// Not octal digits, or a base-256 number with a bad sign byte.
    Invalid,
    /// Larger than 64 bits allow.
    Overflow,
}

/// A signed numeric field: octal text, or base-256 when the first byte's
/// high bit is set (0x80 positive, 0xff negative). An empty field is `None`.
pub(super) fn signed(field: &[u8]) -> Result<Option<i64>, NumberError> {
    let Some(&first) = field.first() else {
        return Ok(None);
    };
    if first & 0x80 != 0 {
        return base256(field).map(Some);
    }
    // `octal` refuses values past `i64::MAX`.
    octal(field).map(|value| value.map(|value| value as i64))
}

/// An unsigned numeric field. A negative base-256 value is invalid.
pub(super) fn unsigned(field: &[u8]) -> Result<Option<u64>, NumberError> {
    let Some(&first) = field.first() else {
        return Ok(None);
    };
    if first & 0x80 != 0 {
        let value = base256(field)?;
        return u64::try_from(value)
            .map(Some)
            .map_err(|_| NumberError::Invalid);
    }
    octal(field)
}

/// Octal digits, with leading spaces and NUL or space terminators, as every
/// writer since V7 produces them. An all-blank field is `None`.
fn octal(field: &[u8]) -> Result<Option<u64>, NumberError> {
    let start = field
        .iter()
        .position(|&byte| byte != b' ')
        .unwrap_or(field.len());
    let digits = &field[start..];
    let end = digits
        .iter()
        .position(|&byte| byte == 0 || byte == b' ')
        .unwrap_or(digits.len());
    // After the digits only terminators may follow.
    if digits[end..].iter().any(|&byte| byte != 0 && byte != b' ') {
        return Err(NumberError::Invalid);
    }
    let digits = &digits[..end];
    if digits.is_empty() {
        return Ok(None);
    }
    let mut value = 0_u64;
    for &digit in digits {
        if !(b'0'..=b'7').contains(&digit) {
            return Err(NumberError::Invalid);
        }
        value = value
            .checked_mul(8)
            .and_then(|value| value.checked_add(u64::from(digit - b'0')))
            .ok_or(NumberError::Overflow)?;
    }
    if value > i64::MAX as u64 {
        return Err(NumberError::Overflow);
    }
    Ok(Some(value))
}

/// GNU base-256: big-endian two's complement after the marker bit.
fn base256(field: &[u8]) -> Result<i64, NumberError> {
    let negative = field[0] == 0xff;
    if !negative && field[0] != 0x80 {
        return Err(NumberError::Invalid);
    }
    let rest = &field[1..];
    // Leading sign bytes carry no value; more than 8 significant bytes
    // cannot fit in 64 bits.
    let fill = if negative { 0xff } else { 0x00 };
    let significant = rest
        .iter()
        .position(|&byte| byte != fill)
        .map_or(&rest[rest.len()..], |at| &rest[at..]);
    if significant.len() > 8 {
        return Err(NumberError::Overflow);
    }
    let mut value: u64 = if negative { u64::MAX } else { 0 };
    for &byte in significant {
        value = (value << 8) | u64::from(byte);
    }
    let value = value as i64;
    if negative != (value < 0) && !significant.is_empty() {
        return Err(NumberError::Overflow);
    }
    Ok(value)
}

/// Write `value` as octal digits, NUL-terminated, into a field. Returns
/// false when it does not fit, so the caller can choose another encoding.
pub(super) fn put_octal(field: &mut [u8], value: u64) -> bool {
    let digits = field.len() - 1;
    let text = format!("{value:0digits$o}");
    if text.len() > digits {
        return false;
    }
    field[..digits].copy_from_slice(text.as_bytes());
    field[digits] = 0;
    true
}

/// Write `value` as GNU base-256 into a field. Returns false when the
/// value needs more bytes than the field has after its marker byte.
pub(super) fn put_base256(field: &mut [u8], value: i64) -> bool {
    let bytes = value.to_be_bytes();
    let fill = if value < 0 { 0xff } else { 0x00 };
    let room = field.len() - 1;
    // The bytes the field cannot hold must be sign fill, and the first byte
    // it keeps must carry the sign.
    let cut = 8_usize.saturating_sub(room);
    if bytes[..cut].iter().any(|&byte| byte != fill)
        || (cut > 0 && (bytes[cut] & 0x80 != 0) != (value < 0))
    {
        return false;
    }
    field.fill(fill);
    let length = field.len();
    let kept = &bytes[cut..];
    field[length - kept.len()..].copy_from_slice(kept);
    field[0] = if value < 0 { 0xff } else { 0x80 };
    true
}

/// The two checksums a reader accepts: the sum of the bytes as unsigned,
/// which POSIX defines, and as signed, which some old writers used. The
/// checksum field itself counts as eight spaces.
fn sums(block: &Block) -> (u64, i64) {
    let mut unsigned = 0_u64;
    let mut signed = 0_i64;
    for (index, &byte) in block.iter().enumerate() {
        let byte = if (148..156).contains(&index) {
            b' '
        } else {
            byte
        };
        unsigned += u64::from(byte);
        signed += i64::from(byte as i8);
    }
    (unsigned, signed)
}

/// Whether the stored checksum matches the block.
pub(super) fn checksum_matches(block: &Block) -> bool {
    let Ok(Some(stored)) = octal(bytes(block, field::CHECKSUM)) else {
        return false;
    };
    let (unsigned, signed) = sums(block);
    stored == unsigned || i64::try_from(stored).is_ok_and(|stored| stored == signed)
}

/// Fill in the checksum field of a block being written: six octal digits,
/// a NUL and a space, as POSIX and GNU tar write it.
pub(super) fn seal(block: &mut Block) {
    let (sum, _) = sums(block);
    let text = format!("{sum:06o}\0 ");
    block[148..156].copy_from_slice(text.as_bytes());
}

pub(super) fn is_zero(block: &Block) -> bool {
    block.iter().all(|&byte| byte == 0)
}

/// Whether `prefix` (at most 512 bytes) starts with a block that a TAR
/// reader would accept as a header: a valid checksum, and either a ustar
/// magic or a V7 layout whose numeric fields read.
pub(super) fn looks_like_header(prefix: &[u8]) -> bool {
    let Some(head) = prefix.get(..BLOCK_BYTES) else {
        return false;
    };
    let block: &Block = head.try_into().expect("a 512-byte slice");
    if is_zero(block) || !checksum_matches(block) {
        return false;
    }
    match HeaderFormat::of(block) {
        HeaderFormat::Ustar | HeaderFormat::Gnu | HeaderFormat::Star => true,
        // Without a magic, the checksum alone is weak evidence: require a
        // name, a known type and numeric fields that read.
        HeaderFormat::V7 => {
            !text(block, field::NAME).is_empty()
                // GNU tar writes a label, and the start of a later volume,
                // without a magic.
                && matches!(block[field::TYPEFLAG], 0 | b'0'..=b'7' | b'V' | b'M')
                && [
                    field::MODE,
                    field::UID,
                    field::GID,
                    field::SIZE,
                    field::MTIME,
                ]
                .iter()
                .all(|&range| unsigned(bytes(block, range)).is_ok())
        }
    }
}

/// Whether a file `name` that starts with `prefix` is an archive without
/// members, which is nothing but zeros. Only its name says that it is one.
pub(super) fn looks_empty(name: &str, prefix: &[u8]) -> bool {
    let named = || {
        let (stem, suffix) = name.rsplit_once('.').unwrap_or_default();
        let suffix = suffix.to_ascii_lowercase();
        let compressed = StreamFormat::ALL.iter().any(|format| {
            format.tar_suffixes().contains(&suffix.as_str())
                || (format.suffixes().contains(&suffix.as_str())
                    && stem.to_ascii_lowercase().ends_with(".tar"))
        });
        !stem.is_empty() && (suffix == "tar" || compressed)
    };
    prefix.len() >= BLOCK_BYTES && prefix.iter().all(|&byte| byte == 0) && named()
}

/// The variant the first header of `prefix` shows, when it is a header:
/// GNU for GNU's magic or a GNU long name or sparse record, PAX for an
/// extended header, and USTAR otherwise.
pub(super) fn first_variant(prefix: &[u8]) -> Option<super::TarVariant> {
    if !looks_like_header(prefix) {
        return None;
    }
    let block: &Block = prefix[..BLOCK_BYTES].try_into().ok()?;
    Some(match (HeaderFormat::of(block), block[field::TYPEFLAG]) {
        (HeaderFormat::Gnu, _) | (_, b'L' | b'K' | b'S' | b'V' | b'M') => super::TarVariant::Gnu,
        (_, b'x' | b'g') => super::TarVariant::Pax,
        _ => super::TarVariant::Ustar,
    })
}

/// Round up to whole blocks, or `None` on overflow.
pub(super) fn padded(size: u64) -> Option<u64> {
    size.checked_add(BLOCK - 1)
        .map(|value| value / BLOCK * BLOCK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn octal_fields_accept_the_forms_writers_produce() {
        assert_eq!(unsigned(b"0000644\0"), Ok(Some(0o644)));
        assert_eq!(unsigned(b"   644 \0"), Ok(Some(0o644)));
        assert_eq!(unsigned(b"\0\0\0\0\0\0\0\0"), Ok(None));
        assert_eq!(unsigned(b"        "), Ok(None));
        assert_eq!(unsigned(b"0008\0\0\0\0"), Err(NumberError::Invalid));
        assert_eq!(unsigned(b"12 3\0\0\0\0"), Err(NumberError::Invalid));
    }

    #[test]
    fn base256_fields_cover_large_and_negative_values() {
        let mut field = [0_u8; 12];
        assert!(put_base256(&mut field, 1 << 40));
        assert_eq!(unsigned(&field), Ok(Some(1 << 40)));
        assert!(put_base256(&mut field, -1));
        assert_eq!(signed(&field), Ok(Some(-1)));
        assert_eq!(unsigned(&field), Err(NumberError::Invalid));
        assert!(put_base256(&mut field, i64::MAX));
        assert_eq!(signed(&field), Ok(Some(i64::MAX)));
        assert!(put_base256(&mut field, i64::MIN));
        assert_eq!(signed(&field), Ok(Some(i64::MIN)));
        // An 8-byte field holds 7 bytes of value.
        let mut small = [0_u8; 8];
        assert!(put_base256(&mut small, (1 << 55) - 1));
        assert_eq!(unsigned(&small), Ok(Some((1 << 55) - 1)));
        assert!(!put_base256(&mut small, 1 << 55));
        assert!(put_base256(&mut small, -(1 << 55)));
        assert_eq!(signed(&small), Ok(Some(-(1 << 55))));
        // Nine significant bytes do not fit.
        let mut wide = [0_u8; 12];
        wide[0] = 0x80;
        wide[3] = 1;
        assert_eq!(unsigned(&wide), Err(NumberError::Overflow));
    }

    #[test]
    fn octal_writing_refuses_what_does_not_fit() {
        let mut field = [0_u8; 8];
        assert!(put_octal(&mut field, 0o7777777));
        assert_eq!(&field, b"7777777\0");
        assert!(!put_octal(&mut field, 0o10000000));
    }

    #[test]
    fn the_checksum_round_trips_and_accepts_signed_sums() {
        let mut block = [0_u8; BLOCK_BYTES];
        block[..4].copy_from_slice(b"file");
        block[100] = 0xe9;
        seal(&mut block);
        assert!(checksum_matches(&block));
        block[0] = b'g';
        assert!(!checksum_matches(&block));
        // A signed sum, as old writers produced it.
        let mut signed_block = [0_u8; BLOCK_BYTES];
        signed_block[..4].copy_from_slice(b"file");
        signed_block[100] = 0xe9;
        let (_, sum) = sums(&signed_block);
        let text = format!("{sum:06o}\0 ");
        signed_block[148..156].copy_from_slice(text.as_bytes());
        assert!(checksum_matches(&signed_block));
    }
}
