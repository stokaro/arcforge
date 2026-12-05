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

/// Parse the data of an extended header held in memory, as the tests do;
/// the walker feeds a [`RecordReader`] as it reads. Trailing NUL padding
/// after the last record is accepted, as some writers leave it.
#[cfg(test)]
pub(super) fn parse(data: &[u8]) -> Result<Vec<PaxRecord>, ArchiveError> {
    struct Collect(Vec<PaxRecord>);
    impl RecordSink for Collect {
        fn key(&mut self, _: &[u8], key: &str, _: u64) -> Result<(), ArchiveError> {
            self.0.push(PaxRecord::new(key, Vec::new()));
            Ok(())
        }
        fn value(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
            if let Some(record) = self.0.last_mut() {
                record.value.extend_from_slice(bytes);
            }
            Ok(())
        }
        fn end(&mut self) -> Result<(), ArchiveError> {
            Ok(())
        }
    }
    let mut collect = Collect(Vec::new());
    let mut reader = RecordReader::new(data.len() as u64);
    reader.feed(data, &mut collect)?;
    reader.finish()?;
    Ok(collect.0)
}

/// What a [`RecordReader`] hands each record to.
pub(super) trait RecordSink {
    /// A record starts. `digits` is its length as the archive spells it,
    /// and `value_len` the bytes of its value, which follow in calls to
    /// [`Self::value`].
    fn key(&mut self, digits: &[u8], key: &str, value_len: u64) -> Result<(), ArchiveError>;
    fn value(&mut self, bytes: &[u8]) -> Result<(), ArchiveError>;
    /// The record ended with its newline.
    fn end(&mut self) -> Result<(), ArchiveError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum State {
    Length,
    Key,
    Value,
    Newline,
    /// NUL padding after the last record.
    Padding,
}

/// The longest key kept while it is read.
const MAX_KEY: usize = 64 * 1024;

/// Reads the records of an extended header as its bytes arrive, so a header
/// of any size is read without holding it: only the key of the current
/// record is kept, and its value goes to the sink in pieces.
pub(super) struct RecordReader {
    /// Header bytes not fed yet.
    left: u64,
    state: State,
    digits: Vec<u8>,
    key: Vec<u8>,
    /// Bytes of the current record after what was read of it.
    record_left: u64,
    value_left: u64,
}

impl RecordReader {
    pub(super) fn new(size: u64) -> Self {
        Self {
            left: size,
            state: State::Length,
            digits: Vec::new(),
            key: Vec::new(),
            record_left: 0,
            value_left: 0,
        }
    }

    /// Feed the next bytes of the header.
    pub(super) fn feed(
        &mut self,
        mut bytes: &[u8],
        sink: &mut dyn RecordSink,
    ) -> Result<(), ArchiveError> {
        while !bytes.is_empty() {
            let used = match self.state {
                State::Length => {
                    let byte = bytes[0];
                    if self.digits.is_empty() && byte == 0 {
                        self.state = State::Padding;
                        continue;
                    }
                    if byte == b' ' {
                        let length: u64 = std::str::from_utf8(&self.digits)
                            .ok()
                            .filter(|digits| {
                                !digits.is_empty()
                                    && digits.bytes().all(|byte| byte.is_ascii_digit())
                            })
                            .and_then(|digits| digits.parse().ok())
                            .ok_or_else(|| invalid("a record length is not a number"))?;
                        let head = self.digits.len() as u64 + 1;
                        // The rest of the record must be in the header.
                        if length <= head || length - head > self.left - 1 {
                            return Err(invalid("a record length leaves the header"));
                        }
                        self.record_left = length - head;
                        self.state = State::Key;
                    } else if self.digits.len() >= 20 {
                        return Err(invalid("a record has no length"));
                    } else {
                        self.digits.push(byte);
                    }
                    1
                }
                State::Key => {
                    let limit = bytes
                        .len()
                        .min(usize::try_from(self.record_left).unwrap_or(usize::MAX));
                    match bytes[..limit].iter().position(|&byte| byte == b'=') {
                        Some(at) => {
                            self.key.extend_from_slice(&bytes[..at]);
                            self.record_left -= at as u64 + 1;
                            if self.record_left == 0 {
                                return Err(invalid("a record does not end with a newline"));
                            }
                            let key = std::str::from_utf8(&self.key)
                                .map_err(|_| invalid("a record key is not UTF-8"))?;
                            if key.is_empty() {
                                return Err(invalid("a record has an empty key"));
                            }
                            self.value_left = self.record_left - 1;
                            sink.key(&self.digits, key, self.value_left)?;
                            self.state = State::Value;
                            at + 1
                        }
                        None if limit as u64 == self.record_left => {
                            return Err(invalid("a record has no '='"));
                        }
                        None => {
                            if self.key.len() + limit > MAX_KEY {
                                return Err(invalid("a record key is longer than 64 KiB"));
                            }
                            self.key.extend_from_slice(&bytes[..limit]);
                            self.record_left -= limit as u64;
                            limit
                        }
                    }
                }
                State::Value => {
                    let step = bytes
                        .len()
                        .min(usize::try_from(self.value_left).unwrap_or(usize::MAX));
                    if step > 0 {
                        sink.value(&bytes[..step])?;
                        self.value_left -= step as u64;
                    }
                    if self.value_left == 0 {
                        self.state = State::Newline;
                    }
                    step
                }
                State::Newline => {
                    if bytes[0] != b'\n' {
                        return Err(invalid("a record does not end with a newline"));
                    }
                    sink.end()?;
                    self.digits.clear();
                    self.key.clear();
                    self.state = State::Length;
                    1
                }
                State::Padding => {
                    if bytes.iter().any(|&byte| byte != 0) {
                        return Err(invalid("a record has no length"));
                    }
                    bytes.len()
                }
            };
            bytes = &bytes[used..];
            self.left -= used as u64;
        }
        Ok(())
    }

    /// Every byte of the header was fed: the last record must be complete.
    pub(super) fn finish(&self) -> Result<(), ArchiveError> {
        match self.state {
            State::Padding => Ok(()),
            State::Length if self.digits.is_empty() => Ok(()),
            State::Value if self.value_left == 0 => {
                Err(invalid("a record does not end with a newline"))
            }
            _ => Err(invalid("a record length leaves the header")),
        }
    }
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
    fn records_read_the_same_fed_one_byte_at_a_time() {
        let data = encode(&[
            PaxRecord::new("path", "a/b"),
            PaxRecord::new("comment", ""),
            PaxRecord::new("SCHILY.xattr.user.k", vec![0, 1, 2]),
        ]);
        let mut padded = data.clone();
        padded.extend_from_slice(&[0; 7]);
        struct Collect(Vec<PaxRecord>);
        impl RecordSink for Collect {
            fn key(&mut self, _: &[u8], key: &str, _: u64) -> Result<(), ArchiveError> {
                self.0.push(PaxRecord::new(key, Vec::new()));
                Ok(())
            }
            fn value(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
                self.0.last_mut().unwrap().value.extend_from_slice(bytes);
                Ok(())
            }
            fn end(&mut self) -> Result<(), ArchiveError> {
                Ok(())
            }
        }
        let mut collect = Collect(Vec::new());
        let mut reader = RecordReader::new(padded.len() as u64);
        for byte in &padded {
            reader
                .feed(std::slice::from_ref(byte), &mut collect)
                .unwrap();
        }
        reader.finish().unwrap();
        assert_eq!(collect.0, parse(&data).unwrap());
        assert_eq!(collect.0.len(), 3);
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
