//! Which formats can be written in parts and with data for a repair. The
//! page Parts and the draft ask only here, so a format that learns it
//! changes nothing else.

use arcforge_core::archive::rar::RarVersion;
use arcforge_core::archive::{CreateFormat, VolumeKind};

use super::draft::Draft;
use super::kinds::ArchiveKind;

/// Why the archive has no such thing, and the format that has it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Missing {
    pub why: &'static str,
    pub instead: WayOut,
}

/// What the button beside the reason does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum WayOut {
    Kind(ArchiveKind),
    Rar5,
    /// Write the archive in parts.
    Split,
    /// Put all items into one archive.
    Together,
}

impl WayOut {
    pub(super) fn title(self) -> String {
        match self {
            Self::Kind(kind) => format!("Use {}", kind.name()),
            Self::Rar5 => "Use RAR 5".into(),
            Self::Split => "Make Parts".into(),
            Self::Together => "Make One Archive".into(),
        }
    }
}

const RAR: WayOut = WayOut::Kind(ArchiveKind::Rar);

/// The format of `draft` without its parts and recovery data, to ask what it
/// can do.
fn plain(draft: &Draft) -> CreateFormat {
    Draft {
        kind: draft.kind,
        rar: draft.rar,
        ..Draft::default()
    }
    .format()
}

/// The ways to cut the archive, the usual one first.
pub(super) fn ways(draft: &Draft) -> &'static [VolumeKind] {
    plain(draft).volume_kinds()
}

/// Whether the archive can be written in parts.
pub(super) fn split(draft: &Draft) -> Result<(), Missing> {
    if draft.each && draft.kind.writes_each() {
        Err(Missing {
            why: "Parts are for one archive. Each item gets an archive of its own now.",
            instead: WayOut::Together,
        })
    } else if ways(draft).is_empty() {
        Err(Missing {
            why: "A self-extracting archive is one program, which cannot run in parts. A 7z can be in parts.",
            instead: WayOut::Kind(ArchiveKind::SevenZip),
        })
    } else {
        Ok(())
    }
}

/// Whether it can hold data for a repair.
pub(super) fn recovery(draft: &Draft) -> Result<(), Missing> {
    match (draft.kind, draft.rar, draft.parts) {
        (ArchiveKind::Rar, RarVersion::Rar4, Some(_)) => Err(Missing {
            why: "A RAR 4 in parts has no recovery data. RAR 5 has.",
            instead: WayOut::Rar5,
        }),
        (ArchiveKind::Rar, ..) => Ok(()),
        _ => Err(Missing {
            why: "Only RAR has recovery data.",
            instead: RAR,
        }),
    }
}

/// Whether parts that replace lost ones can be written beside it.
pub(super) fn spare(draft: &Draft) -> Result<(), Missing> {
    match (draft.kind, draft.rar, draft.parts) {
        (ArchiveKind::Rar, RarVersion::Rar5, Some(_)) => Ok(()),
        (ArchiveKind::Rar, RarVersion::Rar4, _) => Err(Missing {
            why: "RAR 4 has no spare parts. RAR 5 has.",
            instead: WayOut::Rar5,
        }),
        (ArchiveKind::Rar, ..) => Err(Missing {
            why: "Spare parts replace lost ones, so the archive needs parts.",
            instead: WayOut::Split,
        }),
        _ => Err(Missing {
            why: "Only RAR has spare parts.",
            instead: RAR,
        }),
    }
}

const MB: u64 = 1_000_000;

/// The size that Several Parts starts with.
pub(super) const FIRST_SIZE: u64 = 100 * MB;

/// The sizes the page offers: one for mail, where most servers refuse more
/// than 20 MB with its encoding, and the disks and limits RAR lists.
pub(super) fn sizes(draft: &Draft) -> Vec<(u64, String)> {
    let suggested = draft
        .cut()
        .into_iter()
        .flat_map(|cut| plain(draft).suggested_volume_sizes(cut));
    std::iter::once((10 * MB, "10 MB (mail)"))
        .chain(suggested)
        .map(|(size, label)| (size, label.to_owned()))
        .collect()
}

/// A size as people write it: "250 MB", "1.5 GB", "650 MiB", "2000000".
pub(super) fn parse_size(text: &str) -> Result<u64, String> {
    let text = text.trim();
    let end = text
        .find(|character: char| !(character.is_ascii_digit() || matches!(character, '.' | ',')))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(end);
    let number = number.replace(',', ".");
    let scale: u64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" | "byte" | "bytes" => 1,
        "k" | "kb" => 1000,
        "kib" => 1 << 10,
        "m" | "mb" => MB,
        "mib" => 1 << 20,
        "g" | "gb" => 1000 * MB,
        "gib" => 1 << 30,
        "t" | "tb" => MB * MB,
        "tib" => 1 << 40,
        _ => return Err("Write a number and MB or GB, such as 250 MB.".into()),
    };
    let (whole, part) = number.split_once('.').unwrap_or((&number, ""));
    let digits = |text: &str| text.chars().all(|character| character.is_ascii_digit());
    if whole.is_empty() || !digits(whole) || !digits(part) || part.len() > 6 {
        return Err("Write a number and MB or GB, such as 250 MB.".into());
    }
    let too_large = || "This is larger than any disk.".to_owned();
    let fraction: u64 = format!("{part:0<6}").parse().unwrap_or(0);
    let bytes = whole
        .parse::<u64>()
        .ok()
        .and_then(|whole| whole.checked_mul(scale))
        .and_then(|bytes| {
            let rest = u128::from(fraction) * u128::from(scale) / 1_000_000;
            bytes.checked_add(u64::try_from(rest).ok()?)
        })
        .filter(|bytes| *bytes <= 1 << 50)
        .ok_or_else(too_large)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_read_as_people_write_it() {
        for (text, bytes) in [
            ("250 MB", 250_000_000),
            (" 250mb ", 250_000_000),
            ("1.5 GB", 1_500_000_000),
            ("1,5 gb", 1_500_000_000),
            ("650 MiB", 650 << 20),
            ("2 GiB", 2 << 30),
            ("100000", 100_000),
            ("4.7 G", 4_700_000_000),
        ] {
            assert_eq!(parse_size(text), Ok(bytes), "{text}");
        }
        for text in ["", "MB", "10 apples", "1.2.3 MB", "-5 MB", "9999999 TB"] {
            assert!(parse_size(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_format_offers_only_sizes_that_its_parts_can_have() {
        for kind in ArchiveKind::all() {
            for cut in VolumeKind::ALL {
                let draft = Draft {
                    kind,
                    cut: Some(cut),
                    parts: Some(FIRST_SIZE),
                    ..Draft::default()
                };
                if split(&draft).is_err() {
                    continue;
                }
                for (size, label) in sizes(&draft) {
                    let draft = Draft {
                        parts: Some(size),
                        ..draft.clone()
                    };
                    assert_eq!(draft.size_problem(), None, "{kind:?} {label}");
                }
            }
        }
    }

    #[test]
    fn every_reason_has_a_way_out_that_works() {
        for kind in ArchiveKind::all() {
            for rar in RarVersion::ALL {
                for size in [None, Some(FIRST_SIZE)] {
                    let draft = Draft {
                        kind,
                        rar,
                        parts: size,
                        each: size.is_none(),
                        ..Draft::default()
                    };
                    for ask in [split, recovery, spare] {
                        // Some reasons need two steps, never more.
                        let mut draft = draft.clone();
                        for _ in 0..3 {
                            let Err(missing) = ask(&draft) else { break };
                            assert!(missing.why.ends_with('.'));
                            match missing.instead {
                                WayOut::Kind(kind) => draft.kind = kind,
                                WayOut::Rar5 => draft.rar = RarVersion::Rar5,
                                WayOut::Split => draft.parts = Some(FIRST_SIZE),
                                WayOut::Together => draft.each = false,
                            }
                        }
                        assert!(ask(&draft).is_ok(), "{kind:?} {rar:?}");
                    }
                }
            }
        }
    }
}
