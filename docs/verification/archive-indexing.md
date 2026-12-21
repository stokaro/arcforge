# Archive indexing measurements

## macOS ARM64 command-line baseline

The [build from main](https://github.com/stokaro/arcforge/actions/runs/49383728138/artifacts/16808430096)
at `194b69f10fe0f8dc6b2cb1d9c12881199aa0eb49` ran on macOS 27.2.1 (26B131),
an 11-core Apple M3 Pro with 36 GB of RAM, with the fixture and outputs on APFS. The downloaded package
matched its SHA-256 sidecar and reported a clean checkout in `BUILD-INFO.json`.
The [fixture generator](../../scripts/generate_archive_index_fixture.py) writes
100,000 Stored entries with stable names and contents, including 1,000 names
matched by `match-*.txt`. Python's `zipfile` confirmed the fixture inventory.
An independent CSV reader checked every result path in all six runs and the
synthetic ZIP's SHA-256 stayed the same throughout.

| Operation | Exact output rows | Wall time, three runs | Peak RSS |
| --- | ---: | --- | --- |
| List all entries | 100,000 | 0.653–0.754 s | about 155 MiB |
| List with `--include 'match-*.txt'` | 1,000 | 0.469–0.480 s | about 169 MiB |

Wall time includes starting the packaged CLI, opening the ZIP and serializing
CSV to disk. The filtered case still opens the entire index. BSD `time -l`
reports the peak resident set of the CLI. The runs used the existing filesystem
cache. [Raw measurements](archive-index-cli-macos-arm64.json)

```sh
python3 -B scripts/generate_archive_index_fixture.py 'Index 100000.zip'
/usr/bin/time -l "$ARCFORGE_CLI" list 'Index 100000.zip' --csv > all.csv
/usr/bin/time -l "$ARCFORGE_CLI" list 'Index 100000.zip' --csv --include 'match-*.txt' > filtered.csv
```

This records the command-line baseline for [#66](https://github.com/stokaro/arcforge/issues/66).
The Linux workspace measurements below cover the interactive path separately.

## Linux Wayland workspace benchmark

The native observer uses the same deterministic ZIP as the CLI baseline.
It checks the full entry count and a visible file after launch. It then
focuses Search and enters three distinct exact filenames, observes a single
matching row after each query, and clicks the previously unselected result.
All three queries must lead to the expected native selection. It also checks
that the archive stays byte-identical.

The measurement is wall time seen by the external observer. The fixture and
executable were read for hashing before launch. Open includes isolated profile
setup, process startup, and observation of the completed accessibility tree.
The input samples include XTEST and accessibility query overhead. The 25 ms
poll sleep is added after unsuccessful checks. Linux `VmHWM` covers the GUI
process through startup and all three search and selection cycles. These
figures characterize a warm-cache desktop interaction baseline. The [workspace replay](workspace-response.md)
measures staged indexing and cancellation independently.

The [native run](https://github.com/stokaro/arcforge/actions/runs/49422460006)
used the checksum-verified Linux x64 package from the same main revision.
Both hosted guests reported 4 available logical CPUs on an AMD EPYC 9V74 host.
The [original captures and raw reports](../../screenshots/archive-index-responsiveness/README.md)
record the desktop, runner image, package hash, and exact timings.

| Desktop | Open until count and rows | Search focus | Query until result | Click until selected | GUI peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
| GNOME Shell 46.0, Ubuntu 24.04.5 | 1.920 s | 169–204 ms | 211–319 ms | 133–235 ms | 289 MiB |
| Plasma 6.6.7, Ubuntu 26.04.1 | 1.508 s | 120–135 ms | 157–165 ms | 80–250 ms | 295 MiB |

Use a new output directory in a disposable GNOME or Plasma session.

```sh
bash scripts/run_linux_desktop_replay.sh gnome "$ARCFORGE_APP" \
    "$NEW_OUTPUT" 194b69f10fe0f8dc6b2cb1d9c12881199aa0eb49 check_wayland_large_index.py
```

The observed search and selection latencies include the observer and input
pipeline. Hosted CPU load and per-run sampling can vary, so these runs
establish baseline observations. The [workspace budgets](workspace-response.md)
use three trials of the same controller with a fixed screen size. The
separate transfer trials measure peak memory and cancellation delay.

The [packaged compression comparison](archive-compression.md) records the
separate creation measurements and independent output checks.
