//! What each of ArcForge's RAR 5 levels does (#629).
//!
//! rars codes the format; ArcForge decides here how hard each level
//! searches, and hands rars every knob of it, so a change to rars's own
//! ladder does not change what ArcForge writes. Three of rars's heuristics
//! still read ladder values (filter screening, a run's filter search and
//! the store probe); the fork pins them with a test, so a sync that
//! changes one fails there first. RAR 4 still packs at rars's levels.
//!
//! Levels 1 to 5 take about RAR 7's time at RAR's sizes or smaller (#399,
//! #403, #605). Smallest is the search rars used before its levels followed
//! RAR's: several times RAR's Best in time for a little less size.
//! `docs/reference/rars.md` records the measurements behind each row.
//!
//! `research/rars-eval` includes this file to measure these levels, so it
//! uses nothing but rars.

use rars::Rar50Settings;

/// Smallest, past RAR's Best; ArcForge offers it as `RAR_SMALLEST_LEVEL`.
pub(crate) const SMALLEST_LEVEL: u8 = 6;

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
    fn settings(&self) -> rars::Result<Rar50Settings> {
        // Only a starting value: every knob is set below.
        let start = Rar50Settings::for_level(1)?;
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
