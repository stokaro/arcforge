//! What each of ArcForge's RAR 5 levels does (#629).
//!
//! rars codes the format; ArcForge decides here how hard each level
//! searches, and hands rars every knob of it, even what the filter search
//! and the store probe measure with ([`SCREENING`]), so a change to rars's
//! own ladder cannot change what ArcForge writes. RAR 4 still packs at
//! rars's levels.
//!
//! Levels 1 to 5 take about RAR 7's time at RAR's sizes or smaller (#399,
//! #403, #605). Smallest is the search rars used before its levels followed
//! RAR's: several times RAR's Best in time for a little less size.
//! `docs/reference/rars.md` records the measurements behind each row.
//!
//! `research/rars-eval` includes this file to measure these levels, so it
//! uses nothing but rars.

use rars::{Rar50Screening, Rar50Settings};

/// Smallest, past RAR's Best; ArcForge offers it as `RAR_SMALLEST_LEVEL`.
pub(crate) const SMALLEST_LEVEL: u8 = 6;

/// What every level's filter search and store probe measure with, where
/// they do not use the level's own parse: the values rars's ladder held when
/// ArcForge took its levels over (#629), so the archives stay as they were.
const SCREENING: Rar50Screening = Rar50Screening {
    // The filter search judges by byte statistics, not sample encodes, up
    // to eight candidates: levels 1 to 3.
    statistics_up_to_candidates: 8,
    // A run's filter search measures with no more than this.
    run_search_nice_match_length: 64,
    run_search_parse_passes: 2,
    run_search_match_candidates: 32,
    // Whether a member of 1 MiB or more is stored is probed with this lazy
    // parse.
    probe_match_candidates: 8,
    probe_lazy_lookahead: 2,
    probe_nice_match_length: 512,
    probe_parse_passes: 3,
};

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
    /// Whether greedy matching over a window of 1 MiB or more searches rows
    /// it fills sparsely.
    sparse_rows: bool,
    /// Whether matching looks for matches of two and three bytes. Long
    /// chains and a shortest path priced from a guess take none either way.
    short_matches: bool,
    lazy: bool,
    lookahead: usize,
    shortest_path: bool,
    nice: usize,
    passes: usize,
    /// Whether a shortest path priced once prices from a quick parse of the
    /// block rather than from a guess.
    seeded_pricing: bool,
    tree_impatience: u8,
    long_chains: bool,
    /// With long chains: the nice length and screening lookahead of the
    /// shortest path a whole member takes where its samples favor it.
    whole_member: Option<(usize, usize)>,
}

const MIB: u64 = 1 << 20;

/// Greedy matching over short chains, or sparse rows, without filters.
/// Looking for matches of two and three bytes would take a fifth to a third
/// more time here; it packs binaries 2 percent smaller, and text no smaller.
const FASTEST: Rar5Level = Rar5Level {
    method: 1,
    dictionary: MIB,
    filter_search: false,
    candidates: 4,
    greedy: true,
    sparse_rows: true,
    short_matches: false,
    lazy: false,
    lookahead: 2,
    shortest_path: false,
    nice: 512,
    passes: 3,
    seeded_pricing: false,
    tree_impatience: 0,
    long_chains: false,
    whole_member: None,
};

/// Lazy matching two bytes ahead; rars walks these chains as rows. Matches
/// of two and three bytes would make text and x86 code larger here too.
const FAST: Rar5Level = Rar5Level {
    method: 2,
    filter_search: true,
    candidates: 8,
    greedy: false,
    sparse_rows: false,
    lazy: true,
    ..FASTEST
};

/// Lazy matching over long chains, and a whole-member shortest path where
/// that packs smaller.
const NORMAL: Rar5Level = Rar5Level {
    method: 3,
    dictionary: 4 * MIB,
    short_matches: true,
    lookahead: 1,
    nice: 128,
    passes: 1,
    tree_impatience: 2,
    long_chains: true,
    whole_member: Some((32, 2)),
    ..FAST
};

/// The shortest path priced once.
const GOOD: Rar5Level = Rar5Level {
    method: 4,
    dictionary: 4 * MIB,
    candidates: 12,
    short_matches: true,
    lookahead: 2,
    shortest_path: true,
    nice: 64,
    passes: 1,
    tree_impatience: 1,
    long_chains: false,
    whole_member: None,
    ..FAST
};

/// More candidates, and one pass priced from a quick parse. rars's own way
/// to that, two passes of which the first is a walk, takes a tenth more time
/// on source trees, and looking for matches of two and three bytes would take
/// a sixth more.
const BEST: Rar5Level = Rar5Level {
    method: 5,
    dictionary: 8 * MIB,
    candidates: 14,
    short_matches: false,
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
    tree_impatience: 0,
    ..GOOD
};

impl Rar5Level {
    fn settings(&self) -> rars::Result<Rar50Settings> {
        // Only a starting value: every knob is set below.
        let start = Rar50Settings::for_level(1)?;
        Ok(start
            .with_method(self.method)
            .with_max_dictionary_size(self.dictionary)
            .with_filter_search(self.filter_search)
            .with_match_candidates(self.candidates)
            .with_greedy(self.greedy)
            .with_sparse_rows(self.sparse_rows)
            .with_short_matches(self.short_matches)
            .with_lazy_matching(self.lazy)
            .with_lazy_lookahead(self.lookahead)
            .with_shortest_path(self.shortest_path)
            .with_nice_match_length(self.nice)
            .with_parse_passes(self.passes)
            .with_seeded_pricing(self.seeded_pricing)
            .with_tree_impatience(self.tree_impatience)
            .with_long_chains(self.long_chains)
            .with_whole_member_shortest_path(self.whole_member)
            .with_screening(Some(SCREENING)))
    }
}

/// What a RAR 5 archive compresses with at `level`: 1 to 5 or
/// [`SMALLEST_LEVEL`]. `None` for 0, which stores, and any other value.
pub(crate) fn rar5_settings(level: u8) -> rars::Result<Option<Rar50Settings>> {
    let row = match level {
        1 => FASTEST,
        2 => FAST,
        3 => NORMAL,
        4 => GOOD,
        5 => BEST,
        SMALLEST_LEVEL => SMALLEST,
        _ => return Ok(None),
    };
    row.settings().map(Some)
}
