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
Interactive indexing, search, cancellation, and frame-latency acceptance remains open.
