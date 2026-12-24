//! The files of a set: how they are named, where they are found, and what a
//! volume says about its first and last file.

use std::collections::BTreeSet;

use super::header::{Common, u32_at, u64_at};
use crate::archive::ArchiveError;
use crate::archive::source::Beside;

/// How a file of a set is named: `data` and 1 in `data1.cab`.
#[derive(Clone, Debug)]
pub(super) struct SetName {
    stem: String,
    pub number: u32,
    /// Whether it is a volume, and not `data1.hdr`.
    pub volume: bool,
    upper: bool,
}

impl SetName {
    /// A name without a number is taken for the first of its set.
    pub(super) fn parse(name: &str) -> Self {
        let (base, extension) = name.rsplit_once('.').unwrap_or((name, ""));
        let stem = base.trim_end_matches(|c: char| c.is_ascii_digit());
        Self {
            number: base[stem.len()..].parse().unwrap_or(1),
            stem: stem.to_owned(),
            volume: !extension.eq_ignore_ascii_case("hdr"),
            upper: extension.starts_with(|c: char| c.is_ascii_uppercase()),
        }
    }

    pub(super) fn header(&self) -> String {
        format!("{}1.{}", self.stem, if self.upper { "HDR" } else { "hdr" })
    }

    pub(super) fn cabinet(&self, number: u32) -> String {
        let extension = if self.upper { "CAB" } else { "cab" };
        format!("{}{number}.{extension}", self.stem)
    }

    /// The numbers of the volumes that are there.
    pub(super) fn volumes(&self, beside: &mut Beside<'_>) -> Result<BTreeSet<u32>, ArchiveError> {
        Ok(beside
            .names_here()?
            .into_iter()
            .filter_map(|name| {
                let number = name
                    .get(..self.stem.len())
                    .filter(|stem| stem.eq_ignore_ascii_case(&self.stem))
                    .and_then(|_| name[self.stem.len()..].rsplit_once('.'))
                    .filter(|(_, extension)| extension.eq_ignore_ascii_case("cab"))?
                    .0;
                let plain = !number.starts_with('0') && number.bytes().all(|b| b.is_ascii_digit());
                number.parse().ok().filter(|_| plain)
            })
            .collect())
    }
}

/// What a volume says about the files it has.
#[derive(Clone, Copy, Debug)]
pub(super) struct Volume {
    /// Where the volume starts in the [`SetSource`], and its length.
    pub at: u64,
    pub length: u64,
    pub first: u32,
    pub last: u32,
    /// The offset and the length of what the volume has of its first file,
    /// which can go on from the volume before.
    pub first_part: (u64, u64),
    /// And of its last file, which can go on in the next volume.
    pub last_part: (u64, u64),
}

/// The most a volume says about its files.
pub(super) const VOLUME_HEAD: usize = 20 + 64;

impl Volume {
    /// `head` is the start of the volume, [`VOLUME_HEAD`] bytes if it has
    /// them. `None` when it is not a volume of a set of this version.
    pub(super) fn parse(head: &[u8], at: u64, length: u64, major: u32) -> Option<Self> {
        if Common::parse(head)?.major() != major {
            return None;
        }
        let word = |number: usize| {
            if major <= 5 {
                u32_at(head, 36 + 4 * number).map(u64::from)
            } else {
                u64_at(head, 36 + 8 * number)
            }
        };
        Some(Self {
            at,
            length,
            first: u32_at(head, 28)?,
            last: u32_at(head, 32)?,
            first_part: (word(0)?, word(2)?),
            last_part: (word(3)?, word(5)?),
        })
    }

    pub(super) fn has(&self, index: u32) -> bool {
        (self.first..=self.last).contains(&index)
    }
}
