//! The checks package formats record: the CPIO sum and message digests.
//! Each format chooses which recorded checks apply to its byte ranges.

use super::apple::cksum::Cksum;
use md5::Md5;
use sha1::{Digest as _, Sha1};
use sha2::{Digest as _, Sha224, Sha256, Sha384, Sha512};
use sha3::Sha3_256;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Algorithm {
    Cksum,
    Md5,
    Sha1,
    Sha224,
    Sha256,
    Sha384,
    Sha512,
    Sha3_256,
}

impl Algorithm {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Cksum => "POSIX cksum",
            Self::Md5 => "MD5",
            Self::Sha1 => "SHA-1",
            Self::Sha224 => "SHA-224",
            Self::Sha256 => "SHA-256",
            Self::Sha384 => "SHA-384",
            Self::Sha512 => "SHA-512",
            Self::Sha3_256 => "SHA3-256",
        }
    }

    const fn bytes(self) -> usize {
        match self {
            Self::Cksum => 4,
            Self::Md5 => 16,
            Self::Sha1 => 20,
            Self::Sha224 => 28,
            Self::Sha256 | Self::Sha3_256 => 32,
            Self::Sha384 => 48,
            Self::Sha512 => 64,
        }
    }

    /// The algorithm a XAR names in a `style` attribute.
    pub(super) fn from_style(style: &str) -> Option<Self> {
        Some(match style.to_ascii_lowercase().as_str() {
            "md5" => Self::Md5,
            "sha1" => Self::Sha1,
            "sha224" => Self::Sha224,
            "sha256" => Self::Sha256,
            "sha384" => Self::Sha384,
            "sha512" => Self::Sha512,
            _ => return None,
        })
    }
}

pub(super) fn labels(names: &[&str]) -> String {
    match names.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// A digest an archive records, to compare with the one its data has.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Recorded {
    pub algorithm: Algorithm,
    pub value: Box<[u8]>,
}

impl Recorded {
    /// The digest `hex` writes out; `None` when it is not one of this
    /// algorithm's length in hexadecimal.
    pub(super) fn from_hex(algorithm: Algorithm, hex: &str) -> Option<Self> {
        let hex = hex.trim();
        if hex.len() != algorithm.bytes() * 2 || !hex.is_ascii() {
            return None;
        }
        let value = (0..algorithm.bytes())
            .map(|at| u8::from_str_radix(&hex[at * 2..at * 2 + 2], 16).ok())
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            algorithm,
            value: value.into(),
        })
    }

    pub(super) fn from_bytes(algorithm: Algorithm, value: &[u8]) -> Option<Self> {
        (value.len() == algorithm.bytes()).then(|| Self {
            algorithm,
            value: value.into(),
        })
    }

    pub(super) fn hex(&self) -> String {
        self.value
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

/// A digest being computed.
#[derive(Clone)]
pub(super) enum Hasher {
    Cksum(Cksum),
    Md5(Md5),
    Sha1(Sha1),
    Sha224(Sha224),
    Sha256(Sha256),
    Sha384(Sha384),
    Sha512(Sha512),
    Sha3_256(Box<Sha3_256>),
}

impl Hasher {
    pub(super) fn new(algorithm: Algorithm) -> Self {
        match algorithm {
            Algorithm::Cksum => Self::Cksum(Cksum::default()),
            Algorithm::Md5 => Self::Md5(Md5::new()),
            Algorithm::Sha1 => Self::Sha1(Sha1::new()),
            Algorithm::Sha224 => Self::Sha224(Sha224::new()),
            Algorithm::Sha256 => Self::Sha256(Sha256::new()),
            Algorithm::Sha384 => Self::Sha384(Sha384::new()),
            Algorithm::Sha512 => Self::Sha512(Sha512::new()),
            Algorithm::Sha3_256 => Self::Sha3_256(Box::default()),
        }
    }

    pub(super) fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Cksum(hasher) => hasher.update(bytes),
            Self::Md5(hasher) => hasher.update(bytes),
            Self::Sha1(hasher) => hasher.update(bytes),
            Self::Sha224(hasher) => hasher.update(bytes),
            Self::Sha256(hasher) => hasher.update(bytes),
            Self::Sha384(hasher) => hasher.update(bytes),
            Self::Sha512(hasher) => hasher.update(bytes),
            Self::Sha3_256(hasher) => hasher.update(bytes),
        }
    }

    pub(super) fn matches(self, recorded: &Recorded) -> bool {
        match self {
            Self::Cksum(hasher) => hasher.matches(recorded),
            Self::Md5(hasher) => hasher.finalize()[..] == recorded.value[..],
            Self::Sha1(hasher) => hasher.finalize()[..] == recorded.value[..],
            Self::Sha224(hasher) => hasher.finalize()[..] == recorded.value[..],
            Self::Sha256(hasher) => hasher.finalize()[..] == recorded.value[..],
            Self::Sha384(hasher) => hasher.finalize()[..] == recorded.value[..],
            Self::Sha512(hasher) => hasher.finalize()[..] == recorded.value[..],
            Self::Sha3_256(hasher) => hasher.finalize()[..] == recorded.value[..],
        }
    }
}

/// What an entry's data is compared with when it is read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Check {
    /// The sum of every byte, which the CPIO `crc` layout records. It is no
    /// CRC, whatever its name says.
    Sum(u32),
    Digest(Recorded),
    /// Multiple checks in one Apple Archive header cover the same bytes.
    Together(Vec<Recorded>),
}

impl Check {
    pub(super) const fn label(&self) -> &'static str {
        match self {
            Self::Sum(_) => "CPIO sum",
            Self::Digest(recorded) => recorded.algorithm.label(),
            Self::Together(_) => "Apple Archive checks",
        }
    }

    pub(super) fn value(&self) -> String {
        match self {
            Self::Sum(sum) => format!("{sum:08x}"),
            Self::Digest(recorded) => recorded.hex(),
            Self::Together(checks) => checks
                .iter()
                .map(|record| format!("{} {}", record.algorithm.label(), record.hex()))
                .collect::<Vec<_>>()
                .join(", "),
        }
    }
}

/// A [`Check`] under way.
pub(super) enum Checking<'a> {
    Sum(u32, u32),
    Digest(Box<Hasher>, &'a Recorded),
    Together(Vec<(Hasher, &'a Recorded)>),
}

impl<'a> Checking<'a> {
    pub(super) fn start(check: &'a Check) -> Self {
        match check {
            Check::Sum(sum) => Self::Sum(0, *sum),
            Check::Together(checks) => Self::Together(
                checks
                    .iter()
                    .map(|r| (Hasher::new(r.algorithm), r))
                    .collect(),
            ),
            Check::Digest(recorded) => {
                Self::Digest(Box::new(Hasher::new(recorded.algorithm)), recorded)
            }
        }
    }

    pub(super) fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Sum(sum, _) => {
                for &byte in bytes {
                    *sum = sum.wrapping_add(u32::from(byte));
                }
            }
            Self::Digest(hasher, _) => hasher.update(bytes),
            Self::Together(hashes) => {
                for (hasher, _) in hashes {
                    hasher.update(bytes);
                }
            }
        }
    }

    pub(super) fn passes(self) -> bool {
        match self {
            Self::Sum(sum, recorded) => sum == recorded,
            Self::Digest(hasher, recorded) => hasher.matches(recorded),
            Self::Together(hashes) => {
                !hashes.is_empty()
                    && hashes
                        .into_iter()
                        .all(|(hash, record)| hash.matches(record))
            }
        }
    }
}
