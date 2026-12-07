//! What each of ArcForge's RAR 5 levels does (#629).
//!
//! rars codes the format; ArcForge decides here how hard each level
//! searches, and hands rars every knob of it, so a change to rars's own
//! ladder cannot change what ArcForge writes. RAR 4 still packs at rars's
//! levels.
//!
//! Levels 1 to 5 take about RAR 7's time at RAR's sizes or smaller (#399,
//! #403, #605). Smallest is the search rars used before its levels followed
//! RAR's: several times RAR's Best in time for a little less size.
//! `docs/reference/rars.md` records the measurements behind each row.

use rars::Rar50Settings;

use super::create::RAR_SMALLEST_LEVEL;
use super::map_error;
use crate::archive::ArchiveError;

/// One level, knob by knob. See [`Rar50Settings`] for what each does.
#[derive(Clone, Copy, Debug)]
struct Rar5Level {
    /// The method members record, as `rar -m` numbers it.
    method: u8,
    /// The largest dictionary the writer fits to the data.
    dictionary: u64,
    filter_search: bool,
    candidates: usize,
    greedy: bool,
    lazy: bool,
    lookahead: usize,
    shortest_path: bool,
    nice: usize,
    passes: usize,
    seeded_pricing: bool,
    tree_impatience: u8,
    long_chains: bool,
    /// With long chains: the nice length and screening lookahead of the
    /// shortest path a whole member takes where its samples favor it.
    whole_member: Option<(usize, usize)>,
    side_by_side: bool,
    side_by_side_runs: bool,
}

const MIB: u64 = 1 << 20;

/// Greedy matching over short chains, without filters.
const FASTEST: Rar5Level = Rar5Level {
    method: 1,
    dictionary: MIB,
    filter_search: false,
    candidates: 4,
    greedy: true,
    lazy: false,
    lookahead: 2,
    shortest_path: false,
    nice: 512,
    passes: 3,
    seeded_pricing: false,
    tree_impatience: 0,
    long_chains: false,
    whole_member: None,
    side_by_side: false,
    side_by_side_runs: false,
};

/// Lazy matching two bytes ahead; rars walks these chains as rows.
const FAST: Rar5Level = Rar5Level {
    method: 2,
    filter_search: true,
    candidates: 8,
    greedy: false,
    lazy: true,
    ..FASTEST
};

/// Lazy matching over long chains, and a whole-member shortest path where
/// that packs smaller.
const NORMAL: Rar5Level = Rar5Level {
    method: 3,
    dictionary: 4 * MIB,
    lookahead: 1,
    nice: 128,
    passes: 1,
    tree_impatience: 2,
    long_chains: true,
    whole_member: Some((32, 2)),
    ..FAST
};

/// The shortest path priced once, with members searched side by side.
const GOOD: Rar5Level = Rar5Level {
    method: 4,
    dictionary: 4 * MIB,
    candidates: 12,
    lazy: true,
    lookahead: 2,
    shortest_path: true,
    nice: 64,
    passes: 1,
    tree_impatience: 1,
    long_chains: false,
    whole_member: None,
    side_by_side_runs: true,
    ..FAST
};

/// More candidates and a pass priced against a quick parse.
const BEST: Rar5Level = Rar5Level {
    method: 5,
    dictionary: 8 * MIB,
    candidates: 14,
    nice: 128,
    seeded_pricing: true,
    ..GOOD
};

/// rars's old level 5: many candidates and five pricing passes.
const SMALLEST: Rar5Level = Rar5Level {
    method: 5,
    dictionary: 16 * MIB,
    candidates: 128,
    nice: 512,
    passes: 5,
    seeded_pricing: false,
    tree_impatience: 0,
    side_by_side_runs: false,
    ..GOOD
};

impl Rar5Level {
    fn settings(&self) -> Result<Rar50Settings, ArchiveError> {
        // Only a starting value: every knob is set below.
        let start = Rar50Settings::for_level(1).map_err(|error| map_error(&error, None))?;
        Ok(start
            .with_method(self.method)
            .with_max_dictionary_size(self.dictionary)
            .with_filter_search(self.filter_search)
            .with_match_candidates(self.candidates)
            .with_greedy(self.greedy)
            .with_lazy_matching(self.lazy)
            .with_lazy_lookahead(self.lookahead)
            .with_shortest_path(self.shortest_path)
            .with_nice_match_length(self.nice)
            .with_parse_passes(self.passes)
            .with_seeded_pricing(self.seeded_pricing)
            .with_tree_impatience(self.tree_impatience)
            .with_long_chains(self.long_chains)
            .with_whole_member_shortest_path(self.whole_member)
            .with_side_by_side(self.side_by_side)
            .with_side_by_side_runs(self.side_by_side_runs))
    }
}

/// What a RAR 5 archive compresses with at `level`: 1 to 5 or
/// [`RAR_SMALLEST_LEVEL`]. `None` for 0, which stores, and any other value.
pub(super) fn rar5_settings(level: u8) -> Result<Option<Rar50Settings>, ArchiveError> {
    let row = match level {
        1 => FASTEST,
        2 => FAST,
        3 => NORMAL,
        4 => GOOD,
        5 => BEST,
        RAR_SMALLEST_LEVEL => SMALLEST,
        _ => return Ok(None),
    };
    row.settings().map(Some)
}

#[cfg(test)]
mod tests {
    use rars::{Archive, ArchiveReader, ArchiveVersion, Builder, CompressionTuning};
    use sha2::{Digest, Sha256};

    use super::rar5_settings;
    use crate::archive::rar::RAR_SMALLEST_LEVEL;

    const LEVELS: [u8; 6] = [1, 2, 3, 4, 5, RAR_SMALLEST_LEVEL];

    /// Text, x86-like code the filter search gives an E8 filter, noise
    /// that is stored, and small files: what each level decides about.
    fn members() -> Vec<(&'static str, Vec<u8>)> {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let words: [&[u8]; 8] = [
            b"archive ",
            b"member ",
            b"window ",
            b"level ",
            b"match ",
            b"filter ",
            b"solid ",
            b"header\n",
        ];
        let mut text = Vec::new();
        while text.len() < 192 * 1024 {
            text.extend_from_slice(words[(next() % words.len() as u64) as usize]);
        }
        let mut code = Vec::new();
        while code.len() < 96 * 1024 {
            match next() % 4 {
                0 => {
                    code.push(0xe8);
                    let target = (next() % 64) as i32 * 64 - code.len() as i32;
                    code.extend_from_slice(&target.to_le_bytes());
                }
                1 => code.extend_from_slice(&[0x48, 0x89, 0xc7, 0x48, 0x83, 0xc4, 0x08]),
                2 => code.extend_from_slice(&[0x55, 0x48, 0x89, 0xe5]),
                _ => code.extend_from_slice(&[0x5d, 0xc3, 0x90, 0x90]),
            }
        }
        let noise = (0..32 * 1024).map(|_| next() as u8).collect();
        let small = "a short line that repeats\n".repeat(60).into_bytes();
        vec![
            ("text/words.txt", text),
            ("bin/code.bin", code),
            ("bin/noise.bin", noise),
            ("small/a.txt", small),
        ]
    }

    fn write(builder: Builder, solid: bool) -> Vec<u8> {
        let mut builder = builder.solid(solid);
        for (name, data) in members() {
            builder
                .add_bytes(name.as_bytes().to_vec(), data, None, None)
                .unwrap();
        }
        builder.to_bytes().unwrap()
    }

    fn with_level(level: u8, solid: bool) -> Vec<u8> {
        let settings = rar5_settings(level).unwrap().unwrap();
        write(
            Builder::new(ArchiveVersion::Rar50).rar50_settings(settings),
            solid,
        )
    }

    /// The packed size and SHA-256 of every member's packed data, in
    /// order. The producer record names the rars version, so the archive's
    /// own bytes change with every rars release; the packed data does not.
    fn packed(archive: &[u8]) -> (u64, String) {
        let Archive::Rar50Plus(parsed) = ArchiveReader::read(archive).unwrap() else {
            panic!("a RAR 5 archive");
        };
        let mut hash = Sha256::new();
        let mut size = 0;
        for file in parsed.files() {
            let range = file.block.data_range.clone();
            size += range.len() as u64;
            hash.update(&archive[range]);
        }
        let digest = hash.finalize();
        (
            size,
            digest.iter().map(|byte| format!("{byte:02x}")).collect(),
        )
    }

    /// Before ArcForge kept its levels, they were rars's rar-like ladder
    /// and, for Smallest, rars's kept ladder at level 5. The settings write
    /// exactly what those did.
    #[test]
    fn each_level_writes_what_the_rars_ladder_wrote() {
        for level in LEVELS {
            let (rars_level, tuning) = if level == RAR_SMALLEST_LEVEL {
                (5, CompressionTuning::Rars)
            } else {
                (level, CompressionTuning::RarLike)
            };
            for solid in [false, true] {
                let ladder = Builder::new(ArchiveVersion::Rar50)
                    .compression_level(Some(rars_level))
                    .compression_tuning(tuning);
                assert!(
                    with_level(level, solid) == write(ladder, solid),
                    "level {level} solid {solid}"
                );
            }
        }
    }

    /// What each level packs [`members`] into, so no change to rars
    /// changes a level unnoticed. A deliberate change to a level updates
    /// its rows here and its measurements in `docs/reference/rars.md`.
    #[test]
    fn each_level_packs_what_it_packed() {
        // Level, solid, packed bytes, SHA-256 of the packed data.
        let expected: [(u8, bool, u64, &str); 12] = [
            (
                1,
                false,
                87535,
                "68e10878ec92555124c2cafdeb30a31a5d050033c16ad3faf97303485f8a2d33",
            ),
            (
                1,
                true,
                87548,
                "220e140767251593db0e4c167cb483e71bc7170dbd00bf4970be158e40e292f4",
            ),
            (
                2,
                false,
                78393,
                "75bb37f7e50b8e4c40eb379477d344dd5f4690bd3b58773766907e31329a0c2e",
            ),
            (
                2,
                true,
                78488,
                "79491d70bf4ce22defc4172f66daf39605a2033c611b443695e18ca6fb744c6a",
            ),
            (
                3,
                false,
                72173,
                "759187e5d0217b168bd6af4986a13c4c66f2ece7086a6ca02d5cde5644f7fd48",
            ),
            (
                3,
                true,
                70349,
                "39649ca69f17782f58d9e510f24ae893e0ab50f852ed3355255ec4b54eeb3db0",
            ),
            (
                4,
                false,
                68818,
                "0573f8f7c6ac5e9b9c5a181507b865c6c68af59f7a781f8472f09e04f26dc14a",
            ),
            (
                4,
                true,
                68950,
                "9720a01e8aa431c6ac2a2f67dbb0dfddbf596dfa8e8ffb2686196550e968fbf1",
            ),
            (
                5,
                false,
                66744,
                "1c8ff810dca04e12b2ea92c80abe20893cdf45413443098362ba6f57aa6feabb",
            ),
            (
                5,
                true,
                66851,
                "910c106812979a9f83eea9de3175bd1cff7e7d477159b7c4ad5be78499837f6d",
            ),
            (
                6,
                false,
                64508,
                "7b5dab72bf920ce11e29508643ead2a3c526543964cfe93b2937b3a7e26fdd26",
            ),
            (
                6,
                true,
                64601,
                "a00b251f4bedc3085fb8346938bab352f7794ed359329c12d1563fb8f8920071",
            ),
        ];
        let found: Vec<_> = LEVELS
            .iter()
            .flat_map(|&level| [false, true].map(|solid| (level, solid)))
            .map(|(level, solid)| {
                let (size, digest) = packed(&with_level(level, solid));
                (level, solid, size, digest)
            })
            .collect();
        let report: Vec<String> = found
            .iter()
            .map(|(level, solid, size, digest)| {
                format!("({level}, {solid}, {size}, \"{digest}\"),")
            })
            .collect();
        assert!(
            found.len() == expected.len()
                && found.iter().zip(&expected).all(|(found, expected)| {
                    (found.0, found.1, found.2, found.3.as_str())
                        == (expected.0, expected.1, expected.2, expected.3)
                }),
            "the levels packed:\n{}",
            report.join("\n")
        );
    }
}
