# ZIP workspace and transfer responsiveness

On December 21, 2026, the first usable rows appeared before indexing finished
in all 15 trials. A separate interrupted open accepted Page Down while it was
still indexing. After Stop, the next archive's first row appeared within
5 ms at the median on each machine, with the old worker still paused.

These are wall times **inside** the workspace. The
[native desktop results](archive-indexing.md) include OS input and observation.
Use them for comparison with the actual GNOME and Plasma windows. Neither
measurement establishes a display refresh rate.

## Inputs and hosts

[Raw samples](workspace-response.json) include every repetition, fixture
digest and process peak. The UI test is from `bcae25650`. The transfer
driver at `6ea4b6108` pins the same ZIP creator byte that Python used on
Windows. The Rust probes use the release profile and Rust 1.100.1.

| Host | Environment |
| --- | --- |
| Mac ARM64 | macOS 27.3 · M3 Pro, 11 cores, 36 GB |
| Linux ARM64 | Debian 12 guest · 18 logical CPUs, quota of 9, 11 GiB |
| Linux x64 | Debian 13 guest · Xeon E-2276G, 6 logical CPUs, 15 GiB |
| Windows ARM64 | Windows 11 Enterprise 26200 · Cobalt 100, 4 logical CPUs, 16 GiB¹ |
| Windows x64 | Windows Server 2025 Datacenter 26100 · EPYC 7763, 4 logical CPUs, 16 GiB¹ |

¹ Windows ran on two separate pairs of hosted guests. The
[100,000-entry test](https://github.com/stokaro/arcforge/actions/runs/50810841430)
records the OS and architecture. The
[transfer runs](https://github.com/stokaro/arcforge/actions/runs/50814688639)
also record processor and memory. Hardware details in those two rows apply
to the second pair. Both archive digests agree on all five systems.

## A ZIP with 100,000 entries

The [replay](../../crates/ui-egui/src/tests/workspace_response.rs) uses
the [same generator](../../scripts/generate_archive_index_fixture.py) and
queries as the desktop test. A 1280 × 800 workspace with accessibility
enabled runs the regular background reader and lays out each frame. It
omits platform places and OS window creation. Polls wait 2 ms between
frames. Frame times exclude that wait, GPU submission and composition.

| Host | First rows | Indexed | Filter | Select | Page Down | Stop to next row | Frame p95 | Frame max |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Mac ARM64 | 299 | 365 | 3 | 2 | 4 | 3 | 1 | 3 |
| Linux ARM64 | 240 | 313 | 6 | 1 | 3 | 4 | 1 | 2 |
| Linux x64 | 584 | 713 | 3 | 2 | 4 | 4 | 1 | 4 |
| Windows ARM64 | 538 | 607 | 4 | 2 | 4 | 4 | 1 | 6 |
| Windows x64 | 708 | 842 | 5 | 3 | 4 | 5 | 2 | 9 |
| Median budget (ms) | 3,000 | 4,000 | 350 | 250 | 250 | 250 | 50 | Report only |

Each cell is the median of three trials in milliseconds. Round each measured
duration up from microseconds. The two frame columns summarize each trial's
nearest-rank 95th percentile and maximum over both opens. Filter and Select
use the slowest of the three queries in each trial.

1. Time from Open until the first visible `match-000000.txt` and the
   partial-list caption, then until the full row count and visible
   `item-000001.txt`. Require a progress status. When a fast open skips the
   partial frame, record the full time for both and set `partial_rows` to false.
2. Search for `match-099900.txt`, `item-055555.txt` and `match-010000.txt`.
   Each query must apply and leave exactly one matching name in the list.
   Click its painted position with a press and a release. Stop the selection
   timer on release, then check the selected entry and its verified preview.
3. Independently hold list preparation, focus the rows and page past the
   previously visible range. Stop must clear the pending job and provisional
   list **before** the next Open. Time through the first visible `next.txt`.
   Release the worker and check the new document again after it finishes.

The [scheduled Linux x64 check](../../.github/workflows/zip64-stress.yml)
uses fixed ceilings so a slower baseline cannot ratchet them up. The
interactive ceilings allow a quarter second for an action and 100 ms more
to filter all 100,000 names. The frame ceiling catches sustained stalls even
when a single slow frame has little effect on indexing. The multi-second
open limits leave room for hosted scheduling variance and still distinguish
partial feedback from a completed list. A single slow run out of three
does not fail the median. [Tests](../../scripts/test_check_archive_open_budget.py)
exercise the pass and overrun cases and reject incomplete samples.

Run from the repository root in Bash with the pinned toolchain and Python
3.11 or newer. Use new paths for the fixture and reports.

```bash
set -euo pipefail
out=$(mktemp -d)
export ARCFORGE_INDEX_FIXTURE="$out/large.zip"
python3 -B scripts/generate_archive_index_fixture.py "$ARCFORGE_INDEX_FIXTURE"
for repeat in 1 2 3; do
  cargo test --locked --release -p arcforge-ui-egui --lib measure_workspace_response \
    -- --ignored --nocapture --test-threads=1 2>&1 | tee "$out/index-$repeat.log"
done
python3 -B scripts/check_archive_open_budget.py --workspace \
  --report "$out/budgets.json" "$out"/index-*.log
```

## Extraction and late solid reads

The [driver](../../scripts/measure_archive_transfers.py) starts a separate
[core process](../../crates/core/src/archive/provider_tests/transfer_response.rs)
for each operation and each cancellation trial. It repeats the set three
times. The input ZIP has 16 stored 8 MiB members, each a repeating sequence
of 128 bytes starting at its zero-based member number. The solid 7z has
128 MiB of repeated `p` followed by a short `late.txt` in the same LZMA2
block. The preview must decode the entire prefix and return the exact tail.

| Host | Operation | First (ms) | Repeat (ms) | Peak (MiB) | Cancel (µs) | Canceled peak (MiB) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Mac ARM64 | Extract ZIP | 130.49 | 165.47 | 9.84 | 34 | 9.80 |
| Mac ARM64 | Preview 7z | 38.24 | 38.21 | 27.09 | 17 | 19.05 |
| Linux ARM64 | Extract ZIP | 21.70 | 20.45 | 13.95 | 11 | 13.95 |
| Linux ARM64 | Preview 7z | 26.39 | 24.53 | 20.83 | 70 | 20.50 |
| Linux x64 | Extract ZIP | 62.52 | 60.65 | 15.55 | 26 | 15.27 |
| Linux x64 | Preview 7z | 46.61 | 46.87 | 22.05 | 401 | 21.81 |
| Windows ARM64 | Extract ZIP | 135.57 | 133.36 | 8.56 | 146 | 8.58 |
| Windows ARM64 | Preview 7z | 53.15 | 52.55 | 16.00 | 952 | 15.93 |
| Windows x64 | Extract ZIP | 138.15 | 145.52 | 6.92 | 150 | 6.91 |
| Windows x64 | Preview 7z | 61.77 | 60.76 | 15.36 | 510 | 15.32 |

- **First** starts with a fresh process and an open snapshot. **Repeat**
  reuses that snapshot in the same process, extracting to a different
  directory or decoding the prefix again. Input hashing warms the OS cache
  before the first read. This compares cold and warm application state.
  No physical disk cache was flushed.
- **Peak** covers both passes and process overhead. The independent canceled
  process has its own peak. GNU time reports KiB, macOS time reports bytes
  and Windows reports the test process's peak working set in bytes.
- **Cancel** times the call to cancel through the operation's return. The
  first progress callback at or above 32 MiB + 64 KiB triggers it. Both
  operations must stop short of 128 MiB and report cancellation. Verification
  checks the retained files and bytes and the identity and digest of both
  inputs outside the timer. The number excludes button dispatch and repaint.

Process memory accounting, output storage and the content of a solid block
strongly affect these results. Keep these medians descriptive. For a less
compressible solid block, see the [mounted-folder study](https://github.com/stokaro/arcforge/blob/dabfeef0016c2a60695e09df39540c59a6be44dc/research/linux-archive-folder/solid/README.md).

```sh
python3 -B scripts/measure_archive_transfers.py --report transfers.json
```

Use GNU time on Linux, system time on macOS and Windows PowerShell on
Windows. The script refuses an existing report path.
