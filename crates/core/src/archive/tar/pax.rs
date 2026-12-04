//! POSIX.1-2001 extended header records: `"%d %s=%s\n"`, where the number
//! is the length of the whole record. Keys are UTF-8; values are bytes,
//! UTF-8 unless `hdrcharset=BINARY` says otherwise.
//!
//! Records keep their order and repeats, because the GNU 0.0 sparse format
//! repeats `GNU.sparse.offset` and `GNU.sparse.numbytes` in pairs.

use serde::{Deserialize, Serialize};

use super::super::ArchiveError;

/// One record as the archive holds it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) struct PaxRecord {
    pub key: String,
    pub value: Vec<u8>,
}

impl PaxRecord {
    pub(super) fn new(key: &str, value: impl Into<Vec<u8>>) -> Self {
        Self {
            key: key.to_owned(),
            value: value.into(),
        }
    }

    /// The bytes of this record, with its length prefix.
    pub(super) fn encode(&self) -> Vec<u8> {
        // "len key=value\n": the length counts its own digits.
        let body = self.key.len() + self.value.len() + 3; // space, '=', '\n'
        let mut length = body + 1;
        while length.to_string().len() + body != length {
            length = length.to_string().len() + body;
        }
        let mut record = Vec::with_capacity(length);
        record.extend_from_slice(length.to_string().as_bytes());
        record.push(b' ');
        record.extend_from_slice(self.key.as_bytes());
        record.push(b'=');
        record.extend_from_slice(&self.value);
        record.push(b'\n');
        record
    }
}

fn invalid(message: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("a PAX extended header is damaged: {message}"))
}

/// Parse the data of an extended header. Trailing NUL padding after the
/// last record is accepted, as some writers leave it.
pub(super) fn parse(data: &[u8]) -> Result<Vec<PaxRecord>, ArchiveError> {
    let mut records = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        if rest.iter().all(|&byte| byte == 0) {
            break;
        }
        let space = rest
            .iter()
            .take(20)
            .position(|&byte| byte == b' ')
            .ok_or_else(|| invalid("a record has no length"))?;
        let length: usize = std::str::from_utf8(&rest[..space])
            .ok()
            .filter(|digits| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|digits| digits.parse().ok())
            .ok_or_else(|| invalid("a record length is not a number"))?;
        if length <= space + 1 || length > rest.len() {
            return Err(invalid("a record length leaves the header"));
        }
        let record = &rest[space + 1..length];
        let Some((&b'\n', body)) = record.split_last() else {
            return Err(invalid("a record does not end with a newline"));
        };
        let equals = body
            .iter()
            .position(|&byte| byte == b'=')
            .ok_or_else(|| invalid("a record has no '='"))?;
        let key = std::str::from_utf8(&body[..equals])
            .map_err(|_| invalid("a record key is not UTF-8"))?;
        if key.is_empty() {
            return Err(invalid("a record has an empty key"));
        }
        records.push(PaxRecord {
            key: key.to_owned(),
            value: body[equals + 1..].to_vec(),
        });
        rest = &rest[length..];
    }
    Ok(records)
}

/// The bytes of a set of records, as one extended header's data.
pub(super) fn encode(records: &[PaxRecord]) -> Vec<u8> {
    records.iter().flat_map(PaxRecord::encode).collect()
}

/// A time with a fraction of a second.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub(super) struct Timestamp {
    pub seconds: i64,
    /// Always below one billion, so `seconds + nanos / 1e9` is the time.
    pub nanos: u32,
}

impl Timestamp {
    pub(super) const fn whole(seconds: i64) -> Self {
        Self { seconds, nanos: 0 }
    }

    /// Parse a PAX time: decimal seconds, an optional sign and an optional
    /// fraction, whose digits past nanoseconds are cut off.
    pub(super) fn parse(text: &str) -> Option<Self> {
        let (negative, digits) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
        if whole.is_empty() && fraction.is_empty()
            || !whole.bytes().all(|byte| byte.is_ascii_digit())
            || !fraction.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        let whole: i64 = if whole.is_empty() {
            0
        } else {
            whole.parse().ok()?
        };
        let mut nanos = 0_u32;
        for (index, digit) in fraction.bytes().take(9).enumerate() {
            nanos += u32::from(digit - b'0') * 10_u32.pow(8 - index as u32);
        }
        if !negative {
            return Some(Self {
                seconds: whole,
                nanos,
            });
        }
        // -1.25 is two seconds before the epoch plus three quarters.
        if nanos == 0 {
            Some(Self {
                seconds: whole.checked_neg()?,
                nanos: 0,
            })
        } else {
            Some(Self {
                seconds: whole.checked_neg()?.checked_sub(1)?,
                nanos: 1_000_000_000 - nanos,
            })
        }
    }

    /// The PAX text, with the fraction only when there is one.
    pub(super) fn format(self) -> String {
        if self.nanos == 0 {
            return self.seconds.to_string();
        }
        let (sign, seconds, nanos) = if self.seconds < 0 {
            // -2 s + 0.75 s is -1.25 s.
            ("-", -(self.seconds + 1), 1_000_000_000 - self.nanos)
        } else {
            ("", self.seconds, self.nanos)
        };
        let fraction = format!("{nanos:09}");
        format!("{sign}{seconds}.{}", fraction.trim_end_matches('0'))
    }
}

/// A decimal number in a record.
pub(super) fn number(value: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(value).ok()?;
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_round_trip_with_self_counting_lengths() {
        for value in ["", "a", "123456789", &"x".repeat(990)] {
            let record = PaxRecord::new("path", value.as_bytes());
            let bytes = record.encode();
            let digits = bytes.iter().position(|&byte| byte == b' ').unwrap();
            let length: usize = std::str::from_utf8(&bytes[..digits])
                .unwrap()
                .parse()
                .unwrap();
            assert_eq!(length, bytes.len(), "{value:?}");
            assert_eq!(parse(&bytes).unwrap(), vec![record]);
        }
    }

    #[test]
    fn damaged_records_are_refused() {
        for data in [
            &b"30 path=a\n"[..],
            b"9 path=ab",
            b"x path=a\n",
            b"6 =ab\n",
            b"7 pathab\n",
        ] {
            assert!(parse(data).is_err(), "{data:?}");
        }
        assert_eq!(parse(b"9 path=a\n\0\0\0").unwrap().len(), 1);
    }

    #[test]
    fn times_parse_with_signs_and_fractions() {
        assert_eq!(
            Timestamp::parse("1700000000.5"),
            Some(Timestamp {
                seconds: 1_700_000_000,
                nanos: 500_000_000
            })
        );
        assert_eq!(
            Timestamp::parse("-1.25"),
            Some(Timestamp {
                seconds: -2,
                nanos: 750_000_000
            })
        );
        assert_eq!(Timestamp::parse("12.0123456789").unwrap().nanos, 12_345_678);
        assert_eq!(Timestamp::parse("-1.25").unwrap().format(), "-1.25");
        assert_eq!(Timestamp::parse("5").unwrap().format(), "5");
        assert_eq!(Timestamp::parse("5.010").unwrap().format(), "5.01");
        for bad in ["", "-", "1e9", "1.2.3", " 1", "99999999999999999999"] {
            assert_eq!(Timestamp::parse(bad), None, "{bad:?}");
        }
    }
}
