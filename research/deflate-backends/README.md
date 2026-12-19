# Deflate backend and parallel gzip measurements

The programs behind the Deflate measurements of
[the ouch comparison](../../docs/verification/ouch-comparison.md#deflate-on-zlib-rs)
([#875](https://github.com/stokaro/arcforge/issues/875),
[#874](https://github.com/stokaro/arcforge/issues/874)). This folder is its
own Cargo workspace and nothing here is built into ArcForge. The parallel
writer and the miniz_oxide encoder it measures are ArcForge's own files,
`crates/core/src/archive/stream/encode/parallel.rs` and `deflate.rs`,
compiled in here as they are.

## The program

`deflate-backends` holds its inputs in memory, so it times the codec alone.
Every output is decoded again and compared with its input before the
timed runs.

| Command | What it times |
| --- | --- |
| `levels FOLDER TAR [--levels 1-9] [--runs N]` | each file of FOLDER compressed alone with raw Deflate, as ZIP does, and TAR as one gzip stream, at each level; then decoding each |
| `parallel TAR OUT [--level 6] [--threads 1,2,4] [--blocks 131072] [--runs N]` | TAR as one gzip stream by flate2's writer on one thread, by ArcForge's block writer at each thread count and block size, and by gzp; keeps each gzip in OUT for other readers |
| `ways FOLDER TAR [--ways m1-9,z1-9] [--threads N] [--runs N]` | each way (`m` for miniz_oxide called directly, `z` for zlib-rs through flate2, and the level) on each file alone, on TAR as one gzip stream on one thread, and on TAR through ArcForge's block writer; then decoding each with zlib-rs. Needs the `zlib-rs` feature |
| `files FOLDER [--ways m1,z1,z2] [--runs N]` | each way on each file alone, reported file by file |

Build it once for each backend. With both features flate2 uses zlib-rs.

```sh
cargo +1.100.1 build --release --features miniz
cargo +1.100.1 build --release --features zlib-rs,detect          # as ArcForge
cargo +1.100.1 build --release --features zlib-rs                 # without runtime CPU detection
cargo +1.100.1 build --release --features zlib-rs,detect,gzp      # adds gzp 2.0.4 as ouch builds it
```

## Drivers

`run.py` runs the builds in rounds, each build on each input once per
round, and keeps every report with the host and its load. `summarize.py`
prints the tables of the page from its output. `afc.py` times whole `afc`
builds and ouch with hyperfine, in rounds, after reading back what each
wrote with Python's own readers (the helpers of
`scripts/benchmark_ouch_comparison.py`), `gzip -t`, `tar -tzf` and, where it
is installed, bsdtar.

```sh
python3 -I run.py levels --bin-dir BIN --binary deflate-miniz \
    --binary deflate-zlib-rs-detect --rounds 2 --runs 3 \
    --input compiler compiler.tar --input Corpus corpus.tar --out levels.json
python3 -I summarize.py levels levels.json
python3 -I run.py parallel --bin-dir BIN --binary deflate-zlib-rs-detect-gzp \
    --rounds 2 --runs 5 --tar compiler.tar --tar corpus.tar \
    --threads 1,2,4,8 --keep OUT --out parallel.json
python3 -I summarize.py parallel parallel.json
python3 -I run.py ways --bin-dir BIN --binary deflate-zlib-rs-detect \
    --rounds 3 --runs 3 --input compiler compiler.tar --input Corpus corpus.tar \
    --ways m1-9,z1-9 --out ways.json
python3 -I summarize.py candidates ways-mac.json ways-linux.json
python3 -I summarize.py ways ways-mac.json ways-linux.json \
    --zip m1,m2,z5,z5,z5,z6,z7,z9,z9 --tar m1,z3,z4,z4,z5,z6,z7,z9,z9
python3 -I afc.py --work WORK --hyperfine HYPERFINE --ouch OUCH \
    --build miniz=AFC1 --build zlib-rs=AFC2 --case targz-create --out REPORT
```

`compiler` is the `compiler` folder of Rust 1.65.0 that the comparison page
describes, and `Corpus` the corpus of
`scripts/benchmark_packaged_compression.py`. `compiler.tar` and
`corpus.tar` are `afc create NAME.tar FOLDER` of each, the TAR that
`afc create NAME.tar.gz FOLDER` compresses.
