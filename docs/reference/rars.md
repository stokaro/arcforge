# rars: ArcForge's build

ArcForge takes the [rars](https://github.com/bitplane/rars) crate from the
[`arcforge` branch of stokaro/rars](https://github.com/stokaro/rars/tree/arcforge),
a fork that carries ArcForge's modifications on top of upstream `master`, one
commit each. The root `Cargo.toml` names it as a Git dependency pinned to one
commit of that branch, and `Cargo.lock` records the commit. ArcForge can fix
what blocks it there without waiting for an upstream release, and pulls
upstream changes in by rebasing the branch.

| | |
| --- | --- |
| Pinned commit | [`d6fba9444cd87d575faedfdac4f16a92f64a1a77`](https://github.com/stokaro/rars/commit/d6fba9444cd87d575faedfdac4f16a92f64a1a77) on the fork's `arcforge` branch. This adds [a name index for the writer](#look-up-names-when-adding-members) to `d3391c91`. The package is `arcforge-rars` `0.13.7+arcforge` and the library is named `rars`. |
| Upstream base | [`eec9cbe18ed7754be1d0550642829040f08f50c8`](https://github.com/bitplane/rars/commit/eec9cbe18ed7754be1d0550642829040f08f50c8), 23 December 2026 (the merge of bitplane/rars#1350, after release 0.13.6), upstream `master` |
| Before | `62dd0719afac1d5cbf7a18bc34e8bb6ccbfcdfe2` on upstream `3cbd367c` (19 December 2026), published as `arcforge-rars` `0.13.3+arcforge` and kept reachable by the fork's tag `arcforge-62dd0719` and its branch `arcforge-rars-publish`; before that `3dc760ca6458f198935bede120f84d732c8ef214`, the same source as the package `rars`; before that `a595a5b0ed8609ba83f961fc88cd62ff482e8a41` on the same base (7 December 2026), `86affa07` with the settings API and ArcForge's level values, kept reachable by the fork's tag `arcforge-a595a5b0`; before that `86affa076db6760aa64c8c663e0f74623a06ba54` on the same base (7 December 2026), kept reachable by the fork's tag `arcforge-86affa07`; before that `50c8346677e2220990f05e670b16ccf33d6835b6` on upstream `b709d091` (7 December 2026), kept reachable by the fork's tag `arcforge-50c83466`; before that `927def831790f7b82db328b7fd324847e663ffc0` on the same base (6 December 2026), kept reachable by the fork's tag `arcforge-927def83`; before that `56a1b6c3316f95e281ed16d08af7e88a7fa92092` on the same base (6 December 2026), kept reachable by the fork's tag `arcforge-56a1b6c3`; before that `74f75a1eb539b1d4597d1c3fa9b76534d894f294` on the same base (6 December 2026), kept reachable by the fork's tag `arcforge-74f75a1e`; before that `855143068e2766a5b7eaf8cc2f1658091d0a304e` on the same base (6 December 2026), kept reachable by the fork's tag `arcforge-85514306`; before that `fda3ff617e6c7d222568421abc97f4d82da4e863` on the same base (5 December 2026), kept reachable by the fork's tag `arcforge-fda3ff61`; before that `c7674ee3ed4153faa9738c267836738277c67ab0` on upstream `98d1ed26` (5 December 2026), kept reachable by the fork's tag `arcforge-c7674ee3`; before that `80900b85214d31ae91f9d047056f7f2c605f9a36` on the same base (4 December 2026), kept reachable by the fork's tag `arcforge-80900b85`; before that `e220217e74c090dc3d7973187d58cd38fffe6b21` on upstream `24db4147` (4 December 2026), kept reachable by the fork's tag `arcforge-e220217e`; before that `52490c6cd225685a533112903c174c338fc0d839` (3 December 2026), copied into `vendor/rars`; before that rars 0.13.2 as published on crates.io |
| License | Apache-2.0, in the branch's [`COPYING`](https://github.com/stokaro/rars/blob/arcforge/COPYING) and in the [dependency notices](../../licenses/dependencies.md) |
| Fixtures | ArcForge's tests read copies of the rars fixtures they use from [`tests/fixtures/rars`](../../tests/fixtures/rars/README.md), which records their licenses |
| Users | `arcforge-core`'s RAR provider (`crates/core/src/archive/rar`, #83) through the workspace dependency, and `research/rars-eval`, which pins the same commit |

The branch's [`ARCFORGE.md`](https://github.com/stokaro/rars/blob/arcforge/ARCFORGE.md)
explains the branch, its policy and the steps of a sync. Its CI runs
upstream's checks and rars's library tests on each of ArcForge's six targets;
ArcForge's own CI runs ArcForge's RAR tests, with official UnRAR where RARLAB
publishes a build (see [development](../development.md#official-unrar-in-ci)).

## Syncing with upstream

A sync rebases the `arcforge` branch onto the new upstream `master`, as
`ARCFORGE.md` describes, and ends in ArcForge:

1. Set `rev` of the `rars` dependency in the root `Cargo.toml` and in
   `research/rars-eval/Cargo.toml` to the new head of the branch, and its
   `version` to the new `=` version. Run `cargo fetch` for the root
   lockfile and `cargo update -p arcforge-rars` for the one in
   `research/rars-eval`. In the workspace, `cargo update` of the package
   also moves several packages from `windows-sys` 0.61 to older versions;
   `cargo fetch` changes only the `arcforge-rars` lines. `RARS_VERSION` in
   `crates/core/src/archive/rar/mod.rs` follows the fork's version.
2. Update this page: the pinned commit, the upstream base, and the fork
   commit of each modification below. A modification upstream merged, or
   replaced with something at least as good, moves to
   [Retired modifications](#retired-modifications) with the upstream commit.
   Keep ArcForge's version over upstream's only when it is measurably
   better, and say why here.
3. Regenerate the dependency license snapshot (`cargo fetch --locked && python3
   scripts/update_dependency_licenses.py`, then `cargo xtask notices`), and
   copy any fixture ArcForge's tests newly use into `tests/fixtures/rars`.
4. Run `cargo xtask rars-pin`, `cargo xtask check`, and the RAR tests with
   `ARCFORGE_UNRAR` set to official UnRAR.

`cargo xtask rars-pin` checks that both manifests pin the same commit of the
fork, that both lockfiles resolve it, that the commit is on the `arcforge`
branch, and that this page names the commit and the upstream base it finds
with `git merge-base`. It fetches the two branches, so it needs Git and
network access and is not part of `cargo xtask check`; `--directory DIR`
reads them from a clone of the fork set up as `ARCFORGE.md` describes.

Each entry gives its upstream status as one of: merged upstream (with the
pull request or commit); offered upstream (with the open pull request);
superseded by upstream's own version; ArcForge only, where upstream removed
the path on purpose (with the commit); or not offered yet. ArcForge sends nothing upstream on its own; the owner decides
what to offer.

Two forks have separate jobs. stokaro/rars, an organization fork, holds only
the `arcforge` branch and other ArcForge work that will not go upstream.
Pull requests to bitplane/rars come from the owner's personal fork,
[denisvmedia/rars](https://github.com/denisvmedia/rars), on a branch rebased
onto upstream `master`: GitHub lets upstream's maintainers push to a pull
request's branch only when it comes from a personal fork, so they can adjust
an offer before merging it. bitplane/rars#1096 and #1098, merged on
5 December 2026, were the last offers made from stokaro/rars.

The rebase from `3cbd367c` onto `eec9cbe1` (326 commits, releases 0.13.4 to
0.13.6 and what followed) leaves twenty-one modifications, one commit each and
two of them new, and retires what upstream now does itself (#1004):

- [Check RAR 3 recovery volumes](#check-rar-3-recovery-volumes-before-rebuilding-from-them)
  and [the reuse test](#a-reuse-test-that-does-not-depend-on-the-allocator)
  are superseded by upstream's versions.
- [The side-by-side search](#search-a-member-in-runs-side-by-side) of
  levels 4 and 5, with the two commits that tuned it, gives way to
  upstream's shared tree (bitplane/rars#1168, #1169).
- [The pricing against a quick parse](#price-level-5s-one-pass-from-a-quick-parse)
  first gave way to upstream's quick walk (#1280), which cost level 5 up to
  14 percent more cycles on one thread, and came back.
- The eight commits of level 3's lazy parse are two now, and the test that no
  level turns on a fork knob is part of the commits that add the knobs.
- [Two new knobs](#levels-1-and-2-over-upstreams-searches) keep levels 1 and
  2 from getting slower or larger with upstream's new searches.

An earlier rebase onto `5d04c774` (0.13.4), the fork's branch
`arcforge-5d04c774-c`, was never pinned.

ArcForge's level table follows: the knobs of the retired commits are gone from
it. `BEST` still prices one pass from a quick parse (`seeded_pricing`).

What the new base changes for ArcForge:

- rars now refuses a comment password for an archive without a comment
  (f359c52d), where it ignored one. ArcForge gave one whenever the source's
  headers were encrypted, so saving such an archive without a comment
  failed. A save now gives it only with a comment.
- The filter search measures its samples as the writer cuts them, and solid
  archives cut filters at 64 KiB like the others (bitplane/rars#1307), so
  filtered members change size a little.
- A canceled write stops inside a tree search or a parse (#1343).
- An archive whose members have different passwords opens, and each member
  fails or reads by itself (#1279). A solid RAR 5 archive reads on past a
  member with a damaged filter record (#1329), and more members with a wrong
  declared size are recovered (#1289, #1327).
- AES decryption is faster on x86 (#1123).
- `VolumeSelection` is gone from `extract_engine` (a6531f25), and
  `rar15_40::repair_rev3_volumes_to` takes recovery volumes in another form;
  the evaluation harness uses `VolumeRepair` instead.

No fixture ArcForge copies changed.

`afc` was built with either pin in ArcForge's release profile and measured
on a laptop with an Intel Core i7-1060NG7 (four cores, eight threads,
Ubuntu 26.04). The old build, a byte copy of it as the control and the new
build took turns in rotating order: three rounds at levels 1 to 4 and for
RAR 4, five at level 5, one for Smallest. The rows of RAR 4 and of Smallest
are from a first run at `8aa7c93b`, before level 5
[priced from a quick parse](#price-level-5s-one-pass-from-a-quick-parse)
again. The pinned commit writes the same bytes there, and at levels 1 to 4.
The tree is 71 MB of text, small files, x86 code and random data, the code
is 34 MB of ArcForge's sources, and the binaries are 98 MB of Linux programs
and libraries. The table gives the new pin's medians against the old pin's in
percent. `afc create` reads the archive back, so its time includes a test.

| | 1 thread: wall / CPU / cycles / memory | 8 threads: wall / CPU / cycles / memory | Size, bytes |
| --- | --- | --- | --- |
| Level 1, tree | -5 / -5 / -10 / +10 | -8 / -3 / -7 / +1 | -90 |
| Level 1, tree, solid | -4 / -4 / -10 / -1 | -5 / -6 / -7 / -5 | same |
| Level 1, code | -12 / -13 / -5 / +12 | +10 / +29 / 0 / -4 | -46,577 (-0.498%) |
| Level 1, code, solid | -5 / -4 / -5 / +1 | -2 / -5 / -5 / -6 | same |
| Level 1, bins | +5 / +5 / -17 / +11 | -4 / -4 / -21 / +13 | same |
| Level 1, bins, solid | -11 / -11 / -17 / +7 | -11 / -8 / -19 / -13 | same |
| Level 2, tree | -12 / -12 / -6 / +5 | -7 / -5 / -7 / +7 | -27 |
| Level 2, tree, solid | -19 / -19 / -6 / +6 | -3 / -4 / -11 / +8 | -27 |
| Level 2, code | -12 / -15 / -11 / +2 | -14 / +6 / -10 / -3 | +17 |
| Level 2, code, solid | -9 / -9 / -8 / +14 | +9 / +3 / -1 / +20 | +280 (+0.004%) |
| Level 2, bins | +4 / +4 / -5 / +4 | +2 / +4 / -7 / +31 | -12,350 (-0.037%) |
| Level 2, bins, solid | 0 / 0 / -3 / +6 | +9 / +5 / -6 / -15 | -12,297 (-0.037%) |
| Level 3, tree | 0 / 0 / -4 / -8 | -8 / -10 / -13 / -37 | same |
| Level 3, tree, solid | -20 / -20 / -2 / +40 | -18 / +7 / +1 / -19 | same |
| Level 3, code | -3 / -3 / 0 / -2 | +3 / +6 / 0 / -1 | same |
| Level 3, code, solid | -18 / -18 / -5 / -16 | +1 / -2 / -7 / -33 | same |
| Level 3, bins | +3 / +4 / -2 / -19 | -12 / -17 / -15 / -51 | +318 (+0.001%) |
| Level 3, bins, solid | -2 / -2 / -1 / 0 | -12 / -16 / -13 / -50 | +315 (+0.001%) |
| Level 4, tree | +2 / +2 / 0 / -25 | -9 / -10 / -9 / -27 | same |
| Level 4, tree, solid | +3 / +3 / +1 / +7 | -35 / -17 / -15 / -48 | same |
| Level 4, code | -1 / -1 / -2 / +13 | +24 / +19 / +2 / +9 | same |
| Level 4, code, solid | -10 / -10 / -2 / +8 | -27 / -33 / -30 / -73 | same |
| Level 4, bins | -3 / -3 / -1 / -21 | -5 / -4 / -8 / -18 | +1,094 (+0.003%) |
| Level 4, bins, solid | -9 / -9 / -1 / -3 | -11 / -17 / -15 / -47 | +1,071 (+0.003%) |
| Level 5, tree | -2 / -2 / +1 / -21 | -4 / -7 / -10 / -27 | -21 |
| Level 5, tree, solid | +2 / +2 / +1 / +4 | -39 / -28 / -32 / -56 | -712 (-0.002%) |
| Level 5, code | -1 / -1 / -2 / +12 | -17 / -15 / +1 / +13 | -271 (-0.003%) |
| Level 5, code, solid | -7 / -7 / -2 / +7 | -29 / -11 / -15 / -54 | -559 (-0.009%) |
| Level 5, bins | -1 / -1 / -3 / -12 | -14 / -18 / -16 / -55 | -21,469 (-0.068%) |
| Level 5, bins, solid | -2 / -2 / -2 / +7 | -23 / -21 / -19 / -64 | -21,538 (-0.068%) |
| RAR 4 level 3, tree | +1 / +1 / +1 / -1 | +2 / +2 / 0 / +1 | same |
| RAR 4 level 3, tree, solid | -1 / -1 / +2 / +2 | +1 / 0 / +1 / +2 | same |
| Smallest, tree | -4 / -4 / -1 / +1 | -21 / -20 / -27 / -55 | +5,370 (+0.015%) |
| Smallest, tree, solid | -2 / -2 / -2 / +2 | -14 / +7 / -10 / -37 | +9,677 (+0.028%) |
| Smallest, code | +3 / +3 / +2 / +8 | +27 / +32 / +13 / -2 | -45,628 (-0.540%) |
| Smallest, code, solid | -11 / -11 / -1 / +3 | -27 / +27 / +10 / -31 | -10,313 (-0.183%) |
| Smallest, bins | +6 / +6 / +3 / +12 | -15 / -5 / -10 / -44 | -916,385 (-3.005%) |
| Smallest, bins, solid | +2 / +2 / +3 / 0 | -24 / -4 / -3 / -55 | -883,183 (-2.913%) |

The control stayed within 3 percent of the old build in cycles, but moved
by up to 22 percent in wall time, 24 in CPU time and 12 in peak memory,
because the processor changes its clock with the load and the laptop runs
other services. Only cycles and sizes show differences of a few percent.
Levels 1 to 4 ran in both runs, with the same sizes and the same picture in
cycles, and most cells that came out worse ran again, three to fifteen rounds
each. After that, the new pin costs this:

- Size. Upstream's filter choices make binaries 0.001 percent larger at
  level 3 and 0.003 percent at level 4. Level 2 adds 17 and 280 bytes to
  the code. Smallest adds 0.02 and 0.03 percent to the tree, and packs the
  binaries 3 percent smaller and the code 0.2 to 0.5 percent. Level 5 packs
  nothing larger.
- Level 5 takes 3 percent fewer to 1 percent more cycles on one thread, which
  is the control's noise. On eight threads it takes 10 to 32 percent fewer
  cycles and 27 to 64 percent less memory, but on the code without solid the
  same cycles and 11 MiB more memory. On one thread it takes 4 MiB more
  memory on the code, and 5 to 8 MiB more on the solid cells.
- Smallest on eight threads takes 9 to 13 percent more cycles on the code.
  Without solid that is 9 percent more wall time; solid, it is 27 percent
  less.
- Peak memory. On eight threads level 2 takes 7 to 34 MiB more on four of
  six cells, level 1 takes 13 MiB more on the binaries and level 4 takes
  7 to 10 MiB more on the code. On one thread level 3 takes 30 MiB more on
  the solid tree and Smallest 20 MiB more on the binaries; the other cells
  at levels 1 to 4 take up to 6 MiB more.
- Level 1 on the code takes 15 to 39 percent more CPU time on eight
  threads, in every run, with 0 to 3 percent fewer cycles: its threads run
  at a lower clock. In both repeats the wall time was 3 percent lower.

Level 4 on the code with eight threads shows 24 percent more wall time in the
table, where the control took 11 percent more. Fifteen rounds on a quieter
machine gave 2 percent less wall time, 4 percent less CPU time and 1 percent
more cycles.

Testing and extracting the tree at every level, solid and not, on one
thread and eight, nine rounds each, took 3 percent fewer to 4 percent more
cycles than the old build, as the control did. The median of the 48 cells
is within half a percent of the old build in wall time, CPU time, cycles
and memory.

Level 5 could also look for matches of two and three bytes
(`short_matches: true`). Measured with two passes, that packed the binaries
3.4 percent and the code 0.5 percent smaller, and took 10 to 21 percent more
cycles.

UnRAR 7.23 tested and extracted what the new build wrote from the three
corpora at every level, solid and not, as RAR 5, and at levels 1, 3 and 5
as RAR 4. The extracted files are the same as the originals. Level 5 passed
again at the pinned commit, with archives written on one, three and eight
threads, and the archives of the three thread counts are the same.

For #629 the branch was rebuilt on the same base without ArcForge's level
values. "Keep rars's own ladder" (`1f4906a7`), the settings of "Bring the
rar-like levels 3 to 5 close to rar's time" (`b6cde733`) and "Search a
level 4 member in runs side by side in one job" (`aac32495`) are gone;
ArcForge's rows hold those values. The commits that named a level now add
a `Rar50Settings` knob or take explicit settings in their tests, and their
messages say so. On a corpus of 23 MB (word lists, a 7 MiB text, 12 MiB of
an arm64 executable, a 1 MiB random file and 55 small files), the rebuilt
branch's ladder wrote the same packed data as upstream `3cbd367c` at levels
1 to 5, RAR 5 and RAR 7, solid and not, on all cores and on three threads.
`afc` built against the rebuilt branch wrote the same archives,
byte for byte, as at `a595a5b0` at levels 1 to 5 and Smallest, solid and
not, on all 11 cores, on three threads and on one (`RAYON_NUM_THREADS`,
macOS arm64).

Equal bytes do not prove equal cost, so the two builds were also timed on
an idle Apple M5 Pro (18 cores, macOS 27.2.1), with a byte copy of the old
build as an A/A control: nine interleaved rounds in shuffled order on the
same corpus, every level and Smallest, solid and not. The medians of the
per-round ratios to the old build stayed within 1.6% for wall time, 1.4%
for CPU time and 1.0% for peak memory, where the control spread 1.0%,
1.0% and 1.4%. On one thread, the median peak memory of five runs at
levels 1, 3, 5 and Smallest, solid and not, differed by 240 KiB or less,
in both directions.

The rebase from `b709d091` onto `a7e26414` (release 0.13.3), and then onto
`3cbd367c`, retired two modifications and added one. Upstream merged
[Decode RAR5-compat files with RAR 5's tables](#decode-rar5-compat-files-with-rar-5s-tables)
as bitplane/rars#1116 and
[Parse quick-open records up to the padding in a test](#parse-quick-open-records-up-to-the-padding-in-a-test)
as bitplane/rars#1117. One of upstream's new tests failed on the branch's
Windows targets; see
[A reuse test that does not depend on the allocator](#a-reuse-test-that-does-not-depend-on-the-allocator).
Upstream's level 3 now gives up a tree descent early where matches stay
short (bitplane/rars#1110). The kept ladder turns that off again, so
[Keep rars's own ladder](#keep-rarss-own-ladder) writes what it wrote
before. The crate builds as `0.13.3+arcforge`, and the producer record of
every archive ArcForge writes names that version.

0.13.3 deprecates the per-family parse shorthands such as
`rar50::Archive::parse` in favor of `parse_with_options`
(bitplane/rars#1118) and renames `with_rar50_dictionary_size_limit` to
`with_max_rar50_dictionary_bytes` (6ecddc5f). ArcForge's code, tests and
evaluation harness call the new names; what they do is unchanged.

The other upstream commits between the two bases that reach what ArcForge
uses:

- RAR 5 decoding is faster. Symbols decode straight into the output while
  a whole symbol fits (bitplane/rars#1100), blocks decoded ahead replay
  through lanes without bounds checks (#1101), runs of 8-bit literals
  decode eight at a time (#1106), and the block decoder starts a worker per
  thread by default, where it started one fewer (#1104). Replayed blocks'
  tables are rebuilt in place rather than freed on another thread, so peak
  memory no longer swings from run to run with four or more workers (#1103).
- RAR 5's decoder buffers are reused from one member to the next (#1107),
  and so are the output buffers of members extracted in parallel, in every
  family (#1113).
- A solid member that reaches its declared size before a block that holds
  only new tables carries those tables to the next member. Before, the next
  member decoded with the old tables and failed with "codec input is
  truncated" (bitplane/rars#1102).
- The field arithmetic of RAR 2.9 to 4 `.rev` volumes runs on vector
  shuffles or GFNI (#1109, #1112), and that of RAR 5 recovery data on GFNI
  where the processor has it (#1111). ArcForge writes recovery records and
  volumes and repairs from them with this code.
- Large unencrypted stored members are read and checked in 1 MiB pieces on
  the thread pool (#1108), but only from a file rars opens by path or from
  memory. ArcForge opens archives through its own reader, for which rars
  keeps the serial copy.

The rest does not reach ArcForge: the `rars delete` command (#1115), test
spool files kept out of the working directory (#1105), the release's
fixture check (#1119), and `cmov` 0.5.4 in rars's own lockfiles (#1121).
No fixture ArcForge copies changed.

`afc` built at `50c83466` and at `86affa07` in ArcForge's release
profile was measured in Docker on Linux x86_64 (`rust:1.100-bookworm`), on a
Ryzen 7 8840HS (16 threads) and a Xeon E-2276G (6 CPUs): 10 rounds of runs
taken in turn, each started while other work on the host was below one CPU
(Ryzen) or one and a half (Xeon), with a byte copy of the old build as the
A/A control. The archives are the #403 bench tree written by RAR 7.23 at
`-m3` (RAR 5, solid and not), by rars as stored RAR 5 and as RAR 2.9 at
level 3, and RAR 5 at level 3 with a 10 percent recovery record. Medians of
per-round ratios to `50c83466` (wall time / peak RSS):

| | Ryzen | Xeon |
| --- | --- | --- |
| A/A control | 0.96–1.01 / 0.99–1.00 | 0.98–1.02 / 0.98–1.02 |
| Test RAR 5 | 0.85 / 0.98 | 0.79 / 0.99 |
| Extract RAR 5 | 0.90 / 1.00 | 0.83 / 0.99 |
| Test solid RAR 5 | 1.00 / 1.07 | 1.01 / 1.06 |
| Extract solid RAR 5 | 1.00 / 1.05 | 0.97 / 1.04 |
| Test and extract stored RAR 5 | 0.92–0.97 / 0.66–0.75 | 1.00–1.01 / 0.60–0.67 |
| Test and extract RAR 2.9 | 0.97–0.98 / 0.85–0.91 | 1.03 / 0.78–0.83 |
| Repair from the recovery record | 0.91 / 1.01 | 0.90 / 0.97 |
| Create RAR 5 with a recovery record | 0.95 / 1.00 | 0.95 / 1.00 |

Solid RAR 5 reads hold 8 to 10 MiB more at their peak, and RAR 2.9 reads
take 2.5 percent longer on the Xeon while they take 2 to 3 percent less on
the Ryzen. The owner accepted both for the faster RAR 5 reads and the fix of
bitplane/rars#1102. A probe built at each upstream merge from `b709d091` to
`a7e26414`, testing the solid archive, puts the memory in steps: 3.7 MiB
from #1103, about 1.5 MiB each from #1106 and #1107, less from the others.

Creating with the evaluation harness at levels 1 to 5, solid level 3 and the
kept ladder's level 5 took 0.99 to 1.05 of the old wall time, 0.99 to 1.04
of its CPU time and 0.98 to 1.03 of its peak memory on both hosts, against
0.98 to 1.05, 0.96 to 1.02 and 0.98 to 1.02 for the A/A control. Every
archive is the size it was and differs only in the producer record's
version digit and the two header CRCs it changes; with a recovery record,
also in the recovery data that covers them. Damaged archives repair to the
original bytes with either build, and UnRAR 7.23 tests every archive the
new build wrote.

The rebase from `98d1ed26` onto `b709d091` retired one modification and
cut another down. Upstream merged
[quick-open data under header encryption](#quick-open-data-under-header-encryption)
(#402) as bitplane/rars#1096, and its CLI accepts the two together since
442ea48a (bitplane/rars#1099). It merged the mechanisms of
[Faster RAR-like levels 3 to 5](#faster-rar-like-levels-3-to-5) as
bitplane/rars#1098, so the branch's commit now only sets the levels.
[Give headers the flags RAR gives them](#give-headers-the-flags-rar-gives-them)
now also defines its flag with the `recovery` feature alone: before, a
build with `recovery` and without `write` did not compile. ArcForge builds
rars with its default features, which include both. Eight new commits give
level 3 a lazy parse where it packs smaller or codes faster; see
[Lazy RAR-like level 3](#lazy-rar-like-level-3).

The rest of the 28 upstream commits between the two bases does not reach
what ArcForge uses:

- rars's own extraction to a directory carries the archive's Mark of the
  Web on Windows and its quarantine attribute on macOS
  (bitplane/rars#1080, #1083, #1084; `ExtractDirOptions::motw`). ArcForge
  places extracted files itself, from rars's member streams, so the marking
  does not apply to them.
- The RAR 1.3 and 1.5 writers share one level table, and RAR 1.5 packs
  smaller at level 1 (bitplane/rars#1087). ArcForge writes RAR 4 and RAR 5
  only.
- Refactors: the legacy writers' sampling and member copying
  (bitplane/rars#1088), one decrypting reader for RAR 1.5 to 4 and RAR 5
  (#1093, #1094), the read side's split handling and decode tail (#1095),
  and the lazy parse's candidate and look-ahead, now shared between RAR 2.9
  and RAR 5 (#1097).

No fixture ArcForge copies changed. The rars CLI built at `fda3ff61` and at
`c7674ee3` packed about 23 MB of ArcForge's sources and documents, random
data, a Mach-O program and 300 small files as RAR 5 and RAR 2.9 at levels 1
to 5, solid and not: every archive is the same byte for byte except RAR 5's
level 3, which is 0.35 percent smaller (0.51 percent solid), and UnRAR 7.23
tests each one the new build wrote. In the non-solid level 3 archive every
member packs to `c7674ee3`'s size but seven that take the lazy parse: 8 MiB
of source code, 1.7 percent smaller, and six files of 2 KiB or less, of
which three pack 1 to 3 bytes smaller and three 1 to 5 bytes larger.

The rebase from `24db4147` onto `98d1ed26` dropped no modification and met
no conflict. The 11 upstream commits in between fold and drop duplicated
tests, move the man page check from a CI step into a test of
`crates/rars-manpages`, run fewer CI jobs, take the umask off directory
modes in the npm package's Node extraction, and remember the last few
full-strength RAR 5 key derivations in test builds only (`#[cfg(test)]`,
with `Rar50Keys::compute` split out of `derive`). None of them changes the
library as ArcForge builds it, and no fixture ArcForge copies changed.

The move from `vendor/rars` at `52490c6c` to the fork dropped no
modification: the 46 upstream commits since then change rars's own
extraction to a directory (Unix modes, directory modes less the umask, RAR 5
backslashes kept for other hosts, names marked with U+FFFE, link targets),
the `unrars` program, and the tests and CI. ArcForge uses none of those
paths: errors, limits, cancellation, passwords, the volume APIs, rewriting
and the packed-data copy are as they were. Two upstream tests assumed
upstream's behavior where a modification changes it on purpose and were
adapted in that modification's commit, and upstream's integration tests now
build as one binary, so each test file a modification adds is a module of
`tests/integration.rs`.

The move from 0.13.2 to `52490c6c` dropped three modifications upstream
merged or replaced and kept the rest. Upstream's own work in those 254
commits that changes what ArcForge sees:

- `rewrite_builder_copying` (bitplane/rars#1005 for RAR 5, #1013 for RAR 1.5
  to 4) copies the packed data of members a rewrite keeps in a non-solid
  archive. ArcForge's RAR save uses it since #448.
- afdc33e6 writes RAR 2.0 protect headers and RAR 2.9 to 4 recovery
  records and keeps them on rewrite, so ArcForge now edits such archives.
- The volume feed checks each volume's number as it hands it out (5ff08930),
  and the generic entry points check a whole set before decoding, which
  covers most of #441.
- `ArchiveReadOptions::with_salvage` reads past damage and delivers what
  decodes before it.
- bc9c9009 made the rar-like levels the only ladder and the default; see
  [Keep rars's own ladder](#keep-rarss-own-ladder).

## Publishing as arcforge-rars

crates.io refuses a Git dependency, so `arcforge-core` can be published
only once the fork's library is on crates.io too. The owner decided on
2026-12-18 to publish it as `arcforge-rars` (#878), with its Apache-2.0
license and upstream's credits kept; the code of ArcForge and of the fork
keeps the crate name `rars`. The order and the commands for ArcForge's own
crates are in [development](../development.md#publishing-on-cratesio).

The rename is one commit, and a sync leaves it the last of the branch. It was first
`62dd0719`, on top of `3dc760ca`, published as `0.13.3+arcforge`; the head
before it, `a6dc30a8`, stays reachable through the branch
`arcforge-a7e26414-b`. After the sync onto `eec9cbe1` it is `8aa7c93b`,
with the version `0.13.6+arcforge`. The subsequent version bump tracks
the new writer. The next sync puts the rename last again. To prepare the
rename in a clone of the fork, follow these steps.

1. In `crates/rars/Cargo.toml`, set `name = "arcforge-rars"`, a
   description that names upstream (`"ArcForge's build of rars
   (bitplane/rars): read, extract, write and repair RAR archives"`),
   `repository = "https://github.com/stokaro/rars"`,
   `documentation = "https://docs.rs/arcforge-rars"` and
   `readme = "../../ARCFORGE.md"` in place of the workspace values, and add

   ```toml
   [lib]
   name = "rars"
   ```

   The version stays upstream's with `+arcforge`, and the license,
   `COPYING`, the homepage, the keywords and the categories stay
   upstream's. Upstream's manifest names no authors, so none is added.
2. In the root `Cargo.toml`, `rars = { package = "arcforge-rars", version =
   "0.13.7", path = "crates/rars" }`; in `crates/rars-benches/Cargo.toml`,
   `rars = { package = "arcforge-rars", path = "../rars", default-features =
   false }`; in `crates/rars-python/Cargo.toml` and
   `crates/rars-wasm/Cargo.toml`, `package = "arcforge-rars"` in the
   `rars_rs` dependency. Keep `package.metadata.arcforge.upstream-version`
   in `crates/rars/Cargo.toml` at the upstream base release, currently
   `0.13.6`. This lets `cargo xtask forks` recognize the next upstream
   patch even when its number matches the fork's current version.
3. Check: on 2026-12-19 `cargo test -p arcforge-rars` passed 3627 tests
   and `cargo package -p arcforge-rars` packaged and verified 645 files,
   13.3 MiB (5.2 MiB compressed). `cargo publish --locked -p
   arcforge-rars` from that commit published `0.13.3+arcforge` on
   2026-12-19.
4. Cargo selects a package by its name, so every `-p rars` in the fork's
   workflows, nextest filters, feature-check, release and reference
   scripts, the `fast-test` profile and the manifests of
   `scripts/reader-consumer` and `fuzz` says `arcforge-rars`. `62dd0719`
   lacked this, and its workflows failed on `-p rars`.

The producer record ArcForge writes into each archive is
`rars/` and the crate version, so the rename does not change it. A later
fork change published before upstream's next release needs a new version
number (crates.io treats two versions that differ only after `+` as one),
and `RARS_VERSION` in `crates/core/src/archive/rar/mod.rs` follows it.

ArcForge then pins the rename commit under the published name, in the
root `Cargo.toml` and in `research/rars-eval/Cargo.toml`:

```toml
rars = { package = "arcforge-rars", git = "https://github.com/stokaro/rars", rev = "<rename commit>" }
```

`cargo fetch` and `cargo update -p arcforge-rars` in `research/rars-eval`
record it, and `cargo xtask rars-pin` accepts the lockfile entry under
either name. The RAR provider's record in
`crates/core/src/archive/support/records.rs` names its crate as
`Cargo.lock` does, `arcforge-rars`, or `verify-release` reports a version
drift. Both manifests require `=0.13.7` for the pinned Git source.
The published `0.13.6+arcforge` came from `d3391c91` on 2026-12-25.
It lacks the writer's name index in `9ef82ba2`. The new pin bumps the
package to `0.13.7+arcforge` and refreshes the fixtures that contain
its producer record. Publish that package from the pinned commit before
publishing the next dependent crate.

## Modifications

In the Files and Tests lines, paths are in `crates/rars` of the branch
unless they name another directory.

Since #629 ArcForge decides its RAR 5 levels itself, in
`crates/core/src/archive/rar/levels.rs` (see
[Settings for each RAR 5 level](#settings-for-each-rar-5-level)). The
sections on levels below keep the measurements behind each row, but the
branch no longer holds the values: their commits now add the mechanisms as
`Rar50Settings` knobs that no level of rars's ladder turns on, and their
tests take explicit settings. Their Files and Tests lines name what the
commits held up to `a595a5b0` (tag `arcforge-a595a5b0`), where
`tests/builder_tuning.rs` and `tuning_tests` compared the rar-like ladder's
archives; ArcForge's `levels_tests` pins those archives now.

### Look up names when adding members

In [`531cd522`](https://github.com/stokaro/rars/commit/531cd522) (#1152),
the writer counts how many queued names have each hash. A new hash skips
the scan of earlier members. A matching hash still requires an exact byte
comparison. The index follows insertions, renames, removals and repeated
names. It never determines the order of the archive.

- File in the fork is `crates/rars/src/builder.rs`.
- Tests include `names_are_free_again_after_a_removal_or_a_rename` and
  `rejects_a_duplicate_name`.

### Folder order in new archives

ArcForge writes a folder after all of its children (#1150). This lets RAR
and UnRAR create the files before applying a read-only mode to the folder.
The writer and its verification step use the same order. Only folders move.
The order of files and the names of siblings such as `days` and `days-off`
are independent. Saving edits to an existing RAR still supports renames,
deletions and comments. It cannot add folders.

On macOS ARM64, ArcForge, RAR and UnRAR 7.23 restored the bytes, mode
0555 and modification time of a nested folder with one file. The cases
were RAR 4 and 5, each ordinary, solid and split into three volumes,
plus RAR 5 with a recovery record. With the earlier order UnRAR stopped
with exit code 9 when it tried to create the file.

Other readers have limits. On this Mac, `bsdtar -xpf` restored the mode
and time for the five single-file archives. Given only the first RAR 5
volume, it returned success with incomplete file contents, even for a
volume set made with RAR 7.23. The installed 7-Zip 26.06 listed the mode
as 0555 but created the folder with 0755 and could not decode compressed
RAR 5 data. The same results occurred with RAR 7.23 as the writer.

### Producer record names ArcForge

Every archive rars writes carries a small `RARS` service record naming its
producer, `rars/<version>`. The branch's version is `0.13.7+arcforge`, so
ArcForge's archives say `rars/0.13.7+arcforge`. The record keeps rars's
format, so stock rars still recognizes it and can edit those archives. Its
skip-if-unknown flag now uses the named constant (`src/rar50/producer.rs`).

- Files: `crates/rars/Cargo.toml` and the lockfiles (the version),
  `src/rar50/producer.rs` (the named constant), the golden files and three
  tests below.
- Tests: the existing `producer_marker*` tests, which build the expected
  record from the package version. The record is 9 bytes longer in every
  format, so the golden archives in `tests/fixtures/golden` were regenerated
  with `RARS_BLESS_GOLDEN=1`, and three tests that depend on volume sizes in
  bytes were adjusted: `tests/extraction_links.rs` (141 to 150, the same
  split), `tests/legacy_compressed_volumes.rs` (the last volume, 1610 to
  1637), and the partial volume set fixture of `crates/rars-cli/tests/cli.rs`,
  which now ends with a file larger than a volume: with 9 more bytes in each
  of ten RAR 2.9 volumes, its last volume held only whole members.
- Issue: #401.
- Fork commit: [`91b90cbc`](https://github.com/stokaro/rars/commit/91b90cbcf7bb8382da893507875aa3a9572a3066), "producer: Name ArcForge's build in the producer record".
- Upstream: ArcForge only; the version suffix is ArcForge's own.

### Faster RAR-like levels 3 to 5

Since the sync onto `eec9cbe1` upstream's own shared tree and first prices
do most of what this section describes. Of the branch's mechanisms two are
left: the rule for a descent without a match, and
[the pricing against a quick parse](#price-level-5s-one-pass-from-a-quick-parse).
The text below is the record up to `62dd0719`.

The `RarLike` levels 3 to 5 took 1.3 to 2.2 times RAR 7.23's wall and CPU
time on the benchmark set. Most of that time went into the optimal parse:
the binary-tree search, mostly at positions of text whose matches stay
short; pricing every position two or three times; and, on several threads,
seeding each job's tree from the dictionary before it, which costs about as
much as parsing the run. Three mechanisms bring the levels close to RAR's
time at about the same sizes. ArcForge wrote them on the branch, and
upstream merged them as bitplane/rars#1098 (36671266, ceb5dfc1 and
d3cb550d), so the branch's commit now holds only the settings:

- The tree search can give up early (`EncodeOptions::tree_impatience`, the
  `Cut` of `TreeMatchFinder`). At 1, a node that does not lengthen the longest
  match while it is shorter than six bytes counts as four of the descent's
  budget; at 2, a hash collision also ends the descent. On the benchmark set,
  leaving out what the rest of such a descent would find costs little in size.
  The rule depends only on the nodes a descent has visited, so a tree seeded
  for a run still holds what the parse before it built, and the output is the
  same at any thread count. The default, 0, is the old search, and the `Rars`
  levels keep it.
- The branch's `RarLike` settings: level 3 searches 8 candidates at
  impatience 2, level 4 12 candidates and level 5 12 with a nice length of
  128, both at impatience 1. Levels 3 and 4 price once and level 5 twice,
  with flat prices on the first pass. Level 3 still judges filters from
  byte statistics. Levels 4 and 5 search more than 8 candidates, so they
  run sample encodes again; on the benchmark set that packs 0.13 percent
  smaller for about 4 percent more time. Since `fda3ff61` level 3 parses
  lazily where that packs smaller or codes faster, and keeps these
  settings elsewhere; see [Lazy RAR-like level 3](#lazy-rar-like-level-3).
- Pricing once takes upstream's single-pass parse, which no upstream level
  uses. Under a memory ceiling (`WriterResources`) it grew its token buffer
  with `grow_in_place`, which counts only the new storage and is meant for
  budgets without a ceiling; debug builds stopped on its assertion. It now
  grows with `grow_exact`, which counts the old and new storage while both
  may be alive, as the rest of the bounded parse does. The output is the
  same.
- A solid archive joins runs into one job while every thread still has a
  job, the windows fit the budget, and the chain still takes at least two
  waves (`solid_runs_per_job`), as independent members already joined runs.
  A job of several runs seeds once and parses straight on. The two waves
  keep the first members reaching the output before the last are read. Each
  run still starts its own filter segment, and a run joins a job only where
  it starts on the job's grid of noise cells, so the archive is the same as
  with one run a job.
- Level 5 codes a member longer than 4 MiB, which it codes in runs, in as
  few jobs as the memory budget allows when it has three threads or more,
  and the threads share each job's tree search, stretch by stretch, instead
  of each job seeding its own tree from the dictionary. Each stretch sets
  aside the tree links it overwrites, so its descents find exactly what
  descents in order would, and the archive is byte-identical at any thread
  count. The descents of a stretch are split into two shares a thread,
  which the threads take as they finish, so one thread held up by other
  work does not hold up the stretch. On #403's bench this took 0.71 to 0.98
  of the previous wall time and 0.83 to 0.95 of its CPU time on three to
  six threads, on aarch64 and on x86_64, and the same time on one and two
  (`EncodeOptions::side_by_side_runs`,
  `TreeMatchFinder::matches_side_by_side`). Fewer than three threads, or a
  budget without room for the up to 19 MiB the search holds ahead, keep a
  job a run. This is the branch's own commit; see the branch's
  `ARCFORGE.md` for the table by corpus and thread count. Level 4 searches
  the same way since #605; see
  [Levels 2 and 4 on many threads](#levels-2-and-4-on-many-threads).
- A member coded in runs whose jobs do not fit the room left in a wave
  waits for the next wave where opening it now would leave the group's
  last job alone in the last wave, and that job holds at least half a
  whole job. A wave lasts as long as its longest job, and a parse that
  prices each block once leaves the other threads idle beside a lone job.
  This applies to level 3, and to levels 4 and 5 on two threads; from
  three threads on they search such a member side by side. On #403's
  bench level 4 codes the tree in 0.96 of the time on two threads (and
  coded it in 0.89 on five before it searched side by side); elsewhere it
  does not fire. Where it fires, peak memory moves with the jobs that
  share a wave: 16% more for level 4 on the tree on two threads.
- Before a stretch is searched side by side, level 5 copies the tree links
  the stretch overwrites as up to two runs instead of slot by slot. The
  search finds the same matches.
- Level 5 prices each block once, against the tables of a quick parse of
  the block's own collected matches, instead of twice, the first time at
  flat prices (`EncodeOptions::seeded_pricing`). It spends part of the
  time saved searching 14 candidates instead of 12. A descent with no
  match yet counts a node that does not lengthen it as a third of the
  budget where that is more than four, so it still gives up after three
  such nodes. Level 5 packs #403's word text 3.0 percent smaller, its tree
  0.5, its many small files 0.4, its source code and binaries 0.1, and its
  x86 code 0.01 percent smaller. Levels 3 and 4 write the bytes they wrote.
- A 256 Ki-position stretch for the side-by-side search, twice the
  current 128 Ki, took 0.93 to 0.98 of level 5's wall time on the word
  text, 0.93 to 1.00 on the source code and 0.94 to 0.98 on the tree, on
  three to six threads, and about the same on the binaries and small
  files. It was declined for its memory: it holds 37.5 MiB a job ahead
  instead of 19.3 MiB, and raised peak memory by up to 15 percent over
  the head and 23 percent over `56a1b6c3` (level 5 on five threads, source
  code and word text). The commit stays on the fork's
  `perf/rar-like-5-stretch-403` branch
  ([`a4f397a3`](https://github.com/stokaro/rars/commit/a4f397a3d39cc3ce83a36c7d4455180a7821dac3)).

Upstream's rar-like ladder, which the branch starts from, searches 8,
32 and 128 candidates at levels 3 to 5, with 2, 2 and 5 passes and no
early give-up. These settings stay on top of it because they are
measurably faster at the same sizes; see
[Upstream's levels and these](#upstreams-levels-and-these) below.

In #403's runs against RAR 7.23 on Linux, each level landed within 0.5
percent of RAR's size and took 0.73 to 1.17 times its wall time and 0.90 to
1.17 times its CPU time, except non-solid level 3, which used 1.25 to 1.36
times RAR's CPU time over four runs, short of #403's target of 1.2; see the
[evaluation](../verification/rars-evaluation.md#benchmarks). Those runs
predate the lazy level 3; levels 4 and 5 write the same bytes since. At
`927def83`, the [final comparison](../verification/rars-evaluation.md#final-comparison-with-rar-723)
has every level within 1.2 times RAR 7.23's wall time on 6 and 16 threads,
and non-solid level 3 at 0.81 to 0.82 times its CPU time, 1.35 percent
smaller (#603). Levels 2 and 4 took 1.77 and 1.33 times RAR's CPU time on
16 threads there; at `50c83466` they take 0.96 and 0.88 times it and write
the same bytes (#605, see
[Levels 2 and 4 on many threads](#levels-2-and-4-on-many-threads)).

Against the previous pin, `56a1b6c3`, level 5 takes 0.69 to 0.97 of its
wall time and 0.70 to 0.96 of its CPU time on every corpus at 1 to 6
threads, on six pinned CPUs, and on x86 code at 1 and 2 threads. Its
archives are 0.01 to 3.0 percent smaller. Levels 3 and 4 write `56a1b6c3`'s
bytes and take its time: their cells fall within the ±1 percent that the
same two builds vary by from one session to the next. Peak memory stays
within 0.89 to 1.05 of `56a1b6c3`'s, except level 4 on the tree on two
threads (1.16), level 5 on the binaries on two threads (1.09) and on the
word text on five (1.11); the owner accepted these. Linux aarch64 (Docker,
18 CPUs), 5 rounds taken in turn, with a byte copy of `56a1b6c3`'s build as
the A/A control; see the branch's `ARCFORGE.md` for the tables. The
archives are the same on 1 to 6 and 12 threads, and UnRAR 7.23 tests each
(Linux x86_64).

The floor was judged on builds made with ArcForge's release profile
(`lto = "thin"`, `codegen-units = 1`), which is what ArcForge ships. In
rars's own release profile (16 codegen units, no LTO) a change anywhere in
the crate moves how the encoder's hot functions are split and inlined, and
with it the time of levels 3 and 4 by about ±1 to 2 percent: the wave
rule changes only `compress.rs`, yet it moved `OptimalCollector::collect`
from 4,472 to 5,788 bytes and `PackedMatchFinder::collect_block` from
1,456 to 1,820. A byte copy of a build cannot show this, so compare a
benchmark made with that profile only with another made the same way.
`research/rars-eval` builds with that profile and line tables, so its
`bench` figures belong to the same caveat.

- Files: `src/rar50/write/filter_policy.rs` (the settings),
  `src/rar50/write/plan.rs` and `src/rar50/write/mod.rs` (the job and
  dictionary sizes of the settings), `tests/builder_tuning.rs`. The side-by-side
  search of level 5: `src/codec/match_finder.rs`,
  `src/codec/rar50/encoder.rs`, `src/rar50/write/compress.rs` and
  `src/rar50/write/plan.rs`.
- Tests: the settings in `tuning_tests` of
  `src/rar50/write/filter_policy.rs`;
  `the_rar_like_levels_write_what_they_wrote_before_the_move_to_upstream`
  in `tests/builder_tuning.rs`, which compares sizes and BLAKE2s of levels
  4 and 5 with the copy at `b05f4eb`. Upstream's tests that pinned its own
  level 3 to 5 settings now pin these, and four that pinned level 5's
  16 MiB window expect 8 MiB. The tests of the mechanisms are upstream's
  since bitplane/rars#1098: the impatient descent and seeded trees in
  `src/codec/match_finder.rs`, joined solid runs on 1, 2, 3 and 8 threads
  in `src/rar50/write/compress.rs`, and `tests/encoder_memory_regression.rs`
  for the token growth under a memory ceiling. The side-by-side search:
  `side_by_side_descents_find_what_descents_in_order_find` in
  `src/codec/match_finder.rs`,
  `runs_are_searched_side_by_side_given_threads_and_room` and
  `level_five_searches_a_member_in_runs_side_by_side_alike_on_any_thread_count`.
  `a_member_waits_where_opening_it_would_leave_its_last_job_alone`
  in `src/rar50/write/compress.rs`;
  `a_descent_without_a_match_gives_up_after_three_nodes_at_any_budget` and
  `side_by_side_descents_find_what_descents_in_order_find`, which now also
  searches stretches whose slots wrap, in `src/codec/match_finder.rs`;
  `a_seeded_pricing_pass_packs_smaller_than_a_flat_one` in
  `src/codec/rar50/tests.rs`; level 5's settings in `tuning_tests`; and
  `tests/builder_tuning.rs`'s level 5 sizes, 1.9 percent smaller.
- Issue: #403.
- Fork commits: the settings were `b6cde733`, "write: Bring the rar-like
  levels 3 to 5 close to rar's time", until `a595a5b0`, and are ArcForge's
  `NORMAL`, `GOOD` and `BEST` rows since #629; what is left of the mechanisms
  is [`39a1ef72`](https://github.com/stokaro/rars/commit/39a1ef72189b23a415bf979cfbfcb0ebf70467bc), "match_finder: Give up after three nodes without a match at any budget".
- Upstream: merged upstream as bitplane/rars#1098 (36671266, the impatient
  tree descent; ceb5dfc1, joined solid runs; d3cb550d, the single-pass
  parse's token growth). The side-by-side search, the wave rule and the copy
  of a stretch's links are
  [retired](#search-a-member-in-runs-side-by-side). The rule for a descent
  without a match is not offered; it changes no byte of rars's ladder, whose
  impatient level searches eight candidates.

#### Upstream's levels and these

The benchmark set of the
[evaluation](../verification/rars-evaluation.md#benchmarks) (71.2 MB) packed as
RAR 5 by upstream at `52490c6c` and by ArcForge's build (then the copy in
`vendor/rars`, with the same code as the branch), with each one's default
tuning, on the Apple M3 Pro of the evaluation, shared with other work (load
average 13 to 17 on 11 cores), on 4 December 2026. Medians of three runs; CPU
is user plus system time. RAR 6.24 for macOS, from the evaluation's benchmark
run the same hour, for comparison.

| Level | Upstream | ArcForge | RAR 6.24 |
| --- | --- | --- | --- |
| 3 | 5.02 s, 28.9 s CPU, 36,828,087 B | 1.64 s, 11.6 s CPU, 37,672,544 B | 1.28 s, 6.5 s CPU, 37,534,170 B |
| 4 | 9.75 s, 64.2 s CPU, 35,614,135 B | 2.81 s, 20.3 s CPU, 36,877,655 B | 1.58 s, 8.9 s CPU, 37,223,116 B |
| 5 | 13.5 s, 98.4 s CPU, 35,439,034 B | 3.72 s, 25.5 s CPU, 36,669,307 B | 1.82 s, 11.4 s CPU, 37,119,827 B |
| 3 solid | 5.85 s, 32.6 s CPU, 36,251,441 B | 2.11 s, 12.3 s CPU, 37,081,934 B | 1.28 s, 7.6 s CPU, 36,931,613 B |

Upstream's levels pack 2 to 5 percent smaller than RAR 6.24 and take 4.3
to 8.6 times its CPU time; at levels 4 and 5 they come close to the old
ladder in size and time. ArcForge's levels stay within 1.2 percent of RAR's
size and take 2.5 to 3.9 times less CPU time than upstream's. On this loaded
machine they took 1.3 to 2.0 times RAR 6.24's wall time and 1.6 to 2.3
times its CPU time, more than against RAR 7.23 on the quiet Linux machine
of #403. Staying close to RAR's time is what the RAR-like levels are for, so
the branch keeps these settings; Smallest offers the slow, small end. The
level 3 rows predate the lazy level 3 below.

### Lazy RAR-like level 3

Level 3's shortest-path parse searched a binary tree at every position. On
#403's corpora it took 2.6 times RAR 7.23's CPU time on word text and 1.8
times on source code, and packed word text 8.6 percent larger; on source
code a profile put 77 percent of the time in the tree search and 19 percent
in the path search, so a cheaper tree would not have been enough.

Level 3 now parses lazily where that packs smaller or codes faster, and
there searches only where it is about to code. Beside the four-byte hash
chains, which text crowds with common words and indentation, the lazy
finder keeps chains keyed on twelve bytes. A search tries the repeated
distances, walks 8 short candidates and, where one of those shares four
bytes, up to 8 long ones. The parse prices literals and matches in bits
from the tokens its block has chosen so far, starting from the block's byte
counts, takes a match that costs less than its bytes as literals, and
defers it when the match one position on saves more than the literal in
between costs. Blocks whose literals average seven bits or more, such as
machine code, skip the long chains. Only the chains carry from one block to
the next, so a member codes the same whole or in runs and on any thread
count.

The lazy parse is not the better one everywhere. Coded alone, whole members
of text from a few kilobytes to a few megabytes pack larger than by the
shortest path: the #403 word text by 1.3 to 3.6 percent from 4 to 64 KiB,
source code by up to 0.8 percent. On machine code past 128 KiB it is the
slower parse, and past 4 MiB, where each lazy run seeds its finder from the
dictionary before it, executables took up to 1.8 times as long. So level 3
chooses a parse for each member before it codes it:

- Lazily: members of 2 KiB and less, machine code up to 128 KiB, text
  longer than 4 MiB, and in a solid archive every member up to 4 MiB and
  text past it.
- By `c7674ee3`'s shortest path, with the settings it had (8 tree nodes, a
  nice length of 32, one pass, impatience 2 and a lookahead of two
  positions): text from 2 KiB to 4 MiB and machine code past 128 KiB, and
  in a solid archive machine code past 4 MiB, in jobs of their own seeded
  from the history before them. These members pack to `c7674ee3`'s bytes.

The codec decides for a whole member from its order-0 entropy: under six
bits a byte reads as text. The writer decides for a longer member from four
samples of it, which do not read as text when one byte in a hundred or more
is a control byte other than a tab, a line or page break or an escape. Both
decide before anything is coded, so every path and thread count codes a
member alike.

The other commits of the change size the long chains' heads by the
dictionary, one per eight bytes of it from 2^10 to 2^18, since a fixed
megabyte of heads made 4,000 members of 300 bytes take about four times as
long; let a short block price from its own choices after a token for every
32 of its bytes rather than after 256 tokens, so members of a few hundred
bytes no longer parse on the priors alone; code one literal before a match
deferred two bytes ahead, which the lazy level 3 never reaches since it
looks one byte ahead; and correct a comment on the rate weight.

On the #403 bench, on 6 CPUs of a shared host with each run started at a
load of 5 to 8: medians of 5 runs taken in turn against `c7674ee3` (10 for
the binaries), wall seconds / CPU seconds / bytes. RAR 7.23's figures come
from earlier runs on the same machine at a load of 5 to 6.5. `s3` is solid
level 3. The tree is the bench's `bin`, `many` and `text` folders, the
evaluation's benchmark set; text is its 32 MiB of word text, many its 1,000
files of 4 KiB, code 32 MiB of Rust and Markdown, and the binaries eight
executables and shared libraries of 4.5 to 36 MiB (cargo, rustdoc, libaom,
libasan, libcrypto, libpython, librsvg and libx265).

| Corpus | `c7674ee3` | `fda3ff61` | RAR 7.23 |
| --- | --- | --- | --- |
| text m3 | 1.74 / 8.30 / 6,397,840 | 1.09 / 3.80 / 5,744,158 | 0.90 / 3.29 / 5,893,096 |
| text s3 | 2.67 / 10.53 / 6,397,840 | 1.07 / 3.71 / 5,744,158 | 0.95 / 3.34 / 5,893,096 |
| code m3 | 1.36 / 5.83 / 3,802,697 | 1.14 / 3.69 / 3,787,881 | 1.15 / 3.71 / 3,514,792 |
| code s3 | 1.92 / 7.20 / 3,802,697 | 1.17 / 3.63 / 3,787,881 | 1.18 / 3.68 / 3,514,792 |
| tree m3 | 3.34 / 13.23 / 37,678,648 | 2.29 / 8.48 / 37,024,966 | 3.10 / 10.31 / 37,524,082 |
| tree s3 | 4.05 / 14.09 / 37,088,038 | 2.44 / 7.90 / 36,408,979 | 3.40 / 12.53 / 36,922,628 |
| many m3 | 0.45 / 1.20 / 1,062,473 | 0.50 / 1.25 / 1,062,473 | 0.25 / 0.45 / 1,071,649 |
| many s3 | 0.51 / 0.74 / 467,778 | 0.28 / 0.27 / 446,335 | 0.27 / 0.52 / 438,067 |
| binaries m3 | 5.40 / 19.70 / 30,793,217 | 5.24 / 19.41 / 30,793,217 | 3.54 / 12.32 / 28,459,593 |
| binaries s3 | 4.76 / 19.66 / 30,789,018 | 6.07 / 20.74 / 30,789,018 | 4.44 / 16.48 / 28,222,872 |

On text, source code, the tree and solid small files, level 3 is 1.2 to 2.5
times as fast as at `c7674ee3` in wall time and packs 0.4 to 10 percent
smaller. The binaries, and the many folder at m3, are `c7674ee3`'s archives
byte for byte, coded by the same jobs, so their times differ only by the
noise of the shared host: the binaries took 3.9 to 14.7 s a run either way,
and the medians of the per-round ratios to `c7674ee3` are 0.98 and 0.99 for
wall time and 1.00 and 0.98 for CPU time, m3 and s3. On an otherwise busy
Mac at six threads the eight binaries took 2.45 s against 2.56 s for the
commit before the lazy parse, which writes `c7674ee3`'s bytes, and 2.11
against 2.10 s solid. The many folder's members, coded in memory on one
thread, took 2 percent longer than before in rars's release profile and 1
percent less in ArcForge's (thin LTO, one codegen unit), on the same bytes.

Members of one size from 300 bytes to 4 MiB, cut from the word text, the
code and the bench's x86 binary and archived together, pack as small as at
`c7674ee3` or smaller in total at every size; a single member of 2 KiB or
less can still come out a few bytes larger, as the comparison under
[Syncing with upstream](#syncing-with-upstream) found. Those that take the lazy parse, of 2 KiB and less and
machine code from 3 to 128 KiB, pack 0.02 to 1.0 percent smaller in 0.39 to
0.92 times the time; at the other sizes the bytes are `c7674ee3`'s and the
time is within the noise. 4,000 members of 300 bytes of the word text,
coded in memory on one thread, took 0.40 s and 714,711 bytes before and
0.26 s and 711,802 bytes now. The archives are the same on 1, 2, 3 and 6
threads, and UnRAR 7.23 tests each. At levels 4 and 5 seven pairs of runs
taken in turn put the branch within the noise of `c7674ee3`, on the same
bytes.

#403 stays open. At level 3 source code packs 7.8 percent and the binaries
8.2 and 9.1 percent larger than RAR's `-m3`, and the binaries and the many
folder at m3 take 1.4 to 2.0 times RAR's wall time, as they did at
`c7674ee3`. On
source code levels 4 and 5 take 2.5 and 3.0 times RAR's CPU time.

- Files: `src/codec/rar50/long_chains.rs` (new: the twelve-byte chains and
  the lazy parse over them), `src/codec/rar50/encoder.rs`
  (`EncodeOptions::long_chains`, the choice for a whole member and the
  shortest path's settings), `src/codec/rar50.rs`,
  `src/codec/match_finder.rs` (`MatchFinder<12>` and its heads),
  `src/codec/byte_stats.rs` (what reads as text),
  `src/rar50/write/filter_policy.rs` (level 3's parses),
  `src/rar50/write/plan.rs` and `src/rar50/write/compress.rs` (the choice
  for a longer member from its samples, and solid chains' jobs by kind),
  `src/codec/rar50/long_chains_tests.rs` (new), `tests/builder_tuning.rs`,
  and `python/tests/test_writer_memory.py`, whose budget too small for one
  job is now 4 MiB at level 3 rather than 16 MiB, since the lazy parse needs
  far less than the shortest path.
- Tests: `src/codec/rar50/long_chains_tests.rs`: the twelve-byte chains
  hold only strings that long, the prices follow the format, the long
  chains reach a match the short ones bury, the parse replays to its input
  and members round-trip through the decoder, a member parses the same
  whole or from history, near-uniform blocks walk no long chains, progress
  and cancellation, a small dictionary fills few heads and finders with
  different windows parse alike on each side of a head-size step, a
  deferred literal is coded alone, short members pack no larger than the
  shortest path did, whole members take the shortest path from 2 KiB to 4
  MiB, and a member with history keeps the lazy parse.
  `level_three_keeps_its_shortest_path_as_it_was` in
  `src/rar50/write/filter_policy.rs` compares the options with
  `c7674ee3`'s level 3 at three dictionary sizes. In
  `src/rar50/write/compress.rs` and `src/rar50/write/plan.rs`, a member
  reads as text from its samples, each member's parse and a solid chain's
  binaries come out alike on any thread count, and the planner charges a
  member for both parses and plans a chosen one by shortest path. The non-solid
  level 3 rows of
  `the_rar_like_levels_write_what_they_wrote_before_the_move_to_upstream`
  in `tests/builder_tuning.rs` are back to `c7674ee3`'s archive, whose
  members all take the shortest path; the solid rows keep the lazy parse.
  `default_planning_keeps_the_whole_member_threshold` takes level 4 for its
  tree-parse member.
- Issue: #403.
- Fork commits: [`93a8ffcd`](https://github.com/stokaro/rars/commit/93a8ffcdfed35b837e08573d147b4fb8cb3a2e3f), "rar50: Parse lazily over twelve-byte chains";
  [`6e5a78e0`](https://github.com/stokaro/rars/commit/6e5a78e0a887abd2c0c82869b15ab5c6ab547c94), "rar50: Code binaries and whole members by shortest path at level 3". Each holds what several commits held until `62dd0719`.
- Upstream: not offered yet.

### Observe the application's cancellation flag

ArcForge cancels work through its own token, a shared `AtomicBool`. rars
cancels through `ReadCancellation`, whose flag is private, so the provider
would need a thread that waits on ArcForge's token and forwards it.
`ReadCancellation::from_flag(Arc<AtomicBool>)` observes a flag the caller
already owns instead; storing `true` in it is the same as `cancel()`, and
`child()` still gives a token that one stream can cancel alone.

- Files: `src/read_control.rs`.
- Tests: `crates/core/src/archive/rar/tests.rs::cancellation_stops_a_stream`
  in ArcForge.
- Issue: #83.
- Fork commit: [`f0451d5e`](https://github.com/stokaro/rars/commit/f0451d5e931e89539bf684bf84ab480945bd7751), "read_control: Let a cancellation token observe the caller's flag".
- Upstream: not offered yet.

### Write into a file the caller publishes

`Builder::write_to_path` stages, renames and replaces the output itself.
ArcForge publishes new archives through its own stage, which it verifies and
then links to the chosen name without replacing anything, so it needs rars to
write into a file it already created. `Builder::write_to` takes any writer,
but then rars cannot seek back to fill in headers: stored members are read
twice and large legacy members go through a spool. `Builder::write_to_file`
takes an open file and writes exactly as `write_to_path` does, without the
staging and rename.

- Files: `src/builder.rs`.
- Tests: the RAR creation tests in ArcForge's
  `crates/core/src/archive/rar/tests.rs`, and official UnRAR 6.24 testing and
  extracting archives written in every level, format and solid mode.
- Issue: #83.
- Fork commit: [`c3ff2e75`](https://github.com/stokaro/rars/commit/c3ff2e75b7f2e2392ee40c104d88e25c8e53d02c), "builder: Write into a file the caller publishes".
- Upstream: not offered yet.

### List without reading the members between headers

rars walked the headers of a RAR 1.5 to 4 or RAR 5 archive through a reader
that filled a 16 KiB window whenever a read missed the last one. Where members
are small, several headers share a window and the walk takes few reads. Over
members of 16 KiB or more, every header cost a whole window of the member
data after it, which the walk then skipped: listing a non-solid archive of 64
members of 64 KiB read 1.0 MiB of its 4.0 MiB.

The reader now fills 256 bytes, enough for most headers, after a skip of
16 KiB or more, on its first read and after a step back. Each miss after a
shorter skip doubles the window, up to 16 KiB as before. A header past a
large member costs one read of 256 bytes; a longer header takes a second
read of 512. Extraction reads members through other readers and is
unchanged. The evaluation harness (`run --only adapter`) counts:

| Archive | Size | Listing read before | After | Last member read |
| --- | --- | --- | --- | --- |
| Non-solid, 64 members | 4.0 MiB | 1,048,600 B | 16,408 B | 65,536 B, unchanged |
| Solid, 64 members | 4.0 MiB | 1,048,600 B | 16,408 B | 4,195,200 B, unchanged |
| Non-solid, 512 members | 64 MiB | 8,388,632 B | 131,096 B | 131,072 B, unchanged |

The headers of the non-solid 4 MiB archive take 2,259 bytes. RAR 1.5, 2.0
and 2.9 archives of 64 stored members of 64 KiB read 1,048,584 bytes before
and 16,392 after. Archives of small members keep their windows: in RAR 5,
1,000 stored members of 1,500 bytes take 98 reads instead of 93, and read
about the same 1.5 MB as before, since their windows hold the data between
headers too.

RAR 1.3 archives, which rars writes as `ArchiveVersion::Rar14`, are not
changed. Their walk reads the headers alone already, but the signature scan
reads up to `SFX_SCAN_LIMIT` (8 MiB), since a RAR 1.5 or RAR 5 signature in
that range takes precedence over a RAR 1.3 one at the start. Stopping
earlier would change which archive opens.

- Files: `src/io_util.rs` (`ReadAhead`).
- Tests: `read_ahead_reads_little_past_headers_a_window_apart` in
  `src/io_util.rs`; `parsing_reads_headers_and_not_the_members_between_them`
  in `tests/reader_source.rs`, which failed before the change (RAR 1.5 read
  524,296 bytes for 32 headers).
- Issue: #406.
- Fork commit: [`4eda533d`](https://github.com/stokaro/rars/commit/4eda533db783ab6ae3447a0dbb9a6e2eee828623), "read: List archives without reading the members between headers".
- Upstream: not offered yet.

### Unicode names in RAR 2.9 to 4 archives

rars 0.13.2 wrote the name of a new RAR 2.9 to 4 member, or of a renamed one
that had no Unicode name, as its bytes alone, without the Unicode name field
(`FHD_UNICODE`) the format has. Readers
on Windows take such a name in the OEM code page, so 7-Zip and `tar.exe`
showed `Привет, мир.txt` as `╨ƒ╤Ç╨╕╨▓╨╡╤é, ╨╝╨╕╤Ç.txt`; see the
[evaluation](../verification/rars-evaluation.md#writing).

The builder now writes every UTF-8 name outside ASCII with the field, for
added and renamed members and in every part of a volume set. Names with
control characters and names that are not UTF-8 stay bytes alone, as
before.

- Legacy name: the UTF-8 bytes, as RAR for Unix writes it (checked with
  RAR 6.24 for Linux). A reader that ignores the field, such as bsdtar or
  UnRAR on macOS and Linux, still gets the right name; readers on Windows
  use the field.
- Field coding: RAR 3's, the reverse of the decoder rars already had. Copy
  runs are used only where the name's UTF-16 units equal the legacy bytes,
  so a run never depends on how the legacy name was chosen. The high byte is
  the nonzero one most units have, the first on a tie, or 1 if none. The
  fields match RAR 3.93 (two fixtures), WinRAR 4.20 (one fixture, given the
  same legacy name) and RAR 6.24 for Linux (Latin-1, Cyrillic and CJK names)
  byte for byte.
- Characters outside the BMP: written as UTF-16 surrogate pairs, as WinRAR
  writes them on Windows. rars, 7-Zip and libarchive read them back. UnRAR
  7.23 for Linux does not join the pair: it lists `😀 smile.txt` as
  `?? smile.txt` and cannot create the file (exit 9). RAR 6.24 for Linux
  writes U+1F600 as U+F600, which no reader can repair, so no coding serves
  every reader. The branch follows Windows, where the field matters.
- Editing: members copied from the source keep their name bytes and their
  field, or lack of one, unchanged. Only a renamed member gets a new name.
- RAR 1.3, 1.5 and 2.0 have no Unicode name field. The builder writes such
  names as given and reports them instead of refusing them:
  `Builder::non_ascii_legacy_names()` lists every name of an older format
  that is not ASCII, and every RAR 2.9 to 4 name outside ASCII that stays
  bytes alone. These formats exist for old readers, which read UTF-8 names
  correctly on the system that wrote them, so a refusal would block a
  working archive; a caller can show the list and let the user decide.
  ArcForge only reads RAR archives so far; a writer for these formats must
  show it.

- Files: `src/filename.rs` (`needs_legacy_unicode`, the encoder),
  `src/builder.rs` (`push`, `rename_by_id`, `non_ascii_legacy_names`,
  `keep_legacy_name_bytes_by_id`, and the volume-size check that refused
  Unicode names in volume output), `src/rewrite_plan.rs` (copied members
  without a field), `src/rar15_40/write/volumes.rs` (the field in volume
  parts), `src/rar15_40.rs` (a test), `tests/integration.rs` (the test
  module).
  Upstream's `Member::from_builder_entry` now sets the flag for volume
  parts itself, so that part of the change is gone.
- Tests: `tests/legacy_unicode_names.rs` (round trips of Cyrillic, CJK, Greek
  and U+1F600 names in RAR 2.9, 3 and 4 archives, fields compared with two
  RAR 3.93 fixtures, volume sets, renames, the list for the older formats,
  and an edit that keeps copied names); the encoder tests in
  `src/filename.rs` (WinRAR 4.20 and RAR 6.24 bytes, surrogates, the header
  length limit). One test in `src/rar15_40.rs` now builds its field by
  hand: it checks a field that does not depend on the legacy name, and the
  encoder's copy runs now do.
- Evaluation: the `names` section of `research/rars-eval` and a Windows step
  in `.github/workflows/rars-eval.yml` that requires 7-Zip and `tar.exe` to
  give back those names; see the
  [evaluation](../verification/rars-evaluation.md#writing).
- Issue: #410.
- Fork commit: [`e61b76a6`](https://github.com/stokaro/rars/commit/e61b76a6a108784b795e45baaaa51cd13336736b), "rar15_40: Write Unicode names in RAR 2.9-4.x archives".
- Upstream: not offered yet; upstream at `b709d091` still writes these
  names as bytes alone.

### Refuse a volume set out of order before decoding

rars 0.13.2 checked the volume numbers of a whole RAR 5 set in
`test_volumes_with_options`, `extract_volumes_to` and `volume_members`, but
not in `extract_volumes_with_links`, which `extract_volumes_to_dir` also
uses, nor in `rar50::extract_volumes_to` and
`rar50::extract_volumes_to_with_redirections`. Those decoded across a
missing, swapped or repeated volume, so a deleted volume showed as a
decoding error such as "codec input is truncated" or "stored split file has
mismatched packed and unpacked sizes", depending on the data.

Upstream now checks each volume's number as the volume feed hands it out,
and its generic entry points (`extract_volumes_to`,
`extract_volumes_with_links`, `extract_volumes_to_dir`,
`test_volumes_with_options`) check a whole set before they decode
anything. The typed `rar50::extract_volumes_to`,
`rar50::extract_volumes_to_with_redirections` and
`rar15_40::extract_volumes_to` still decode the members before a gap and
fail when the feed reaches it, so with a volume missing they open a member
first. The branch checks the set in those as well, before they start, with
upstream's `volume_order::check_set`, made generic over `PlacedVolume`. The
rules are upstream's: RAR 5 numbers each volume from the start of the set,
and RAR 1.5 to 4 counts on from the volume before when both record a
number. RAR 1.3 and 2.0 volumes, and RAR 3.00 ones, whose end blocks carry
no number, still have nothing to check.

A review found two more problems, both now fixed for every entry point:

- A RAR 5 first volume records no number, and the order check took it as
  following any volume. The branch counts it as volume 0, so the first volume
  given again later is out of order: `[part1, part1, part2]` is refused at
  the second volume rather than the third, and `[part1, part1]` no longer
  passes.
- Salvaging (`ArchiveReadOptions::with_salvage`), a member split across a
  missing volume is promised what decodes from the volumes before it, but
  the check before decoding refused the set before anything was opened.
  When salvaging, no entry point checks the set first; the feed reports the
  gap when it reaches it, to the member error handler or as the call's
  error.

- Files: `src/volume_order.rs` (`check_set`), `src/volume_extract.rs` (the
  RAR 5 first volume's number), `src/lib.rs` (no check first when
  salvaging), `src/rar50/extract.rs`, `src/rar15_40/extract.rs`,
  `tests/integration.rs` (the test module).
- Tests: `tests/volume_set_order.rs` copies `htb_multivol` and `solid_multivol`
  (RAR 5) and `rev_newstyle` (RAR 4.20) into a scratch directory, deletes the
  second volume, swaps the second and third, or adds a copy of the second, and
  checks that every whole-set entry point, generic and typed, returns the error
  `test_volumes_with_options` gives without opening a member.
  `a_rar5_first_volume_given_again_later_is_out_of_order` gives the first
  volume twice, and `salvaging_a_set_with_a_volume_missing_reads_up_to_the_gap`
  checks that a salvaging extraction opens the split member, delivers the bytes
  before the gap and reports it.
- Issue: #441.
- Fork commit: [`73b2a42f`](https://github.com/stokaro/rars/commit/73b2a42fef42dd4fd82a9e6cdf665493e81193fc), "volumes: Refuse a typed volume set out of order before decoding".
- Upstream: not offered yet. Upstream's feed and generic checks superseded
  the rest of the change the copy of 0.13.2 carried.

### Fit a named RAR 7 dictionary to the input

rars 0.13.2 fitted the dictionary it picked itself to the data, but used a
named one as given. With `Builder::new(Rar70).dictionary_size(4224 MiB)`
the evaluation's 13 KB `notes.txt` was written as a v70 member declaring
4224 MiB, which UnRAR 7.23 and RAR refused to test or extract without
`-md4224m`; RAR fits its `-md` size to the input (its manual: when the
files are at most half the dictionary) and wrote a v50 member with 128 KiB
for the same file (#405). UnRAR 6.24, which has no v70 decoder, reports
"Unknown method" for such an archive.

For the RAR 7 target a named dictionary is now the most the writer uses. It is
checked as before, then fitted to the smallest power-of-two multiple of 128 KiB
that holds the largest member, or the whole stream when the archive is solid,
without the level's cap, and never above the named size. A stored member
reaches nothing and gets 128 KiB, and a source of unknown length keeps the
named size. A size fitted below the named one is a power of two, and one of 4
GiB or less is written as a v50 member, as such sizes were before, so a
dictionary over 4 GiB is declared only for data larger than 4 GiB. A size
between two powers of two, such as 192 KiB, stands in a v70 member once the
data is larger than the one below it. The first version took a size equal to
the data as too small, so a review found data of exactly 4 GiB declaring 4224
MiB in a v70 member; it now gets 4 GiB in a v50 member. The RAR 5 target keeps
a named dictionary as given, as upstream's test pins.

A rewrite of a RAR 7 archive asks for the source's dictionary, so its small
members now come out as v50 members, which UnRAR 6 reads too.

- Files: `src/rar50/write/filter_policy.rs` (`dictionary_size_for_options`,
  `named_rar7_dictionary_size`), `src/rar50/write/mod.rs` (a unit test),
  `src/rar50/independent_history_tests.rs` and `tests/rewrite_settings.rs`
  (more data, below), `tests/integration.rs` (the test module).
- Tests: `tests/rar7_dictionary_fit.rs`: a 64 KiB file with 4224 MiB named
  declares at most what the RAR 5 path picks (128 KiB, v50) and decodes;
  before the change it declared 4429185024 bytes. The window reaches the
  larger member, or the solid stream, and a stored member gets 128 KiB; a
  192 KiB size stands for 160 KiB of input in a v70 member and is fitted to
  128 KiB for 100 KiB; sizes the format cannot take are still refused. A
  unit test in `src/rar50/write/mod.rs` covers sizes below 4 GiB, data of
  exactly 4 GiB and data past it. The tests that write v70 members with 192 KiB
  (`writer_uses_rar7_dictionary_fields_when_size_needs_v1_encoding`, the
  RAR 7 case of `src/rar50/independent_history_tests.rs`,
  `preserving_builder_keeps_rar7_compression_version` in
  `tests/rewrite_settings.rs`, and `accepts_rar70_v1_dictionary_size` in
  `crates/rars-cli/tests/cli.rs`) now give them more than 128 KiB of data.
- Evaluation: on macOS arm64 the evaluation harness's `dict-create`
  operation wrote the 64 KiB file with 4224 MiB named. Before the change
  UnRAR 6.24 listed it as `-md=4096M` and `t` failed with "Unknown method"
  (exit code 2); after it, `lta` shows `RAR 5.0(v50) -m3 -md=128K`, `t`
  passes, and `x` gives back the file. UnRAR 7.23 was not run on it.
- Issue: #443.
- Fork commit: [`4aa3c908`](https://github.com/stokaro/rars/commit/4aa3c90887823d1cb4e9f2caf6364d553e48db9a), "rar50: Fit a named RAR 7 dictionary to the input".
- Upstream: not offered yet.

### Check, rebuild and write recovery volumes a stripe at a time

rars 0.13.2 rebuilt a volume set from its recovery volumes in memory: every
volume and recovery volume whole, so a set of 4 GB volumes needed that much
memory and more, and it wrote no recovery volumes. `volume_recovery` checks
a set against its recovery volumes, rebuilds its missing and damaged volumes
and writes RAR 5 recovery volumes through traits the caller implements
(`VolumeReader` for the volumes, `RecoveryOutput` for the files written,
`RecoveryProgress` for progress and cancellation), reading and writing a
stripe of every file at a time. Memory grows with the stripe and the number
of files, not with their size. `check_recovery_set` says which volumes are
intact, missing or damaged, from a RAR 5 recovery volume's lengths and
CRC32s or a RAR 3 volume's end block, and which recovery volumes can be used;
`rebuild_volumes` writes the missing and damaged ones and checks each against
the same records; `write_rev5_volumes` writes the recovery volumes of a RAR 5
set as RAR's `-rv` does. A damaged recovery volume is left out, more volumes
to rebuild than usable recovery volumes are refused before anything is
written, and a RAR 3 set with encrypted headers is refused, as before.

- Files: `src/volume_recovery.rs` (new), `src/lib.rs` (the module),
  `src/rar50.rs`, `src/recovery/rar5.rs`, `src/recovery/rar5/implementation.rs`
  and `src/recovery/rar3/implementation.rs` (helpers made visible to the
  module), `tests/volume_recovery.rs` and `tests/integration.rs`.
- Tests: `tests/volume_recovery.rs`: the RAR 5 recovery volumes written for
  the volumes of `multivol_rev` equal the ones RAR wrote for them, byte for
  byte, and rebuild through both repairs; RAR 5 and RAR 3 sets
  rebuild their missing and damaged volumes as the in-memory repair does,
  RAR 3.0 sets from the numbers in their names; a damaged recovery volume,
  too many volumes to rebuild, recovery volumes of different sets and a RAR 3
  set with encrypted headers are refused.
- Evaluation: in ArcForge, RAR 7.23's `rc` rebuilt a deleted volume of an
  ArcForge set from ArcForge's recovery volumes byte for byte, and ArcForge
  rebuilt RAR 6.24's sets byte for byte (`crates/core/src/archive/rar/recovery_tests.rs`).
- Issue: #83.
- Fork commit: [`18b0a5a9`](https://github.com/stokaro/rars/commit/18b0a5a9d3a306700707eea3094e65bd7e7fb35d), "volume_recovery: Check, rebuild and write recovery volumes in stripes".
- Upstream: not offered yet.

### Give headers the flags RAR gives them

RAR 7.23 gives the main header, the Quick Open and recovery record service
headers and the end header of a RAR 5 archive the skip-if-unknown flag
(`0x0004`); rars gave it to its producer record only. Readers ignore the
flag on these headers, but RAR's repair writes the end header again in its
own form, so RAR's `r` returned an archive rars wrote with its last 8 bytes
changed. The writer now sets the flag where RAR does, and the repair's end
header has it too. Each flag still fits in one byte, so no header, volume or
recovery record changes length; only the headers' CRC32s and the recovery
data computed over them change. The archive comment, file and encryption
headers keep no flag, as RAR writes them. A recovery volume's end header
carries the flag too, so its constant, `HFL_SKIP_IF_UNKNOWN`, is defined
with the `recovery` feature as well as with `write`; at `c7674ee3` a build
with `recovery` and without `write` did not compile.

- Files: `src/rar50/write/headers.rs` (`main_header_flags`,
  `END_HEADER_FLAGS`), `src/rar50/write/layout.rs`, `src/rar50/write/engine.rs`
  (the recovery record and Quick Open headers, the end header and the
  fingerprints below), `src/rar50.rs` (the end header a repair writes, and
  the flag's constant).
- Tests: the golden archives in `tests/fixtures/golden` were regenerated
  with `RARS_BLESS_GOLDEN=1`; each keeps its length, and every byte that
  changed is a flag, its header's CRC32 or recovery data. The fingerprints
  of `stored_pipe_tests` in `src/rar50/write/engine.rs` and the BLAKE2s of
  the RAR 5 and RAR 7 rows of `tests/builder_tuning.rs` were taken again;
  every length is the same.
- Evaluation: in ArcForge, RAR 7.23's `r` repaired damaged RAR 5 and RAR 4
  archives that ArcForge wrote with a recovery record into the archives
  before the damage, byte for byte, and RAR's own archives repair the same
  way (`a_new_archive_with_a_recovery_record_is_repaired_from_it`).
- Issue: #83.
- Fork commit: [`89a27ab6`](https://github.com/stokaro/rars/commit/89a27ab652f4fe9f539f7124e46be1ca0634ecf5), "rar50: Give headers the flags RAR gives them".
- Upstream: the end header a repair writes is superseded by ce64d52a, which
  writes RAR's own; the flags the writer sets are not offered yet.

### Fit a body into a volume just past a recovery shard step

A recovery record's shard count grows with every 1 KiB of the archive, and
the record over a volume just past a multiple of 8 KiB is shorter than the
one just below it. The volume writer found its body budget by taking the
overhead of the largest body off the volume size; at such a size the body
that leaves still did not fit with its own, longer, record, and the writer
gave up with a budget of 0 and "volume size is too small". A 20 KB file at
5% in volumes of 8,192 to 8,264 or 16,384 bytes was refused, and a 150 KB one
at 8, 16 and 32 KiB, which RAR writes. The budget now steps down by what the
body is over until one fits, then searches upward as before.

- Files: `src/rar50/write/engine.rs` (`body_budget`),
  `src/rar50/write/volume_body_tests.rs`.
- Tests: `a_volume_just_past_a_recovery_shard_step_still_holds_a_body`
  writes a 20 KB member at 5% into every volume size from 8,000 to 8,400
  bytes in steps of 8, and 16, 24 and 32 KiB, and extracts some of the sets.
  The existing `small_recovery_volumes_stay_within_the_volume_size` accepts
  a refusal for any size and missed this.
- Evaluation: in ArcForge, sets of a 150 KB file at 5% in 8, 16 and 32 KiB
  volumes, stored and at level 3, write and pass RAR 7.23's `t`, with as
  many volumes as RAR writes, or one fewer at 16 KiB.
- Issue: #83.
- Fork commit: [`89b7937b`](https://github.com/stokaro/rars/commit/89b7937b536b09021d0d15e5ddec7f5b945338e4), "rar50: Fit a body into a volume just past a recovery shard step".
- Upstream: not offered yet.

### Plain checksums behind encrypted headers

RAR 7.23 writes the CRC32 and BLAKE2sp of an encrypted file plain when the
headers are encrypted (`-hp`), since the encrypted headers already hide
them, and as MACs keyed by the password only with `-p`, where the headers
are readable. rars always wrote MACs, so a file it packed again behind
encrypted headers changed from `CRC32` to `CRC32 MAC` in UnRAR's technical
listing (#505). The writer now takes the form from the headers, as RAR does,
for a member packed into a spool or straight into the file, a volume set's
last fragment, and a member re-encrypted as its fragments are written. A
fragment that a later volume continues keeps its plain CRC32 of the packed
bytes either way, as before, and a copied member keeps its source's
checksums and flags. The encryption record's flag says which form a header
has, so readers, rars included, check both.

- Files: `src/rar50/write/engine.rs` (`MemberEncryption::hash_mac`,
  `Enciphered`, `VolumeInPlace`, `prepare_volume_member`, `fragment_header`),
  `tests/encrypted_checksums.rs` and `tests/integration.rs`.
- Tests: `tests/encrypted_checksums.rs` writes RAR 5 and RAR 7 archives with
  and without header encryption, stored, packed, solid and with BLAKE2sp,
  into memory, into a file and as 16 KiB volumes. Behind encrypted headers
  every member's CRC32 is the CRC32 of its data and its BLAKE2sp the one an
  archive without a password records; with readable headers both are keyed
  and the flag says so; a continued fragment is never keyed. All three tests
  fail on the writer before the change.
- Evaluation: on macOS arm64 UnRAR 7.23 lists `CRC32` for the files of a
  solid archive and for the last fragment of a volume set that ArcForge's
  CLI wrote with `--encrypt-names`, the same values as RAR's `-hp` archive
  of the same files, and `CRC32 MAC` without it; `t` passes for all. The
  evaluation harness's `edit-rar723-encrypted-headers` case passes again.
- Issue: #505.
- Fork commit: [`8f1d4292`](https://github.com/stokaro/rars/commit/8f1d42925a76110d27b8006359883b3c9d2c6c20), "rar50: Write plain checksums behind encrypted headers".
- Upstream: not offered yet.

### Report, stop and share RAR 5 key derivations

A RAR 5 archive may declare up to 2^24 PBKDF2 iterations, 512 times what
WinRAR writes, which takes seconds to derive. rars could not report or stop
a derivation, so ArcForge showed nothing while it checked a password and
saw Cancel only after it (#566). Each parse also made a key cache of its
own: an open that parses every volume of a header-encrypted set derived the
set's one key once per volume, and a password checked against a file's
check value was derived again to read the file.

`KeyCache` is public. `KeyCache::with_observer` calls a function before a
derivation starts, about every 4096 iterations and at its end; returning
`ControlFlow::Break` stops it, the call that needed the key fails with
`Error::Cancelled`, and the stopped derivation is not cached. A call that
waited for another call's derivation, or found its slot before it was
dropped, derives the key itself rather than fail with the other call's
`Cancelled`. `ArchiveReadOptions::keys` gives a parse the cache to use,
which the archive keeps for its later reads; the format parses
(`rar50::Archive::parse_with_options` and the rest, and their RAR 1.5 to 4
counterparts) use it as `ArchiveReader` does. `FileHeader::password_matches_with`
checks a password through a given cache. `Rar50Keys::derive` and the keys it
derives are unchanged.

A cache that lives as long as the archive must not keep wrong passwords: a
RAR 5 key whose check value refuses its password, or whose encrypted
headers without a check value fail to decrypt, is dropped with the cache's
copy of the password as soon as the check fails, and so is a RAR 1.5 to 4
key that decrypts the first encrypted header to garbage.
`KeyCache::forget` drops every key of a password. A wrong password is
therefore derived again each time it is tried; upstream's test of a call
password counts two derivations for two tries.

ArcForge gives every parse of one open one cache, which the session keeps,
reports its derivations as the open's Password phase and stops them on
Cancel. A later password check and the checks of the headers that
listings, inventories and filename reviews make derive through the same
cache under their own Cancel, and a password a read refused is forgotten
with its keys.

- Files: `src/key_cache.rs`, `src/crypto/rar50.rs`,
  `src/crypto/rar50/implementation.rs`, `src/error.rs`, `src/lib.rs`
  (`ArchiveReadOptions::keys`), `src/member_reader.rs`, `src/rar50.rs`
  (`password_matches_with`, the format parses, the checks that drop a
  refused key), `src/rar50/extract.rs`, `src/rar15_40.rs`.
- Tests: in the branch, `src/lib.rs` (`key_cache_extraction_tests`): an
  observer sees a derivation from start to end; a stopped derivation is
  derived again by the next call; a stopped derivation does not fail a call
  on another thread that was not stopped; three volumes parsed with one
  cache derive their key once, and three times without it; the format
  parses derive through the cache their options give; a password checked
  through the parse's cache is not derived again to read; a refused
  password, checked or tried by a parse, leaves no key in the cache. In
  ArcForge, `crates/core/src/archive/rar/key_derivation_tests.rs`.
- Evaluation: the KDF's own vectors and the branch's library tests (2,437)
  pass; the change touches no writer or codec path. The
  [evaluation](../verification/rars-evaluation.md) checks its recorded
  results again at this commit.
- Issue: #566.
- Fork commit: [`aead0190`](https://github.com/stokaro/rars/commit/aead0190b54688034c46074d264fb2d3cb8e3369), "key_cache: Report, stop and share RAR 5 key derivations".
- Upstream: not offered yet.

### Levels 2 and 4 on many threads

In the [final comparison with RAR 7.23](../verification/rars-evaluation.md#final-comparison-with-rar-723),
levels 2 and 4 on 16 threads took 1.77 and 1.33 times RAR's CPU time on the
tree, against 1.17 and 0.90 times on 6 threads (#605). Two commits bring
both under RAR's CPU time on 16 threads. Neither changes what a level
writes.

Level 2 did the same work on any number of threads but waited longer for
memory. Each of up to sixteen jobs walked hash chains through 4 MiB of
links of its own, and the 6.5 MiB a job holds did not fit the Ryzen's
16 MiB L3: on 16 MiB of x86 code, one thread retired 16.9 G instructions at
1.60 a cycle, and sixteen threads 17.3 G at 0.40. Level 2 now reads each
bucket's eight newest positions from one 32-byte row (`MatchRows`), with
four more bits of each position's hash in its slot, and skips a candidate
whose bits differ without reading its bytes. A row holds the chain's first
eight candidates in the chain's order, and the parse takes no match shorter
than four bytes, so it finds the same matches. Rows take 4 MiB, the chains
4.5 MiB at level 2's 1 MiB window, and only level 2's lazy parse uses them.

Level 4 coded a member longer than 4 MiB in a job a run, and each job but
the member's first seeded a binary tree over its 4 MiB dictionary: no seeds
on one thread, four on six and ten on sixteen. From three threads on it now
searches such a member side by side in one job, as level 5 does (see
[Faster RAR-like levels 3 to 5](#faster-rar-like-levels-3-to-5)).

Against `927def83`, on the tree, as medians of per-round ratios of runs
taken in turn, in Docker on Linux x86_64 in ArcForge's release profile,
with a byte copy of `927def83`'s build as the A/A control (wall time / CPU
time / peak RSS):

| | Ryzen 7 8840HS, 16 threads, 12 rounds | Xeon E-2276G, 6 CPUs, 10 rounds |
| --- | --- | --- |
| A/A control, every level | 0.97–1.02 / 1.00–1.02 / 1.00 | 0.97–1.06 / 0.98–1.05 / 1.00–1.01 |
| m1, m3, m5 and solid m3 | 0.99–1.00 / 0.98–1.00 / 1.00 | 0.98–1.04 / 0.97–1.02 / 0.99–1.01 |
| m2 | 0.62 / 0.54 / 0.96 | 0.63 / 0.59 / 0.96 |
| m4 | 0.76 / 0.68 / 0.43 | 0.94 / 0.90 / 0.54 |

Over 20 rounds, level 4 took 1.00 / 0.96 / 0.53 on six threads of the Ryzen
and 0.99 / 0.92 / 0.54 on the Xeon. On the Ryzen's 16 threads, level 2 now
takes 0.59 s and 6.1 CPU s against RAR 7.23's 0.90 s and 6.4 CPU s, and
level 4 1.73 s and 18.3 CPU s against 2.60 s and 20.7 CPU s: 0.96 and 0.88
times RAR's CPU time. From one to sixteen threads, level 2 takes 0.48 to
0.96 times RAR's CPU time and level 4 0.48 to 0.88 times (3 rounds each).
Each run started with other work on the host below one CPU on the Ryzen and
below one and a half on the Xeon. The archives are byte for byte
`927def83`'s at every level on both machines, and UnRAR 7.23 tests them.
On four threads, which the pin's comparison does not cover, level 4 took
0.95 of `927def83`'s wall time and 1.02 of its CPU time on the Ryzen, and
0.94 and 1.00 on the Xeon (3 rounds each).

- Files: `src/codec/match_rows.rs`, `src/codec/match_finder.rs`,
  `src/codec/rar50/encoder.rs`, `src/codec/rar50/long_chains.rs`,
  `src/rar50/write/compress.rs`, `src/rar50/write/filter_policy.rs`.
- Tests: in the branch,
  `rows_hold_the_newest_positions_of_each_chain_in_chain_order` in
  `src/codec/match_rows.rs`; `the_lazy_parse_codes_the_same_over_rows_as_over_chains`
  (calls, words, binary data and noise) and
  `only_the_lazy_parse_over_short_chains_alone_walks_rows` in
  `src/codec/rar50/long_chains_tests.rs`;
  `level_four_searches_a_member_in_runs_side_by_side_alike_on_any_thread_count`
  in `src/rar50/write/compress.rs`.
- Evaluation: the [evaluation](../verification/rars-evaluation.md) checks
  its recorded results again at this commit.
- Issue: #605.
- Fork commit: [`53e8b519`](https://github.com/stokaro/rars/commit/53e8b5198fc89fa93c4395a658fe581228cad4d9), "codec: Search rows of the newest positions in the short lazy parses", for level 2. Level 4's side-by-side search is [retired](#search-a-member-in-runs-side-by-side); the shared tree does the same with less memory.
- Upstream: not offered.

### Levels 1 and 2 over upstream's searches

Upstream made its levels 1 and 2 faster on many threads and gave them
matches of two and three bytes (bitplane/rars#1170, #1280, #1347). Run with
ArcForge's settings, those searches took 8 to 28 percent more cycles than
`62dd0719` on the tree, and the short matches, which these parses do not
price, made x86 code and text larger at level 2. Two knobs keep what
ArcForge had and take what helps (#1004):

- `with_sparse_rows`: level 1's greedy parse over a window of 1 MiB or more
  searches rows of up to four of the newest positions of each hash bucket,
  and leaves out of them most positions it steps over. In a block that has
  few matches under four bytes they go back to literals where that is
  shorter.
- `with_short_matches`: off, no parse looks for matches of two and three
  bytes. Levels 1, 2 and 5 turn it off, because looking for them costs more
  time than ArcForge gives those levels. On one thread level 1 took 36
  percent more cycles with them on x86 code and 20 percent more on word
  text. Levels 3, 4 and Smallest leave it on; at 3 and 4 it changes nothing,
  because long chains and a shortest path priced from a guess take no such
  matches.

- Files: `src/codec/match_rows.rs`, `src/codec/rar50/encoder.rs`,
  `src/codec/rar50/encoder/seed.rs`, `src/codec/rar50/short_match_tests.rs`,
  `src/rar50/write/compress.rs`, `src/rar50/write/settings.rs`.
- Tests: in the branch, the rows hold the newest positions sparsely filled,
  the greedy parse over them codes alike on any number of threads, few short
  matches go back to literals, and members written with each knob read back;
  `no_level_turns_on_a_fork_knob` keeps the ladder on upstream's values. In
  ArcForge, `levels_tests` pins each level's packed data.
- Issue: #1004.
- Fork commits: [`6cb64f56`](https://github.com/stokaro/rars/commit/6cb64f56500233067b06e84593817019ff76df28), "rar50: Let settings leave out matches of two and three bytes";
  [`005a6e87`](https://github.com/stokaro/rars/commit/005a6e87e85722a63d200be294e6d5e14280291b), "rar50: Search sparsely filled rows in the greedy parse".
- Upstream: not offered.

### Price level 5's one pass from a quick parse

Level 5 prices each block once. The prices come from Huffman code lengths,
so it needs some before it has parsed anything. Since #403 ArcForge gave it
the code lengths of a quick parse of the block's own matches. Upstream's
26e47ce5 (bitplane/rars#1280) does nearly the same with two passes, the first
of them a quick walk, and the sync onto `eec9cbe1` took that instead. On one
thread level 5 then took 10 to 14 percent more cycles on the tree, 4 to 10 on
the code and 6 to 8 on the binaries (#1004).

A profile of `afc create --level 5` on one thread shows where they went, in
percent of the old pin's cycles:

| Part | Tree | Code |
| --- | --- | --- |
| Index that measures long matches on (new) | +11.8 | +4.8 |
| Tree descents and the collector around them | +2.6 | +1.2 |
| Huffman tables and bit counts | +0.8 | +2.2 |
| Pricing loop | -1.9 | -2.7 |
| Everything else | -1.0 | -0.4 |

The first and the third belong to repricing. A parse of two passes keeps an
index of every position, to measure a match on past the nice length for the
pass after, and counts the bits of the walk and of the priced parse to keep
the better one. A single pass has no use for either. One thread does not
search the shared tree of bitplane/rars#1168 at all; it hands one tree from
run to run.

`EncodeOptions::seeded_pricing`, set with `Rar50Settings::with_seeded_pricing`,
gives a parse of one pass the code lengths of a quick parse. It is the quick
parse of `62dd0719` with one more rule: a match of four bytes from more than
32 KiB back is left as literals. Level 5 uses it with `passes: 1`.

What was tried, as the size of level 5 against `62dd0719`:

| Prices of the one pass | Tree | Tree, solid | Code | Code, solid | Bins | Bins, solid |
| --- | --- | --- | --- | --- | --- | --- |
| Two passes, as upstream | +0.032% | +0.032% | -0.031% | +0.035% | -0.030% | -0.040% |
| Upstream's walk | +0.032% | +0.032% | -0.031% | +0.036% | -0.035% | -0.043% |
| The quick parse of `62dd0719` | same | same | same | same | +19 bytes | same |
| The same with the 32 KiB rule (used) | -21 bytes | -0.002% | -0.003% | -0.009% | -0.068% | -0.068% |
| The smaller of the walk and the quick parse in each block | -0.001% | -0.002% | -0.029% | -0.028% | -0.020% | -0.020% |

The last needs the walk as well, 2 to 3 percent of the cycles in the
profile, and was not taken. A single pass writes about what two passes write
from the same walk, so speed and size do not pull against each other here:
the sizes depend on the walk, and the cycles on the second pass.

- Files: `src/codec/rar50/encoder/seed.rs`, `src/codec/rar50/encoder.rs`,
  `src/rar50/write/settings.rs`.
- Tests: in the branch, `a_seeded_pricing_pass_packs_smaller_than_a_guessing_one`
  in `src/codec/rar50/tests.rs`, `seeded_pricing_reads_back` in
  `tests/rar50_settings.rs`, and one pass in the two tests of
  `src/rar50/write/compress.rs` that code runs alike on any number of
  threads. In ArcForge, `levels_tests` pins level 5's packed data, which is
  again what it was at `62dd0719`.
- Issues: #403, #1004.
- Fork commit: [`0e7b3b3e`](https://github.com/stokaro/rars/commit/0e7b3b3e94711d7aad4226e644b8deb4e2e8f272), "rar50: Price a single pass of the shortest path from a quick parse". Until `62dd0719` it was `e1797cfa`, "rar50: Let the shortest path price its first pass against a quick parse".
- Upstream: not offered.

### Settings for each RAR 5 level

ArcForge's RAR 5 levels were values in commits of this branch: the
settings of [Faster RAR-like levels 3 to 5](#faster-rar-like-levels-3-to-5),
level 3's parse in [Lazy RAR-like level 3](#lazy-rar-like-level-3), and
the kept ladder that "Smallest" uses. Every sync had to carry them: they
conflicted with upstream's edits of the same functions, the producer
version in every archive refreshed the tuning test's BLAKE2s in seven
commits, a knob upstream turned on for its own ladder reached the kept one
(bitplane/rars#1110), and trying another setting for a level took a new
pin (#629).

`Rar50Settings` holds the choices the RAR 5 writer makes from the level:
the method members record, the largest dictionary it fits to the
data, whether `FilterPolicy::Auto` searches filters, and the parse
(candidates, greedy or lazy matching and its lookahead, the shortest path,
nice length, pricing passes and pricing against a quick parse, tree
impatience, matches of two and three bytes, sparse rows, long chains and the
whole-member shortest path), and
what the filter search and the store probe measure with
(`with_screening`). `Rar50Settings::for_level` gives a level of rars's ladder.
`Builder::rar50_settings` and `WriterOptions::with_rar50_settings` write
with the settings in place of the level. The writer's plan, the dictionary fit and its
workspace estimate read the settings, and the ladder's own levels go
through the same path. Storing still stores, and RAR 1.5 to 4 archives
refuse the settings. The fields are private, so a later knob is a new
method.

ArcForge keeps its levels in `crates/core/src/archive/rar/levels.rs`: one
row per level, 1 to 5 and Smallest, with every knob set. A new archive and
a solid RAR 5 archive a save packs again use them; RAR 4 still packs at
rars's levels. The file depends on nothing but rars, so
`research/rars-eval` includes it and measures the same levels.

The rows are what the branch's levels wrote before #629: levels 1 to 5 of
`RarLike` and level 5 of `Rars`. The branch then dropped those values and
the kept ladder. What stays are the mechanisms the rows use and upstream
lacks, each a knob that leaves rars's ladder as it is: `with_long_chains`
and `with_whole_member_shortest_path` ([Lazy RAR-like level 3](#lazy-rar-like-level-3)),
`with_sparse_rows` and `with_short_matches`
([Levels 1 and 2 over upstream's searches](#levels-1-and-2-over-upstreams-searches)),
and `with_seeded_pricing`
([Price level 5's one pass from a quick parse](#price-level-5s-one-pass-from-a-quick-parse)).
Two changes need no knob because they change no byte of rars's ladder: the
impatient descent's budget past twelve candidates, and level 2's match
rows, which find the same matches.

Three of upstream's heuristics measure with the ladder's values rather
than with the member's own parse: the filter search judges by byte
statistics up to level 3's eight candidates, a run's filter search
measures with at most level 4's effort, and the probe that decides whether
a member of 1 MiB or more is stored codes a sample with level 2's lazy
parse. `with_screening` names those values as a `Rar50Screening`, and
ArcForge's rows name the ones the ladder held, so a change to those levels
does not reach ArcForge. Without it the writer runs upstream's code, so the
ladder keeps following upstream. `Rar50Screening` is exhaustive: a value
added in a sync fails to compile in ArcForge, which then decides it. A
review of the first version of this change found the three; the fork
first guarded them with a test, then replaced the test with the knob.

The rows still start from a level of the ladder and set every knob, so a
knob rars adds later would take the ladder's value;
`levels_tests::the_table_sets_every_knob_rars_has` lists rars's knobs and
fails when one appears. Two modifications change what every caller writes, on purpose:
[Fit a named RAR 7 dictionary to the input](#fit-a-named-rar-7-dictionary-to-the-input)
and [Give headers the flags RAR gives them](#give-headers-the-flags-rar-gives-them).

- Files: `src/rar50/write/settings.rs` (the type), `src/rar50/write/mod.rs`
  (`WriterOptions`, the plan), `src/rar50/write/filter_policy.rs` (a level's
  settings, the dictionary fit and workspace, the filter search's
  screening), `src/rar50/write/compress.rs` (the store probe),
  `src/codec/rar50/encoder.rs` (`Rar50Screening`), `src/builder.rs`, `src/lib.rs`
  and `src/rar50.rs` (exports), `src/rar50/extract.rs` (test constructors).
- Tests: `tests/rar50_settings.rs` writes levels 1 to 5, RAR 5 and RAR 7,
  solid and not, through `for_level` and through settings set knob by knob,
  and compares the bytes with the level's. `screening_tests` in
  `filter_policy.rs` checks that the ladder's values named explicitly
  measure as the ladder does, and that named values replace them. Other
  tests check that settings
  replace the level, that storing stores, that members record the method,
  that a changed knob changes the output and reads back, that every knob
  has a setter, what is refused, and (`no_level_turns_on_a_fork_knob`) that
  no level of the ladder turns on a knob of the branch's. In ArcForge,
  `levels_tests` pins the size and SHA-256 of each level's packed data,
  solid and not, which the producer version does not touch; the rows were
  first checked against the ladder they replace, at `a595a5b0`.
- Issue: #629.
- Fork commits: [`a3fcec48`](https://github.com/stokaro/rars/commit/a3fcec484cb3f5324a72033ab6cce267bac30796), "rar50: Let a caller set a RAR 5 level knob by knob";
  [`95dd1e65`](https://github.com/stokaro/rars/commit/95dd1e651595c9a69c7132bde62dd1eb46bce228), "rar50: Let settings name what the filter search and store probe use".
- Upstream: not offered yet. It is meant for upstream: it changes no level
  of upstream's, and goes from denisvmedia/rars with the owner's approval.

## Retired modifications

These were part of ArcForge's copy of 0.13.2 or of the branch and are no
longer applied.

### Edit archives that RAR for Unix wrote

rars 0.13.2 refused to delete or rename members in RAR 5 archives that RAR
for macOS or Linux wrote, because RAR sets the skip-if-unknown flag on
several headers and records a Unix host on its service records (#398).

- Upstream: merged upstream, bitplane/rars#996 (bf3fa131 and f8c49dee).

### Start a solid stream where RAR does

The RAR 5 writer marked the first member with data as solid when a
directory or an empty file came first, which libarchive refuses (#400).

- Upstream: merged upstream, bitplane/rars#1000 (d7ad5ce8).

### Levels tuned like RAR

`CompressionTuning::RarLike` (#399).

- Upstream: merged upstream, bitplane/rars#1001 (857576c7); bc9c9009 then
  made it the only ladder, and the branch kept the old one until #629, as
  [Keep rars's own ladder](#keep-rarss-own-ladder) describes.

### Keep rars's own ladder

rars 0.13.2's ladder searched 32 to 128 tree candidates at levels 3 to 5
and packed 3 to 5 percent smaller than RAR at several times its time.
After upstream removed it (bc9c9009), the branch kept it as
`CompressionTuning::Rars`, with `Builder::compression_tuning` and
`WriterOptions::tuning`, for "Smallest (slower than RAR)", which packs RAR
5 with that ladder's level 5: 128 candidates, a nice length of 512, five
passes, a dictionary fitted up to 16 MiB, and no tree descent given up
early. Since #629 the `SMALLEST` row of ArcForge's
`crates/core/src/archive/rar/levels.rs` sets those values and writes the
same bytes, so the branch has no tuning. The evaluation harness names
ArcForge's levels where it named `RarLike` and rars's ladder where it named
`Rars`; its cancellation baseline sets the old level 3's search itself.

- Issue: #399, #629.
- Fork commit: `1f4906a7`, "write: Keep rars's own ladder as
  CompressionTuning::Rars", until `a595a5b0` (tag `arcforge-a595a5b0`).
- Upstream: ArcForge only; upstream removed the ladder on purpose.

### Keep the host of RAR 1.5 to 4 members a rewrite copies

rars 0.13.2 wrote every RAR 1.5 to 4 member a rewrite copied with host 0,
MS-DOS, so a save changed the host of members made on Windows (#83).

- Upstream: superseded by upstream's own version, 0f084f5e ("rewrite: Keep
  each legacy member's host when preserving"). It keeps the host on the
  paths ArcForge uses, the packed-data copy of #448 included, so the branch
  takes upstream's. ArcForge's RAR edit tests still compare each member's
  host after a save of RAR 2.50, 3.00 and 4.20 archives made on Windows.

### Quick-open data under header encryption

The RAR 5 writer refused a quick-open record together with header
encryption, and the rewrite preflight refused an archive that had both, so
ArcForge could not edit an archive RAR made with `-hp -qo+` (#402). The
branch wrote the record encrypted under the header key, as RAR does, put
the producer block after the files so UnRAR still reads headers from the
record, and wrote the record anew on a rewrite. It was the branch's commit
b8b5e470 until `c7674ee3`.

- Upstream: merged upstream, bitplane/rars#1096 (d8283df0, with the test
  fix 952218a0). Upstream's CLI accepts the combination since 442ea48a
  (bitplane/rars#1099). `tests/rewrite_header_encrypted_quick_open.rs` and
  its RAR 7.23 fixture are upstream's now, and ArcForge's RAR tests still
  edit RAR 5 archives with encrypted headers and a quick-open record.

### Decode RAR5-compat files with RAR 5's tables

RAR 7 marks some files as coded the RAR 5 way: algorithm version 1 with the
RAR5-compat flag (`0x100000` in the compression information). RAR 7.23
writes such headers when it appends to a solid archive of RAR 5 coded files
with a dictionary over 4 GiB: it gives the files already there the new
dictionary, which only a RAR 7 header can declare, and keeps their packed
data. UnRAR decodes them as RAR 5 (`FCI_RAR5_COMPAT` in `arcread.cpp`),
whose tables have 64 distance codes rather than RAR 7's 80. rars decoded
them as RAR 7 and reported them, and every solid file after them, as
damaged; a streamed read wrote wrong bytes first (#590).

The decoders now take `CompressionInfo::coding_version`, RAR 5 for
algorithm 1 with the flag, which is checked once a member. unrars labels
such a file `RAR 5.0(v50)` and a RAR 7 coded one `RAR 5.0(v70)`, as UnRAR
7.23 does. RAR writes the flag only with a dictionary over 4 GiB, so
ArcForge met these files once it read such dictionaries (#583); its test
`files_rar_7_marks_as_rar_5_coded_decode_as_rar_5` in
`crates/core/src/archive/rar/tests.rs` extracts and tests the same archive
(`tests/fixtures/rar-v50-compat.hex`).

- Files: `crates/rars/src/rar50.rs` (`CompressionInfo::coding_version`),
  `crates/rars/src/rar50/extract.rs`, `scratch.rs`, `volumes.rs`,
  `solid_ahead.rs`, `crates/rars-cli/src/unrars.rs`.
- Tests: upstream's now,
  `rar50_reads_rar5_coded_files_under_rar7_compat_headers` in `crates/rars/tests/rar50_fixtures.rs`, on a solid archive RAR 7.23
  wrote (`tests/fixtures/rar50/rar723_rar5_compat_solid.rar`, whose README
  records how), with default options, no workers, no buffering and a
  scratch file.
- Evaluation: decoding 128 MiB of RAR 5 at m1, m3, m5 and solid m3 and m5,
  and 74 MiB of RAR 7 at m1, took the same time as before: the median
  per-round ratios over 11 rounds taken in turn were 0.984 to 1.014 in wall
  time and 0.982 to 1.005 in CPU time, on Linux aarch64. Under cachegrind
  on x86_64, testing 16 MiB archives retired 124 to 210 more instructions
  of 275 to 601 million.
- Issue: #590.
- Fork commit: [`c9ab7f1d`](https://github.com/stokaro/rars/commit/c9ab7f1d74f52b63b4f9d27ad0b5d2ffe33525c1), "rar50: Decode RAR5-compat files with RAR 5's tables", until `50c83466` (first pinned as [`d55be24a`](https://github.com/stokaro/rars/commit/d55be24a87819c56ad8ac040e5a31e25c0cf2b26) on `arcforge-56a1b6c3`).
- Upstream: merged upstream, bitplane/rars#1116 (fe723750, with the unrars
  label in 996ffdf9). Upstream's AGENTS.md forbids citing UnRAR's source,
  so the offer cited UnRAR 7.23's output and the RAR 5 specification in
  bitplane/rar-research instead of `arcread.cpp`.

### Parse quick-open records up to the padding in a test

Upstream's test
`rar50::write::in_place_tests::quick_open_repeats_every_header_as_finally_written`
stripped every trailing zero byte of the decrypted quick-open data as the
cipher's padding. The record repeats each file header as it stands in the
archive, and behind header encryption that header is encrypted under a
random IV, so its last byte is zero in about one archive of 256. The strip
then took that byte too and the parse ran past the end of the data
("range end index 295 out of range for slice of length 294"). The test
writes two such archives a run, so it failed about once in 128 runs and
failed the fork's CI now and then. It now stops when fewer than 16 bytes,
all zero, are left after a record. Only the test changes.

- Files: `crates/rars/src/rar50/write/in_place_tests.rs`.
- Tests: the test itself. Run alone 600 times on Linux x86_64, upstream
  `master` at 9e128d66 failed 4 times and the fix none.
- Fork commit: [`f340b13e`](https://github.com/stokaro/rars/commit/f340b13ee3e025def4fd9446e7ddb0fba00cd4c1), "tests: Parse quick-open records up to the padding, not past trailing zeros", until `50c83466` (first pinned as `c55ac970` on `arcforge-56a1b6c3`).
- Upstream: merged upstream, bitplane/rars#1117 (9984ef31).

### Check RAR 3 recovery volumes before rebuilding from them

rars 0.13.2 took a RAR 3 recovery volume as recovery data to its last byte,
so its 7-byte trailer went into the parity and a rebuilt volume came out
with its last bytes wrong, and nothing checked the inputs (#442, found by
#405). The branch read the trailer, checked every volume against its CRC32
and refused what it could not check.

- Issue: #442.
- Fork commit: `5e6d1865`, "rar15_40: Check RAR 3 recovery volumes before
  rebuilding from them", until `62dd0719`.
- Upstream: superseded by upstream's own version, 247584b6
  (bitplane/rars#1283) and 791780b4 (#1298, `rars::VolumeRepair`). The
  evaluation harness rebuilds RAR 4 sets through `VolumeRepair`; ArcForge
  itself uses the branch's `volume_recovery`, which reads a stripe at a
  time.

### A reuse test that does not depend on the allocator

A test of bitplane/rars#1113 expected a buffer to grow in place, which the
Windows heap does not do. The branch wrote the larger member first.

- Fork commit: `e85bd21d`, "member_batches: Write the larger member first in
  the reuse test", until `62dd0719`.
- Upstream: superseded by 95138658 (bitplane/rars#1166), which makes the
  test hold with any allocator.

### Search a member in runs side by side

Levels 4 and 5 searched a member longer than 4 MiB side by side in one job,
copied the tree links of a stretch aside in runs, and kept a single-pass
job from being alone in the last wave
([Faster RAR-like levels 3 to 5](#faster-rar-like-levels-3-to-5)).

- Issues: #403, #605.
- Fork commits, until `62dd0719`: `de673dd5`, "rar50: Search a member in
  runs side by side in one job"; `be82bd1f`, "match_finder: Copy a stretch's
  links aside in runs"; `c253d777`, "rar50: Do not leave a single-pass job
  alone in the last wave".
- Upstream: superseded by upstream's own versions. d50cb75e
  (bitplane/rars#1168) searches one shared tree on every thread instead of
  seeding a tree per run, and #1169 speeds that search up. On many threads
  both levels take less time and memory with it than with the branch's
  versions, and on one thread about the same time.
  [Syncing with upstream](#syncing-with-upstream) has the numbers.
