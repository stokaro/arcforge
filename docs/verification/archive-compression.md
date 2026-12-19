# Packaged compression comparison

The [checksum-verified macOS ARM64 package](https://github.com/stokaro/arcforge/actions/runs/49383728138/artifacts/16808430096)
at `194b69f10fe0f8dc6b2cb1d9c12881199aa0eb49` ran on macOS 27.2.1
(26B131), an 11-core Apple M3 Pro with 36 GB of RAM and APFS storage. The
benchmark used ArcForge 0.1.0-dev and the codec versions from that
commit's `Cargo.lock`.

The synthetic corpus is 36 files and 10,518,528 bytes. Its 32 records each
combine a distinct prefix, repeated text, and a shared high-entropy region
longer than a Deflate window. Four files contain independent high-entropy
bytes. This gives per-file and cross-file compression distinct inputs. The
[raw report](archive-compression-macos-arm64.json) records the corpus digest,
exact CLI flags, codecs, per-archive output hashes, and all 18 samples.

| ArcForge output | Method and level | Window or dictionary | Output bytes | Median wall time | Median peak RSS |
| --- | --- | --- | ---: | ---: | ---: |
| ZIP | Stored | No dictionary | 10,524,718 | 42 ms | 10.1 MiB |
| ZIP | Deflate 6, flate2 1.1.11 | 32 KiB | 8,448,758 | 175 ms | 10.5 MiB |
| 7z, individual members | LZMA2 5, sevenz-rust2 0.27.0 | 256 KiB and 1 MiB, from member headers | 8,455,436 | 803 ms | 29.7 MiB |
| 7z, solid | LZMA2 5, sevenz-rust2 0.27.0 | 1 MiB, from member headers | 4,362,206 | 629 ms | 26.5 MiB |
| TAR.GZ | Deflate 6, flate2 1.1.11 | 32 KiB | 8,448,878 | 240 ms | 13.5 MiB |
| TAR.ZST | Fastest, ruzstd 0.9.1 | 128 KiB from the frame, no external dictionary | 8,438,625 | 125 ms | 16.7 MiB |

Each recipe wrote a new archive three times using the same single-worker
settings. Wall time includes starting the CLI, reading the corpus, writing the
archive, and ArcForge's own verification. BSD `time -l` reports the CLI's
peak resident set per run. Separate validation outside the timed interval
used Python's ZIP/Gzip/TAR modules, 7-Zip, and Zstandard. Each reader
reconstructed the exact file-name-to-SHA-256 mapping, with duplicate file names
rejected. The independent 7-Zip listing also verified the requested solid
mode. The archive sizes were stable across the three samples for each case.

On this corpus, the solid 7z recipe compressed the shared regions between
records and wrote about half as many bytes as ZIP Deflate. The recipe took
about 629 ms and 26.5 MiB peak RSS on this host. These observations cover
creation on one machine with warm filesystem caches. [#66](https://github.com/stokaro/arcforge/issues/66)
tracks the remaining regression thresholds. The [comparison with ouch and the
system tools](ouch-comparison.md) times creation and extraction beside other
programs.

## Reproduce

Use the unpacked package verified against its SHA-256 sidecar, Python 3.11 or
later, 7-Zip (`7zz` or `7z`), and `zstd`. Run on macOS or Linux with
`/usr/bin/time` and a new output directory. Set `ARCFORGE_BUNDLE` to the
unpacked bundle directory and `BENCH_DIR` to a new working directory.

```sh
source_commit=194b69f10fe0f8dc6b2cb1d9c12881199aa0eb49
mkdir "$BENCH_DIR"
git show "$source_commit:Cargo.lock" > "$BENCH_DIR/Cargo.lock"
python3 -B scripts/benchmark_packaged_compression.py \
    --bundle "$ARCFORGE_BUNDLE" \
    --lockfile "$BENCH_DIR/Cargo.lock" \
    --source "$source_commit" \
    --output "$BENCH_DIR/result"
```

The driver retains its generated corpus and writes the report at
`result/compression.json` after every comparison has been verified.

## Solid 7z preview preparation

The [existing spool probe](../../scripts/probe_preview_spool.py) ran again
with the macOS ARM64 debug core from `6d3faad92` and the packaged CLI above
as its fixture writer. It opened a 96 MiB member after a 64 MiB predecessor
in the same solid 7z block. Each of three complete runs decoded the full
predecessor and wrote 64 KiB of the chosen member before the probe could
read its first pending page, at 429–462 ms. The checksum-verified copies
completed in 1.117–1.142 s at about 22.4 MiB process peak RSS.

The three cooperative stops requested cancellation at 8 MiB of selected
payload and returned in 28–35 µs from that callback. All six solid runs
removed the spool and kept the source bytes. The timing measures the core
callback and the first readable bytes in an experimental spool, with no GUI
input or polling. The [native desktop replays](../../screenshots/native-stream-preview/README.md)
separately exercise Stop while a 768 MiB predecessor is still decoding and
the selected member's spool is empty. The [macOS replay](../../screenshots/macos-stream-preview/README.md)
covers the same progress and retry behavior on macOS 15 and 26.
[Raw repeat measurements](solid-preview-macos-arm64.json)
