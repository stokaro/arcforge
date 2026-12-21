# ArcForge beside ouch and the system archivers

[ouch](https://github.com/ouch-org/ouch) publishes a benchmark of six
cases ([`benchmarks/results.md`](https://github.com/ouch-org/ouch/blob/7b082b59c550c66ca0a14e3f241e199f52c2b6a4/benchmarks/results.md)):
creating and extracting a TAR, a TAR.GZ and a ZIP from the Rust 1.65.0
source tree, each timed by hyperfine beside `tar`, `zip` and `unzip`. This
page runs the same cases with ArcForge's `afc` added, on macOS arm64 and on
Linux x86_64, with every row of a table from one run on one machine
([#867](https://github.com/stokaro/arcforge/issues/867)).

ArcForge was built from `efa0c12fe145fc9e2a5b254808bfdfc9d86987a7`. On these
two machines `afc` was slower than ouch or the system tool in every case it
completed, and its TAR of the full tree failed the round trip because `afc
create` leaves out symbolic links. The [causes](#causes) section names what
the profiles show for each case, and [follow-up tasks](#follow-up-tasks)
lists the work they suggest.

The [TAR.GZ extraction with `--preserve-metadata`](#metadata-out-of-archive-order)
took 7.45 s on the Mac instead of 0.42 s, because of a bug: the entries were
re-sorted and every step backward restarted the gzip decoder. d3d52d570
fixes it in the pull request that adds this page; with that build the same extraction uses 0.20
to 0.25 s of user time on both hosts. The tables keep the efa0c12f numbers;
[after the speed work](#after-the-speed-work) has the extraction rows again
after follow-up tasks 2 and 3, and [after all the speed work](#after-all-the-speed-work)
all six cases with follow-up tasks 1 to 8 done. The [two builds on one
Mac](#macos-on-one-apple-silicon-runner) include the follow-up comparison
of extraction with metadata.

zstd is not part of this comparison. ouch's results also list zstd cases;
they are left out here.

## Method

`scripts/benchmark_ouch_comparison.py` runs the six cases. It follows ouch's
[`setup-benchmarks.sh`](https://github.com/ouch-org/ouch/blob/7b082b59c550c66ca0a14e3f241e199f52c2b6a4/benchmarks/setup-benchmarks.sh)
and [`run-benchmarks.sh`](https://github.com/ouch-org/ouch/blob/7b082b59c550c66ca0a14e3f241e199f52c2b6a4/benchmarks/run-benchmarks.sh):

- The input is `git clone -b 1.65.0 --depth 1` of rust-lang/rust, commit
  `897e37553bba8b42751c67658967889d11ecd120`, copied without `.git` as
  `rust`, and its `compiler` folder copied as `compiler`. `rust` holds
  36,804 files (90,117,407 bytes), 2 symbolic links and 2,716 folders;
  `compiler` holds 2,163 files (23,015,556 bytes) and 324 folders. The
  report records a SHA-256 of each tree's sorted path, type and content
  digest list: `981228a8…a87a2f` for `rust` and `e6994938…f9441796eb4744f8ed40dcf6b863`
  for `compiler`, the same on both hosts. Nothing of the tree is committed.
- TAR uses `rust`; TAR.GZ and ZIP use `compiler`.
- hyperfine 2.0.0 runs each case with `--warmup 4` and its default number of
  runs (at least 10 and at least 3 seconds), and a `--prepare` command that
  removes the previous output. Each command runs without a shell, with
  `PATH` set to the folders of `afc` and `ouch` and then `/usr/bin:/bin`,
  `LC_ALL=C`, and `HOME` and `TMPDIR` in the work folder. Output goes to
  `/dev/null`, hyperfine's default.
- Each case has ArcForge's command, ouch's command and the system tool's
  command from ouch's script, word for word. Beside them the driver adds a
  quiet variant of every command that prints one line per name, and, for
  extraction, `afc extract --preserve-metadata`, explained under
  [fairness](#fairness).
- Relative time is a row's mean divided by the fastest mean in the case.
  CPU/wall is the mean user plus system time divided by the mean wall
  time: a value above 1 means the command used more than one core.

Before the timed runs, the driver runs each command once more and checks
what it wrote with Python's own `zipfile`, `tarfile` and `gzip` modules,
which share no code with any of the tools. Each archive must hold exactly
the input tree: the same paths, the same SHA-256 of every file, the same
link targets and the same folders. Each extracted tree must match the input
the same way, read from disk. A command that fails this check is reported
as a failure and is not timed.

Before each case the driver waits until the 1-minute load average is below
3 and no `cargo`, `rustc` or `xtask` process runs, and it records the load
before and after the case.

## Fairness

- **One archive to extract.** Each extraction case reads one archive made
  once by the system tool (`tar -cf`, `tar -czf`, `zip -q -r`). ouch's
  script makes it with ouch. The archive was read back by the independent
  reader before use.
- **Printing every name.** `tar -v`, `zip` and `unzip` without `-q`, and
  ouch without `--quiet` print one line per entry, and the time includes
  it. Each such command has a quiet row beside it. `afc` prints a summary
  only.
- **Metadata on extraction.** `tar`, `unzip` and ouch restore modification
  times and permissions by default (`utimensat` and `fchmod` in their
  traces; ouch sets the times of files, not folders). `afc extract` does so
  only with `--preserve-metadata`, so that row is the comparable one.
- **Checks only ArcForge makes.** `afc create` writes the archive under a
  temporary name, flushes it to disk, reads it back and checks every entry,
  and only then gives it its name. `afc extract` checks each file against
  the archive's checksum while it writes, where the format has one, refuses
  names and links that lead out of the folder, and never follows a link in
  the destination. The other
  tools do none of the flushes or the read-back.
- **macOS extended attributes.** Every input file on the Mac carries a
  `com.apple.provenance` attribute that the system adds to files this
  session's processes write. macOS `tar` stores extended attributes as an
  AppleDouble `._` entry per file, which doubled the entries of its archive
  in a trial run. The driver sets `COPYFILE_DISABLE=1` on macOS so `tar`
  stores no `._` entries, as ArcForge and ouch do. It still writes the
  attribute into a PAX header of every entry, which makes its TAR of `rust`
  160,708,096 bytes; as a user other than root it does not restore
  attributes on extraction.
- **Warm caches.** As in ouch's script, nothing empties the file system
  cache; the four warm-up runs fill it.

### Methods, levels and threads

| Tool | TAR | TAR.GZ | ZIP | Threads |
| --- | --- | --- | --- | --- |
| `afc` 0.1.0-dev | PAX: an extended header per entry with the time to the nanosecond; owners 0; links, devices and FIFOs left out | Deflate level 6 (flate2 1.1.11 with miniz_oxide), one gzip member | Deflate level 6 (zip 9.8.2, flate2 with miniz_oxide); folders stored | Create on one core (CPU/wall 0.91–0.99); TAR.GZ extraction decodes on a second thread (1.07–1.35) |
| ouch 0.8.3 | tar crate, GNU headers; links stored as links | gzp `ParCompress` at flate2's default level, 6; ouch builds flate2 with zlib-rs | zip crate 8.6 with `deflate-flate2-zlib-rs`, Deflate at its default level; ZIP64 extra fields on every entry | gzip on every logical CPU (11 on the Mac, 8 on the laptop); otherwise one |
| macOS `tar` (bsdtar 3.5.3, libarchive 3.7.4) | restricted PAX; here a PAX header per entry for the time and the `com.apple.provenance` attribute | zlib 1.2.12, default level (6) | — | One |
| GNU tar 1.35 | GNU format | pipes through `gzip` 1.14, level 6, in a second process | — | Two processes with `-z` |
| Info-ZIP Zip 3.0, UnZip 6.00 | — | — | Deflate level 6; a file that does not shrink is stored | One |

The ouch settings come from its 0.8.3 source: `src/commands/compress.rs`
builds gzp with `Compression::default()` and `logical_thread_count()`,
`src/archive/zip.rs` uses `SimpleFileOptions::default().large_file(true)`,
and the default `use_zlib` feature selects `flate2/zlib-rs`.
CPU/wall in the tables confirms the thread counts that matter: ouch's
TAR.GZ create used 5.75 cores on the laptop and 3.51 on the Mac, GNU tar
with `-z` 1.06.

## macOS arm64

A MacBook Pro (Mac15,6) with an Apple M3 Pro (5 performance and 6
efficiency cores) and 36 GB of memory, on AC power. macOS 27.2.1 (26B131),
APFS on the internal SSD; the work folder was on the Data volume. macOS
`tar` (bsdtar 3.5.3, libarchive 3.7.4, zlib 1.2.12), Info-ZIP Zip 3.0 and
UnZip 6.00 with Apple's changes, all from `/usr/bin`; ouch 0.8.3
(`ouch-aarch64-apple-darwin.tar.gz`, SHA-256
`969c1bd9105b5033cc9cac0a37c011d23482948d681b43f97c6f79311f3263d0`),
hyperfine 2.0.0 (`hyperfine-v2.0.0-aarch64-apple-darwin.tar.gz`,
`590b839cfea386b384ce0b42d16daf2910277cf30950656194bb3a5f20dea81e`), Python
3.15.2 for the checks.

`afc` came from `cargo xtask package --target aarch64-apple-darwin --variant
free --release` at the clean commit: `arcforge-0.1.0-dev-aarch64-apple-darwin-free.zip`,
SHA-256 `8545c1c75ea6153370872ea35c7cf26fc3bf2b68284a7e60943cb6289980fc78`,
checked against its sidecar; `BUILD-INFO.json` names the commit and
`source_dirty: false`.

The Mac is shared with other work, and its load was rarely below 3. The
first five cases ran between 11:24 and 17:17 local time on 2026-12-18, each
started by the driver's check (load below 3, no `cargo`, `rustc` or
`xtask`). The case itself raises the load: a minute-by-minute record showed
5.3 to 8.5 during TAR extract, when macOS's file system event and Spotlight
services also handled the 39,522 new files, and 2.7 to 4.4 during the
shorter cases. After ZIP create the driver waited from 17:17 to 22:45 without
a quiet minute: the 1-minute load had a median of 21 and a maximum of 308,
with other sessions' builds. ZIP extract was then timed without the wait,
with 20 runs, at a load of 13 to 26 with `cargo` and `rustc` running, so
its row is marked below. The validations of the first five cases come from
a second, untimed run of the driver on the same package and inputs; macOS
`tar` writes the time into the gzip header, so only the TAR.GZ input of that
run differs from the timed one, which the report lists
([report](ouch-comparison/macos-arm64/report.json)).

| Case | Command | Mean ± σ | Min | Max | Relative | CPU/wall | Archive bytes |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| TAR create | `afc create output.tar rust` | failed round trip | | | | | 160,706,560 |
| TAR create | `ouch compress rust output.tar` | 1.733 s ± 74.7 ms | 1.642 s | 1.844 s | 1.01 | 1.03 | 120,519,168 |
| TAR create | `ouch compress --quiet rust output.tar` | 1.720 s ± 45.4 ms | 1.669 s | 1.790 s | 1.00 | 1.05 | 120,519,168 |
| TAR create | `tar -cvf output.tar rust` | 3.103 s ± 318.1 ms | 2.754 s | 3.593 s | 1.80 | 0.95 | 160,708,096 |
| TAR create | `tar -cf output.tar rust` | 2.782 s ± 64.5 ms | 2.688 s | 2.875 s | 1.62 | 0.98 | 160,708,096 |
| TAR extract | `afc extract input.tar -o output` | 6.446 s ± 361.7 ms | 6.133 s | 7.380 s | 1.78 | 0.98 | 160,708,096 |
| TAR extract | `afc extract input.tar -o output --preserve-metadata` | 9.366 s ± 309.4 ms | 9.096 s | 10.192 s | 2.59 | 0.98 | 160,708,096 |
| TAR extract | `ouch decompress input.tar --dir output` | 4.769 s ± 762.5 ms | 4.220 s | 6.755 s | 1.32 | 0.99 | 160,708,096 |
| TAR extract | `ouch decompress --quiet input.tar --dir output` | 4.637 s ± 273.9 ms | 4.313 s | 5.143 s | 1.28 | 1.01 | 160,708,096 |
| TAR extract | `tar -xv -C output -f input.tar` | 3.647 s ± 201.1 ms | 3.419 s | 4.071 s | 1.01 | 0.96 | 160,708,096 |
| TAR extract | `tar -x -C output -f input.tar` | 3.612 s ± 244.1 ms | 3.291 s | 4.101 s | 1.00 | 0.96 | 160,708,096 |
| TAR.GZ create | `afc create output.tar.gz compiler` | 621.2 ms ± 8.2 ms | 611.4 ms | 633.5 ms | 6.44 | 0.99 | 5,374,435 |
| TAR.GZ create | `ouch compress compiler output.tar.gz` | 96.5 ms ± 2.0 ms | 93.2 ms | 100.3 ms | 1.00 | 3.51 | 5,455,200 |
| TAR.GZ create | `ouch compress --quiet compiler output.tar.gz` | 99.3 ms ± 4.0 ms | 92.6 ms | 114.5 ms | 1.03 | 3.45 | 5,455,200 |
| TAR.GZ create | `tar -cvzf output.tar.gz compiler` | 568.9 ms ± 8.4 ms | 561.2 ms | 588.2 ms | 5.90 | 0.99 | 5,444,035 |
| TAR.GZ create | `tar -czf output.tar.gz compiler` | 556.9 ms ± 11.0 ms | 550.5 ms | 587.6 ms | 5.77 | 1.00 | 5,444,035 |
| TAR.GZ extract | `afc extract input.tar.gz -o output` | 421.8 ms ± 12.5 ms | 407.9 ms | 451.0 ms | 1.67 | 1.12 | 5,444,035 |
| TAR.GZ extract | `afc extract input.tar.gz -o output --preserve-metadata` (a bug, fixed in this pull request by d3d52d570; [below](#metadata-out-of-archive-order)) | 7.454 s ± 19.9 ms | 7.424 s | 7.475 s | 29.51 | 1.07 | 5,444,035 |
| TAR.GZ extract | `ouch decompress input.tar.gz --dir output` | 344.5 ms ± 16.0 ms | 320.2 ms | 369.6 ms | 1.36 | 0.98 | 5,444,035 |
| TAR.GZ extract | `ouch decompress --quiet input.tar.gz --dir output` | 333.4 ms ± 16.4 ms | 318.2 ms | 372.0 ms | 1.32 | 1.00 | 5,444,035 |
| TAR.GZ extract | `tar -xvz -C output -f input.tar.gz` | 266.3 ms ± 17.4 ms | 248.2 ms | 311.8 ms | 1.05 | 0.97 | 5,444,035 |
| TAR.GZ extract | `tar -xz -C output -f input.tar.gz` | 252.6 ms ± 6.1 ms | 242.9 ms | 262.9 ms | 1.00 | 0.98 | 5,444,035 |
| ZIP create | `afc create output.zip compiler` | 630.3 ms ± 12.8 ms | 615.6 ms | 656.7 ms | 2.20 | 0.97 | 6,300,810 |
| ZIP create | `ouch compress compiler output.zip` | 286.9 ms ± 5.8 ms | 280.2 ms | 296.7 ms | 1.00 | 1.02 | 6,315,881 |
| ZIP create | `ouch compress --quiet compiler output.zip` | 289.7 ms ± 4.8 ms | 282.7 ms | 295.4 ms | 1.01 | 1.02 | 6,315,881 |
| ZIP create | `zip output.zip -r compiler` | 406.1 ms ± 7.8 ms | 399.4 ms | 421.8 ms | 1.42 | 1.00 | 6,359,222 |
| ZIP create | `zip -q -r output.zip compiler` | 403.2 ms ± 8.0 ms | 394.5 ms | 417.0 ms | 1.41 | 1.00 | 6,359,222 |
| ZIP extract, under load | `afc extract input.zip -o output` | 1.063 s ± 172.8 ms | 797.6 ms | 1.438 s | 2.70 | 0.73 | 6,359,222 |
| ZIP extract, under load | `afc extract input.zip -o output --preserve-metadata` | 1.220 s ± 396.9 ms | 863.6 ms | 2.178 s | 3.09 | 0.77 | 6,359,222 |
| ZIP extract, under load | `ouch decompress input.zip --dir output` | 448.7 ms ± 317.1 ms | 297.3 ms | 1.606 s | 1.14 | 0.74 | 6,359,222 |
| ZIP extract, under load | `ouch decompress --quiet input.zip --dir output` | 394.5 ms ± 38.5 ms | 328.4 ms | 484.7 ms | 1.00 | 0.97 | 6,359,222 |
| ZIP extract, under load | `unzip input.zip -d output` | 426.6 ms ± 62.6 ms | 365.9 ms | 549.9 ms | 1.08 | 0.92 | 6,359,222 |
| ZIP extract, under load | `unzip -q input.zip -d output` | 544.1 ms ± 151.1 ms | 377.4 ms | 895.0 ms | 1.38 | 0.83 | 6,359,222 |

In short, the fastest row of each tool:

| Case | afc | Fastest ouch | Fastest system tool | afc vs ouch | afc vs system |
| --- | ---: | ---: | ---: | ---: | ---: |
| TAR create | failed round trip | 1.720 s | 2.782 s | | |
| TAR extract | 6.446 s | 4.637 s | 3.612 s | 1.39× | 1.78× |
| TAR.GZ create | 621.2 ms | 96.5 ms | 556.9 ms | 6.44× | 1.12× |
| TAR.GZ extract | 421.8 ms | 333.4 ms | 252.6 ms | 1.26× | 1.67× |
| ZIP create | 630.3 ms | 286.9 ms | 403.2 ms | 2.20× | 1.56× |
| ZIP extract, under load | 1.063 s | 394.5 ms | 426.6 ms | 2.70× | 2.49× |

ZIP extract was timed at a load of 13 to 26 and is less reliable than the
other rows: its standard deviation reaches 70 percent of the mean for ouch.
Its medians of 20 runs are 1.042 s for `afc`, 1.024 s with
`--preserve-metadata`, 345 ms and 382 ms for ouch, and 397 ms and 492 ms for
UnZip; the table gives mean, standard deviation, minimum and maximum. The
median user time varies less: 143 ms for `afc`, 54 to 62 ms for ouch and
140 to 147 ms for UnZip, against a median system time of 625 ms for `afc`
and 242 to 319 ms for the others. The 1-minute load was 24.4 before the
case and 13.0 after it.

## Linux x86_64

A MacBook Air (MacBookAir9,1) with an Intel Core i7-1060NG7 (4 cores, 8
threads, 1.2 GHz base, 3.8 GHz turbo), 16 GB of memory and an APPLE SSD
AP1024N, on AC power with the `powersave` governor. Ubuntu 26.04.1 LTS,
kernel 7.3.8-1-t2-resolute, ext4 on `/`. GNU tar 1.35, gzip 1.14, Info-ZIP
Zip 3.0 and UnZip 6.00 from `/usr/bin`, ouch 0.8.3
(`ouch-x86_64-unknown-linux-gnu.tar.gz`, SHA-256
`f0664cbb3bf8c5c781637da2c8bb86b4561a8709f7e10ddb1188150e68e619a7`),
hyperfine 2.0.0 (`hyperfine-v2.0.0-x86_64-unknown-linux-gnu.tar.gz`,
`ae2beda2ac99c098427e4f755244552daf20e514422889cca6d44421e2d93c87`), Python
3.14.4 for the checks.

`afc` here is not a package. `cargo xtask package --target
x86_64-unknown-linux-gnu --release` stopped because the laptop has no
`pkg-config`, which `glib-sys` of the desktop build needs, and nothing could
be installed there. The CLI was built from the same clean commit with
`cargo build --locked --release --target x86_64-unknown-linux-gnu -p
arcforge-cli` and Rust 1.100.1 (binary SHA-256
`e1282ec20626c74cf1a682f31bac2ab5f72200530e5b5d16015217919ded8619`). The
packager passes the same flags but builds the desktop app in the same Cargo
invocation, so some shared dependencies get more features there; per `cargo
tree -e features`, flate2 gains `default` and `runtime_detection` and
`simd-adler32` gains `std`. The report records the binary as a development
build.

The run started at 09:47 UTC on 2026-12-18. The 1-minute load was 1.9–2.4
before and after each case, most of it from the driver's own checks just
before; no build ran. The laptop's times vary more than those of the Mac's
first five cases: the standard deviation is 9.6 percent of the mean in the
median row and up to 36 percent, against 2.8 and 16 percent on the Mac.

| Case | Command | Mean ± σ | Min | Max | Relative | CPU/wall | Archive bytes |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| TAR create | `afc create output.tar rust` | failed round trip | | | | | 160,706,560 |
| TAR create | `ouch compress rust output.tar` | 880.7 ms ± 162.4 ms | 708.9 ms | 1.298 s | 2.26 | 1.29 | 120,519,168 |
| TAR create | `ouch compress --quiet rust output.tar` | 804.8 ms ± 77.4 ms | 712.4 ms | 952.4 ms | 2.06 | 1.28 | 120,519,168 |
| TAR create | `tar -cvf output.tar rust` | 390.3 ms ± 34.7 ms | 353.9 ms | 472.4 ms | 1.00 | 1.00 | 120,524,800 |
| TAR create | `tar -cf output.tar rust` | 402.3 ms ± 143.1 ms | 309.7 ms | 791.6 ms | 1.03 | 1.00 | 120,524,800 |
| TAR extract | `afc extract input.tar -o output` | 2.630 s ± 239.8 ms | 2.393 s | 3.200 s | 2.74 | 1.00 | 120,524,800 |
| TAR extract | `afc extract input.tar -o output --preserve-metadata` | 3.604 s ± 272.1 ms | 3.398 s | 4.133 s | 3.75 | 1.00 | 120,524,800 |
| TAR extract | `ouch decompress input.tar --dir output` | 2.205 s ± 169.3 ms | 2.017 s | 2.569 s | 2.29 | 1.12 | 120,524,800 |
| TAR extract | `ouch decompress --quiet input.tar --dir output` | 2.124 s ± 175.9 ms | 1.796 s | 2.371 s | 2.21 | 1.11 | 120,524,800 |
| TAR extract | `tar -xv -C output -f input.tar` | 983.7 ms ± 161.8 ms | 848.5 ms | 1.405 s | 1.02 | 1.00 | 120,524,800 |
| TAR extract | `tar -x -C output -f input.tar` | 960.9 ms ± 195.5 ms | 813.9 ms | 1.462 s | 1.00 | 0.99 | 120,524,800 |
| TAR.GZ create | `afc create output.tar.gz compiler` | 1.294 s ± 187.8 ms | 1.150 s | 1.789 s | 7.71 | 0.96 | 5,358,952 |
| TAR.GZ create | `ouch compress compiler output.tar.gz` | 167.8 ms ± 16.1 ms | 136.3 ms | 196.0 ms | 1.00 | 5.75 | 5,451,752 |
| TAR.GZ create | `ouch compress --quiet compiler output.tar.gz` | 180.4 ms ± 20.4 ms | 157.0 ms | 220.8 ms | 1.08 | 5.53 | 5,451,752 |
| TAR.GZ create | `tar -cvzf output.tar.gz compiler` | 804.6 ms ± 184.7 ms | 699.9 ms | 1.315 s | 4.80 | 1.06 | 5,281,917 |
| TAR.GZ create | `tar -czf output.tar.gz compiler` | 784.1 ms ± 47.7 ms | 684.6 ms | 842.7 ms | 4.67 | 1.06 | 5,281,917 |
| TAR.GZ extract | `afc extract input.tar.gz -o output` | 278.7 ms ± 99.5 ms | 209.7 ms | 546.5 ms | 2.17 | 1.35 | 5,281,917 |
| TAR.GZ extract | `afc extract input.tar.gz -o output --preserve-metadata` | 337.2 ms ± 53.4 ms | 285.0 ms | 451.6 ms | 2.62 | 1.27 | 5,281,917 |
| TAR.GZ extract | `ouch decompress input.tar.gz --dir output` | 189.6 ms ± 14.5 ms | 178.0 ms | 219.3 ms | 1.47 | 1.09 | 5,281,917 |
| TAR.GZ extract | `ouch decompress --quiet input.tar.gz --dir output` | 200.7 ms ± 15.7 ms | 170.6 ms | 228.3 ms | 1.56 | 1.08 | 5,281,917 |
| TAR.GZ extract | `tar -xvz -C output -f input.tar.gz` | 128.7 ms ± 14.5 ms | 107.8 ms | 152.8 ms | 1.00 | 1.56 | 5,281,917 |
| TAR.GZ extract | `tar -xz -C output -f input.tar.gz` | 139.7 ms ± 45.4 ms | 100.4 ms | 253.5 ms | 1.09 | 1.55 | 5,281,917 |
| ZIP create | `afc create output.zip compiler` | 1.080 s ± 67.8 ms | 959.8 ms | 1.187 s | 2.17 | 0.91 | 6,300,810 |
| ZIP create | `ouch compress compiler output.zip` | 498.1 ms ± 46.8 ms | 430.8 ms | 579.6 ms | 1.00 | 1.04 | 6,315,881 |
| ZIP create | `ouch compress --quiet compiler output.zip` | 546.3 ms ± 194.0 ms | 432.1 ms | 1.080 s | 1.10 | 1.04 | 6,315,881 |
| ZIP create | `zip output.zip -r compiler` | 759.8 ms ± 46.1 ms | 679.9 ms | 835.5 ms | 1.53 | 1.00 | 6,359,222 |
| ZIP create | `zip -q -r output.zip compiler` | 846.9 ms ± 124.0 ms | 718.9 ms | 1.133 s | 1.70 | 1.00 | 6,359,222 |
| ZIP extract | `afc extract input.zip -o output` | 333.4 ms ± 19.4 ms | 305.9 ms | 361.1 ms | 1.60 | 1.00 | 6,359,222 |
| ZIP extract | `afc extract input.zip -o output --preserve-metadata` | 426.2 ms ± 31.4 ms | 386.9 ms | 482.0 ms | 2.04 | 1.00 | 6,359,222 |
| ZIP extract | `ouch decompress input.zip --dir output` | 208.6 ms ± 14.9 ms | 185.2 ms | 234.7 ms | 1.00 | 1.08 | 6,359,222 |
| ZIP extract | `ouch decompress --quiet input.zip --dir output` | 213.3 ms ± 17.0 ms | 187.1 ms | 243.6 ms | 1.02 | 1.08 | 6,359,222 |
| ZIP extract | `unzip input.zip -d output` | 297.5 ms ± 44.6 ms | 255.5 ms | 410.9 ms | 1.43 | 1.00 | 6,359,222 |
| ZIP extract | `unzip -q input.zip -d output` | 279.6 ms ± 24.3 ms | 251.5 ms | 333.7 ms | 1.34 | 1.00 | 6,359,222 |

In short, the fastest row of each tool:

| Case | afc | Fastest ouch | Fastest system tool | afc vs ouch | afc vs system |
| --- | ---: | ---: | ---: | ---: | ---: |
| TAR create | failed round trip | 804.8 ms | 390.3 ms | | |
| TAR extract | 2.630 s | 2.124 s | 960.9 ms | 1.24× | 2.74× |
| TAR.GZ create | 1.294 s | 167.8 ms | 784.1 ms | 7.71× | 1.65× |
| TAR.GZ extract | 278.7 ms | 189.6 ms | 128.7 ms | 1.47× | 2.17× |
| ZIP create | 1.080 s | 498.1 ms | 759.8 ms | 2.17× | 1.42× |
| ZIP extract | 333.4 ms | 208.6 ms | 279.6 ms | 1.60× | 1.19× |

## Causes

The Linux figures come from `strace -c -f` and GNU time on the laptop. The
Mac has no `strace`, and this work did not use `dtruss`, which needs root
(System Integrity Protection is enabled there). The macOS figures come from
BSD `time -l` and the Time Profiler of `xctrace` 27.2, one run each with
the package's `afc` ([summary](ouch-comparison/macos-arm64/profile.json)).
A share is the percent of the process's 1 ms stack samples that were in a
function or below it. The Mac's 1-minute load was 6.8 to 32 during the
profiles, with other sessions' builds, so the shares say more than the
durations of these runs.

### TAR create

`afc create output.tar rust` exits with success and reports `Skipped 2
inputs`: ArcForge leaves out symbolic links when it creates an archive
(`links_and_special_files` is `unsupported` in its metadata policy). The two
links in `src/tools/clippy/rustc_tools_util` are missing from the archive,
so the row is a failure. That is a difference of function, not of speed.
[Follow-up task 1](#follow-up-tasks) has since made `afc create` store
them as links.

Timed apart from the comparison with the same hyperfine settings, it took
2.079 s ± 92.8 ms (1.953–2.192 s, 10 runs) on the laptop
([raw](ouch-comparison/linux-x86_64/afc-tar-create.json)), against 390 ms
for `tar -cvf` and 805 ms for ouch. The profile shows where the time goes:

- **Read-back.** `afc test` of the archive `afc` wrote takes 881 ms on the
  laptop ([raw](ouch-comparison/linux-x86_64/afc-read-steps.json)), about
  40 percent of the create. The read-back reads the archive one 512-byte
  header block at a time: the create makes 427,042 reads for 301,659,687
  bytes, 158,132 of them for 512 bytes and 70,865 each for 30 and 482.
- **PAX headers.** Every entry gets an extended header, so the archive is
  160,706,560 bytes against 120,524,800 for GNU tar: a third more to write,
  flush and read back.
- **Syscalls per entry.** 881,542 syscalls for 39,522 entries, 22.3 per
  entry, against 6.8 for GNU tar. For each file `afc` checks every ancestor
  folder with `statx` on its absolute path, opens the parent folder by its
  absolute path, checks the file before opening it, after opening it and
  after reading it, and reads one byte past its end to see that it did not
  grow. The input tree is also walked once before writing, to plan the
  archive. That is 4.1 `statx`, 2.2 folder opens and 10.8 reads per entry.
- **Flushes.** Three `fsync` calls took 191 ms: the session journal, the
  archive (145 ms) and the folder.
- **Memory.** 120 MiB peak, against 3.4 MiB for GNU tar and 11 MiB for
  ouch.

On the Mac the failed row was timed the same way after the profiles, at a
load of 7 to 9: 2.576 s ± 151.5 ms (2.360–2.790 s, 10 runs;
[raw](ouch-comparison/macos-arm64/afc-tar-create.json)), against 1.720 s
for ouch and 2.782 s for `tar -cf`, which also writes a PAX header per
entry, for the extended attribute. The system time is 1.918 s for `afc`,
1.643 s for ouch and 2.395 s for `tar`; the user time 528 ms, 158 ms and
340 ms. 80 percent of `afc`'s samples are in the kernel. Opening the input
files takes 48 percent (`open_input`): 18 percent in `open` with a path
and 25 percent in `openat`. The planning walk takes 15 percent and the
read-back 19 percent; `afc test` of the archive takes 420 ms
([raw](ouch-comparison/macos-arm64/afc-read-steps.json)). Peak RSS is
130 MiB against 4.5 MiB for ouch.

### TAR extract

`afc` took 2.630 s on the laptop, against 961 ms for `tar -x` (2.74×) and
2.124 s for ouch (1.24×). With `--preserve-metadata`, the comparable row,
3.604 s.

- **Index before extracting.** Opening the TAR reads all 39,522 headers
  first. `afc list input.tar` alone takes 466 ms, 388 ms of it user time,
  and 89 MiB; the extraction peaks at 101 MiB.
- **Syscalls per entry.** 1,400,550 syscalls, 35.4 per entry, against 4.6
  for GNU tar. For each entry `afc` opens the working folder by its
  absolute path and checks it, opens the destination folder and checks it,
  walks every component of the entry's path with `openat2` and
  `RESOLVE_BENEATH` from the destination root, checks free space with
  `fstatfs`, and seeks back to read the entry's header again before its
  data, so it reads 131,158,497 bytes from the 120,524,800-byte archive in
  116,628 reads. That is 12.3 `close`, 7.4 `openat2`, 3.9 `fcntl`, 3.0
  `statx` and 2.9 `lseek` per entry; system time is 1.66 s against 0.87 s
  for GNU tar.
- **Metadata.** `--preserve-metadata` adds 0.97 s and 21 syscalls per
  entry, 2,241,574 in all.

ouch's own gap to `tar` is in system time too: 607,504 `readlink` calls,
15.4 per entry.

On the Mac `afc` took 6.446 s, against 3.612 s for `tar -x` (1.78×) and
4.637 s for ouch (1.39×). The gap is in system time: 5.761 s against
3.209 s for `tar` and 4.323 s for ouch; the user time is 534 ms. 92 percent
of the samples are in the kernel and 60 percent in `openat`. Half of
those, 30.7 percent of all samples, open the destination's folders again
for each entry (`open_search_directory`), and another 8.2 percent are
`open` calls with a path for each entry: together about 2.4 s of the
6.4 s, close to the 2.55 s of system time over `tar`. Reading the index
(`open_presented`) takes 4.4 percent. `afc list input.tar` alone takes
326 ms, and 30 percent of its samples format each entry's raw name as
hexadecimal, twice, with one `format!` call per byte (`hex` in
`crates/core/src/archive/tar/entries.rs`).

With `--preserve-metadata` (9.366 s) each folder is made through a staging
folder: `create_output_directory` takes 14.8 percent of the samples, in
`mkdirat`, `renameatx_np`, `renameat` and `unlinkat`, and setting modes and
times (`fchmod`, `fsetattrlist`) another 8.7 percent.

### TAR.GZ create

`afc` took 1.294 s on the laptop, against 168 ms for ouch (7.71×) and 784
ms for `tar -czf` (1.65×).

- **One thread.** CPU/wall is 0.96 for `afc`. ouch compresses with gzp on
  all 8 logical CPUs (CPU/wall 5.75); GNU tar runs `gzip` as a second
  process (1.06).
- **Compression and read-back on the same core.** `afc` uses 1.19 s of user
  time against 0.78 s for GNU tar and `gzip` together. The read-back alone,
  `afc test` of the same archive, takes 185 ms.
- **Flushes.** Three `fsync` calls, 78 ms.

The archive is 5,358,952 bytes, between GNU tar's 5,281,917 and ouch's
5,451,752.

On the Mac `afc` took 621.2 ms, against 96.5 ms for ouch (6.44×) and
556.9 ms for `tar -czf` (1.12×). ouch used 3.51 cores, `afc` and `tar` one.
Deflate with miniz_oxide takes 57 percent of `afc`'s samples, the
read-back's decode 16 percent (`afc test` of the archive takes 122 ms),
opening the inputs 12 percent and the planning walk 5 percent. `afc`'s
archive is 5,374,435 bytes, ouch's 5,455,200 and `tar`'s 5,444,035, with
its attribute headers.

### TAR.GZ extract

`afc` took 279 ms on the laptop, against 129 ms for `tar -xvz` (2.17×) and
190 ms for ouch (1.47×).

- **Two passes over the stream.** The extraction reads 10,696,654 bytes
  from the 5,281,917-byte archive: it decodes the whole gzip stream once to
  index the entries (`afc list input.tar.gz` alone takes 103 ms, nearly all
  user time) and again to extract them.
- **Syscalls per entry.** 26.7 per entry (66,334 in all) against 6.5 for
  GNU tar, from the same per-entry folder walk and checks as the TAR.
- **Metadata out of archive order (a bug, fixed in this pull request by
  d3d52d570).** See [below](#metadata-out-of-archive-order).

On the Mac `afc` took 421.8 ms, against 252.6 ms for `tar -xz` (1.67×) and
333.4 ms for ouch (1.26×). Half of the samples are in `openat`, 28 percent
of all of them in the per-entry folder walk. The gzip stream is decoded on
a second thread (CPU/wall 1.12), 21 percent of the samples;
`afc list input.tar.gz` alone takes 75 ms of decoding before the
extraction decodes the stream again. With `--preserve-metadata` it took
7.454 s, the bug described next.

#### Metadata out of archive order

With efa0c12f, `afc extract input.tar.gz -o output --preserve-metadata`
took 7.454 s ± 19.9 ms on the Mac, 7.031 s of it user time, against 421.8 ms
without `--preserve-metadata`. The archive is the one macOS `tar` made for
the timed run: `COPYFILE_DISABLE=1 tar -czf input.tar.gz compiler` with
`LC_ALL=C` and `PATH=/usr/bin:/bin`, run by the driver in its work folder on
the `compiler` folder of Rust 1.65.0, whose files carry the
`com.apple.provenance` attribute. It is 5,444,035 bytes, SHA-256
`2c3dfebc93fe76a98fc1a3821ca3c5d61ade430c6106e99ff2eaaf20d7a3aa9b`, and holds
the same tree as the input (inventory `e6994938…f9441796eb4744f8ed40dcf6b863`).

macOS `tar` lists the subfolders of a folder together with its files and
writes their contents later. With `--preserve-metadata`, `afc` sorted the
entries by subtree and placed sibling folders by their own entries, which
moved 2,485 of the 2,487 entries and made 234 steps backward. It also read
each folder entry from the stream to check its header records after its
subfolders' contents. Each step backward in a gzip stream decodes it again
from the start. On the laptop the same archive took 10.48 s against 208 ms
without `--preserve-metadata`, and one traced run read 742,385,913 bytes from
the 5,444,035-byte file with 195 seeks back to its start
([raw](ouch-comparison/linux-x86_64/metadata-order.json)). GNU tar's archive
is already in subtree order and was not affected (337 ms).

d3d52d570, in the same pull request, places a folder by the first entry other than
a folder that it holds, and has the compressed TAR check the headers of the
folders and links an extraction announces as the stream passes them. A
release CLI built from it (`cargo build --locked --release -p arcforge-cli`)
extracted the same archive with the same tree, times and modes, checked by
the same reader as the comparison. The two builds were timed side by side
with the same hyperfine settings:

| Host | Build | Command | Mean ± σ | Median | User |
| --- | --- | --- | ---: | ---: | ---: |
| macOS | efa0c12f package | `afc extract input.tar.gz -o output --preserve-metadata` | 13.944 s ± 6.172 s | 10.005 s | 8.186 s |
| macOS | d3d52d570 | `afc extract input.tar.gz -o output --preserve-metadata` | 1.187 s ± 299.6 ms | 1.091 s | 198.6 ms |
| macOS | d3d52d570 | `afc extract input.tar.gz -o output` | 1.585 s ± 559.1 ms | 1.512 s | 203.9 ms |
| Linux | efa0c12f | `afc extract macos-tar.tar.gz -o output --preserve-metadata` | 10.855 s ± 396.6 ms | 10.877 s | 10.896 s |
| Linux | d3d52d570 | `afc extract macos-tar.tar.gz -o output --preserve-metadata` | 339.0 ms ± 28.7 ms | 346.3 ms | 254.3 ms |
| Linux | d3d52d570 | `afc extract macos-tar.tar.gz -o output` | 249.5 ms ± 13.1 ms | 253.1 ms | 230.0 ms |
| Linux | efa0c12f | `afc extract input.tar.gz -o output --preserve-metadata` (GNU tar) | 267.8 ms ± 13.8 ms | 266.3 ms | 188.5 ms |
| Linux | d3d52d570 | `afc extract input.tar.gz -o output --preserve-metadata` (GNU tar) | 281.3 ms ± 16.1 ms | 276.4 ms | 205.1 ms |

The Mac was busy during this run (load 24 to 40 with `cargo` and `rustc`
of other sessions), so its wall times spread widely; user time shows the
change, 8.186 s to 0.199 s. The laptop's load was 1.1 to 1.9; there the
time went from 10.855 s to 339.0 ms, 90 ms more than the fixed build needs
without `--preserve-metadata`. On GNU tar's archive the two builds differ
by less than one standard deviation.

Both builds gave every entry of the macOS archive its time and mode on both
hosts. From GNU tar's archive on the laptop, both builds restored the times,
and files stored as 0664 became 0644 and folders 0775 became 0755. That
follows the documented rule that `--preserve-metadata` restores only safe
permissions and strips group and other write
([restoring extraction metadata](../zip-browser.md#restoring-extraction-metadata)). Raw:
[macOS](ouch-comparison/macos-arm64/metadata-fix.json),
[Linux](ouch-comparison/linux-x86_64/metadata-fix.json).

To rerun it, extract the archive with each build from a folder that holds
it, with `HOME` and `TMPDIR` set to that folder:

```sh
hyperfine --warmup 4 --shell none --prepare 'rm -rf output' \
    './afc extract input.tar.gz -o output --preserve-metadata'
```

The archive is not committed. To make one like it, run the driver on macOS
with `--case tar.gz-extract --keep-inputs`: its `work/input.tar.gz` is made
the same way and differs only in the time in the gzip header.


### ZIP create

`afc` took 1.080 s on the laptop, against 498 ms for ouch (2.17×) and 760 ms
for `zip -r` (1.42×).

- **Deflate.** `afc` uses 859 ms of user time, ouch 453 ms and Info-ZIP
  713 ms, all at level 6 on one core. ouch's zip and flate2 use zlib-rs;
  ArcForge's flate2 uses miniz_oxide.
- **Read-back.** `afc test` of the ZIP `afc` wrote takes 197 ms.
- **Flushes.** Three `fsync` calls, 77 ms.
- **Syscalls in the read-back.** 153,909 syscalls against 32,354 for ouch
  and 34,186 for Info-ZIP, 62 per entry against 13. Most come after the
  archive is flushed: 26,669 reads and 26,718 seeks, because each local
  header is read in three small reads (the fixed part, the name, the extra
  field) and the headers are read more than once; and 9,970 opens of the
  archive by its absolute path with 29,934 `statx`, 4 opens per entry, to
  confirm that it is still the same file.

On the Mac `afc` took 630.3 ms, against 286.9 ms for ouch (2.20×) and
403.2 ms for `zip -q -r` (1.56×). Deflate takes 43 percent of `afc`'s
samples. The read-back takes 32 percent, and most of it is not reading:
15 percent of all samples are `open` calls that open the archive again by
its path to confirm that it is the same file (`open_for_reading`). Opening
the inputs takes 12 percent. `afc test` of the ZIP takes 233 ms, 139 ms of
it system time. The user time is 377 ms against 207 ms for ouch and 342 ms
for Info-ZIP.

### ZIP extract

`afc` took 333 ms on the laptop, against 209 ms for ouch (1.60×) and 280 ms
for `unzip -q` (1.19×); with `--preserve-metadata`, 426 ms.

- **Syscalls per entry.** 184,815 syscalls, 74 per entry, against 22.7 for
  ouch and 12.5 for UnZip: 15 `statx`, 14.5 `close` and 11.9 `fcntl` per
  entry, from the same folder walk and checks as the TAR.
- **Inflate is not the gap.** `afc`'s user time is 167 ms, UnZip's 193 ms;
  `afc`'s system time is 166 ms against UnZip's 86 ms.

On the Mac this row was timed under load ([above](#macos-arm64)). One run
of each during the profiles took 0.72 s for `afc`, 0.30 s for ouch and
0.45 s for `unzip -q`. Opening the archive again by its path to confirm
its identity takes 20 percent of `afc`'s samples (`check_source_identity`),
the per-entry folder walk 18 percent and inflate 7 percent. `afc test
input.zip` takes 231 ms, against 29 ms for `afc list input.zip`.

## Follow-up tasks

Each task names the measurement that should change. None of them changes
what ArcForge checks; they change how often it checks the same thing.

1. **Store symbolic links in created TAR and ZIP archives.** Done after
   these measurements: `afc create` now stores a link as a link in a ZIP or
   TAR and names, in the review and after the save, each link whose target
   leads out of the archive
   ([links in created archives](../zip-browser.md#links-in-created-archives)).
   The tables above are for `efa0c12f`, before the change; the TAR create
   row passes its round trip when this page is measured again.
2. **Walk the destination once per extraction, not once per entry.** For
   every entry `afc extract` opens and checks the working folder and the
   destination again, then opens every folder of the entry's path from the
   destination root. Keep the destination's verified handle and the handles
   of folders it created for the whole extraction, and open only the last
   component of each entry under its parent's handle, still with
   `RESOLVE_BENEATH` and `O_NOFOLLOW`. On the Mac the walk and the
   per-entry `open` calls take 39 percent of the TAR extraction's samples.
   Done when `strace -c -f` of the TAR extract on Linux shows fewer than 12
   syscalls per entry (35.4 now) and the extraction safety tests pass.
3. **Extract a TAR in one pass.** Opening a TAR reads all headers into an
   index (466 ms and 89 MiB for 39,522 entries), and extraction then seeks
   back and reads each header again before its data. When the whole archive
   is extracted, stream the entries in order, or keep the header bytes in
   the index. For TAR.GZ, extract while decoding instead of decoding the
   stream twice. The index also formats each raw name as hexadecimal twice,
   with one `format!` call per byte: 30 percent of `afc list input.tar` on
   the Mac. Done when TAR extract's peak RSS is below 20 MiB and a TAR.GZ
   extraction decodes the stream once.
4. **Read back a created archive with large reads and one identity
   check.** The read-back of a created TAR reads one 512-byte header block
   per call (427,042 reads for one create), and the read-back of a ZIP
   reads each local header in three small reads and opens the archive by its
   path 4 times per entry to confirm its identity. Read through a buffer of
   at least 64 KiB and confirm the identity once per pass, on the handle that
   is read. ZIP extraction makes the same check for each entry. On the Mac
   these opens are 15 percent of the ZIP create's samples and 20 percent of
   the ZIP extraction's. Done when `afc test` of the 160 MB TAR takes less
   than half of its 881 ms on the laptop and the ZIP create makes fewer than
   20 syscalls per entry. Done on the `perf/extraction` branch
   ([creating an archive](#creating-an-archive)): the test takes 403 and
   412 ms, and the ZIP create makes 17.8 syscalls per entry.
5. **Compress TAR.GZ on more than one core.** ouch's gzp compresses blocks
   in parallel (5.75 cores); its output, which Python's `gzip` module reads,
   is 1.7 percent larger than ArcForge's. Measure a parallel gzip writer at
   level 6 for size and time, with output that any gzip reader accepts.
   Done after these measurements: ArcForge compresses gzip in blocks on
   several threads ([gzip on several threads](#gzip-on-several-threads)).
6. **Measure a zlib-rs Deflate backend.** At the same level, ArcForge's
   flate2 with miniz_oxide needs 859 ms of user time for the ZIP of
   `compiler`, ouch's zlib-rs 453 ms. Compare size and time of both backends
   on this tree and the compression corpus before changing it; a new backend
   is a dependency and license change. Done after these measurements:
   ArcForge's flate2 uses zlib-rs ([Deflate on zlib-rs](#deflate-on-zlib-rs)).
7. **Open each input folder once in create.** For every file `afc create`
   checks each ancestor folder by its absolute path and opens the parent
   folder by its absolute path (4.1 `statx` and 2.2 opens per entry). Keep
   the folder handles from the planning walk. Done when `strace -c -f` of the
   TAR create shows fewer than 10 syscalls per entry (22.3 now). Done on
   the `perf/extraction` branch ([creating an archive](#creating-an-archive)):
   9.0 per entry. The writer keeps one handle per level of the current path
   rather than every folder of the plan, which for `rust` would be 2,716
   descriptors.
8. **Decide when a TAR entry needs a PAX header.** Every entry gets one, so
   the TAR of `rust` is 33 percent larger than GNU tar's and takes longer to
   write, flush and read back. Write the extended header only for what the
   ustar header cannot hold, and decide whether sub-second times are worth
   a third more size by default. Done on the `perf/extraction` branch
   ([creating an archive](#creating-an-archive)): times are whole seconds
   unless a member needs an extended header for another reason, and the
   TAR of `rust` is 0.2 percent smaller than GNU tar's.

## After the speed work

Four changes on the `perf/extraction` branch take up follow-up tasks 2 and
3 for TAR; [creating an archive](#creating-an-archive) covers tasks 4, 7
and 8:

- [#872](https://github.com/stokaro/arcforge/issues/872), 1f62a60e2:
  the TAR index encodes each raw name as hexadecimal once, with a lookup
  table, instead of twice with one `format!` call per byte.
- [#871](https://github.com/stokaro/arcforge/issues/871), 80080e0f8: an
  extraction reads a raw TAR forward, in positional reads of up to 256 KiB
  over each run of requested members stored one after another, instead of
  a seek and two reads per member. Every header is still checked against
  the index. A review found that a header was then checked from bytes read
  up to 256 KiB earlier, so a header changed in the file after that read
  went unseen; since f1f22486c each member's header and data are read in
  one positional read at the member's start.
- [#870](https://github.com/stokaro/arcforge/issues/870), cda60d366: the
  folder of each entry opens with one `openat2` (`RESOLVE_BENEATH`,
  `RESOLVE_NO_SYMLINKS`) on Linux or `openat` with `O_NOFOLLOW_ANY` on
  macOS, still from the destination's handle for every entry; the
  destination check before each entry is one or two `stat` calls; a new
  file is created before its name is looked up; and free space is asked of
  the folder's handle instead of a duplicate of the file's. Other systems,
  and any path the single call refuses, take the component walk as before.
- [#871](https://github.com/stokaro/arcforge/issues/871), 236aa7e97:
  `afc extract ARCHIVE -o NEW` of a whole TAR, raw or compressed, reads the
  archive once and writes each entry as it arrives, without the listing
  first ([TAR](../tar.md#extract-all-into-a-new-folder)).

The inputs are made the same way as above from the same `rust` and
`compiler` trees: the TAR of `rust` (39,522 entries) and the TAR.GZ of
`compiler` (2,487 entries), written by GNU tar on Linux and by macOS `tar`
with `COPYFILE_DISABLE=1` on the Mac. `afc` is a development build of each
commit, `cargo build --locked --release -p arcforge-cli` with Rust 1.100.1,
not a package. Each row ran under hyperfine 2.0.0 with `-N --warmup 4` (at
least 10 runs) and `--prepare 'rm -rf output'`, in two rounds, with the
builds interleaved in each round; a cell gives both rounds' means.
Syscalls are from `strace -c -f` of one more run. ouch was not run again.

### Linux x86_64

The same laptop as above, on 2026-12-19 between 00:46 and 00:59 local
time, at a 1-minute load of 1.4 to 2.4 (k3s and other services; no build
ran). c458ac5c1 is the branch point, before the three changes.

| Command | c458ac5c1 | 80080e0f8 (#872, #871) | cda60d366 (#870) |
| --- | ---: | ---: | ---: |
| `afc extract input.tar -o output` | 2.655 / 2.786 s | 2.423 / 2.435 s | 1.810 / 1.898 s |
| user / system time | 1.02 / 1.63 s, 0.99 / 1.79 s | 0.77 / 1.65 s, 0.76 / 1.67 s | 0.64 / 1.17 s, 0.67 / 1.22 s |
| `afc extract input.tar -o output --preserve-metadata` | 3.621 / 3.774 s | 3.418 / 3.490 s | 2.725 / 2.717 s |
| `afc extract input.tar.gz -o output` | 289.8 / 249.1 ms | 243.5 / 243.7 ms | 216.1 / 216.0 ms |
| `afc extract input.tar.gz -o output --preserve-metadata` | 353.1 / 348.4 ms | 351.6 / 308.2 ms | 314.0 / 293.7 ms |

| Extraction | Syscalls per entry before | After |
| --- | ---: | ---: |
| TAR | 35.4 (1,400,558) | 9.1 (357,695) |
| TAR, `--preserve-metadata` | 56.7 (2,241,556) | 24.7 (975,895) |
| TAR.GZ | 26.7 (66,333) | 8.9 (22,122) |
| TAR.GZ, `--preserve-metadata` | 52.2 (129,873) | 28.0 (69,635) |

For the TAR, #871 alone replaced 116,648 `read` and 115,814 `lseek` calls
with 40,548 `pread64` and 3 `lseek` (1,208,911 syscalls in all); about
39,500 of those reads are the open's, one per header. The extraction now
reads 141,043,394 bytes of the 120,524,800-byte archive instead of
131,158,497: it reads whole runs, padding included, and the open reads the
headers. On its own it did not change the wall time beyond the noise
(2.39 and 2.54 s before, 2.41 and 2.46 s after, in a separate session at a
load of 2.4 to 2.8). After #870 the TAR extraction makes 2 `openat2`, 2
`statx`, 2 `close`, about 1 `write`, 1 `pread64` and 1 `fstatfs` per entry.
Reading each member at its start (f1f22486c) takes one `pread64` per member
again: e2abfc0fb makes 396,505 syscalls for the TAR (10.0 per entry), with
79,623 `pread64` and the same 141,042,370 bytes read, and took 1.792 and
1.926 s in the session below, within the noise of the 1.810 and 1.898 s
above.

`afc list input.tar` alone, before and after #872 in a session of its own
at a load of 2.3 to 2.6 with 20 runs: 482.7 and 490.1 ms before, 280.9
and 267.4 ms after; user time 398.7 and 404.0 ms before, 191.9 and 187.2
ms after; 3.20 G instructions before, 1.08 G after.

GNU tar, timed right after the rows above with `--prepare 'rm -rf output;
mkdir output'`: `tar -x -C output -f input.tar` 824.1 and 873.5 ms, `tar
-xz -C output -f input.tar.gz` 110.9 and 148.2 ms.

### macOS arm64

The same Mac as above, on 2026-12-19 between 00:59 and 01:10 local time, at
a 1-minute load of 12 to 33 from other sessions' builds. At that load the
wall times vary too much to compare (the standard deviation was up to half
the mean), so the table gives user plus system time. The TAR
rows ran with `--warmup 1 --runs 6`, the TAR.GZ rows with `--warmup 3
--runs 15`.

| Command | c458ac5c1 | 1f62a60e2 (#872) | cda60d366 (#870, with #871) |
| --- | ---: | ---: | ---: |
| `afc extract input.tar -o output` | 8.69 / 8.14 s | 7.17 / 6.62 s | 4.02 / 3.65 s |
| `afc extract input.tar.gz -o output` | 627 / 503 ms | 548 / 494 ms | 451 / 353 ms |

`afc list input.tar` before and after #872, at a load of 18 to 21 with 20
runs: user time 265.9 and 304.3 ms before, 107.3 and 142.2 ms after; 5.07
G instructions before, 2.48 G after. In the Time Profiler the name
formatting took 25 percent of the samples before and is no longer among the
top frames; reading the 39,522 headers, one 512-byte `read` each, is now
half of them.

### Extract All as the archive is read

The owner chose to write a whole TAR into a new folder as it is read
(#871). The same laptop, on 2026-12-19 between 10:47 and 11:16 local time,
at a 1-minute load of 1.4 to 2.0 with no build running. e2abfc0fb lists the
archive and then extracts; ede079a4b streams; b5f955bcb is ede079a4b with
the fixes of a review: a later entry with an earlier entry's path is
checked before the earlier output goes, and the report's lists are settled
once at the end. The inputs were made again from the same trees:
`input.tar` of 120,524,800 bytes and `input.tar.gz` of 5,282,265 bytes.
hyperfine as above, two rounds with the three builds in each; a cell gives
both rounds' means. Peak memory is hyperfine's mean peak resident set;
single runs under `/usr/bin/time -v` gave 98,400 and 98,744 KiB,
29,560 and 29,504 KiB, and 32,340 and 32,244 KiB for the TAR, and 21,948
and 21,908 KiB, 16,368 and 15,880 KiB, and 18,800 and 18,884 KiB for the
TAR.GZ. Bytes read are what `read` and `pread64` returned on the archive's
descriptor under `strace -f -y`.

| Command | e2abfc0fb | ede079a4b | b5f955bcb |
| --- | ---: | ---: | ---: |
| `afc extract input.tar -o output` | 2.072 / 1.991 s | 1.736 / 1.815 s | 1.682 / 1.789 s |
| user / system time | 0.71 / 1.36 s, 0.67 / 1.31 s | 0.50 / 1.23 s, 0.51 / 1.30 s | 0.49 / 1.19 s, 0.52 / 1.27 s |
| peak memory | 96.2 / 96.2 MiB | 28.4 / 28.6 MiB | 31.3 / 31.5 MiB |
| `afc extract input.tar -o output --preserve-metadata` | 2.831 / 2.967 s | 2.522 / 2.605 s | 2.484 / 2.568 s |
| `afc extract input.tar.gz -o output` | 242.0 / 230.0 ms | 130.1 / 135.6 ms | 140.9 / 136.7 ms |
| user / system time | 226 / 102 ms, 216 / 95 ms | 117 / 90 ms, 120 / 96 ms | 127 / 98 ms, 120 / 97 ms |
| peak memory | 21.4 / 21.5 MiB | 15.7 / 15.8 MiB | 18.1 / 18.0 MiB |
| `afc extract input.tar.gz -o output --preserve-metadata` | 373.3 / 298.9 ms | 190.9 / 241.2 ms | 194.5 / 273.5 ms |

The TAR.GZ medians of the two streamed builds are 131.6 and 133.9 ms
before the fixes and 131.9 and 132.9 ms after. Three rounds had outliers:
the first of e2abfc0fb with metadata (standard deviation 142 ms, median
288.1 ms) and the second with metadata of both streamed builds (82 and
113 ms, medians 213.3 and 213.0 ms). An earlier session on the same
laptop, with the inputs made then, gave 1.792 and 1.926 s for e2abfc0fb
and 1.617 and 1.629 s for the first streamed commit, 236aa7e97, for the
TAR, and 216.3 and 269.2 ms and 156.4 and 125.1 ms for the TAR.GZ.

The fixes leave the time where it was and add about 2.9 MiB to the peak,
the same for both inputs. Most of it is pages of the program file: the
one-file extraction's floor rose from 14.2 and 14.7 MiB to 16.5 and
16.8 MiB, and one second into the TAR extraction the program's own
mappings held 11.4 and 11.5 MiB instead of 8.7 and 9.0 MiB, while the
anonymous memory differed by 0.7 to 0.9 MiB, about 20 bytes for each of
the 39,522 entries. Instructions went from 1.53 G to 1.54 G for the TAR
and stayed at 0.43 G for the TAR.GZ, against 2.51 G and 0.85 G for
e2abfc0fb.

| Extraction | Read from the archive, e2abfc0fb | Streamed, both builds |
| --- | ---: | ---: |
| TAR | 141,042,370 bytes in 79,626 reads | 120,526,530 bytes in 476 reads |
| TAR.GZ | 10,697,350 bytes in 183 reads | 5,415,085 bytes in 101 reads |

The extraction from the opened TAR.GZ reads the file twice, once to list
and once to write; the streamed one reads it once, and the 132,820 bytes
past the file's length are the format detection's own reads of its start
and end. So the TAR inside is decoded once; a unit test checks that the
decoded bytes equal the TAR's length.

The TAR's memory above the floor is the table of output paths, about 390
bytes for each of 39,522, which the collision, replacement and link rules
need until the last entry. The TAR extraction makes 346,377 syscalls after
the fixes, 346,362 before them and 396,505 for e2abfc0fb (8.8 per entry
instead of 10.0), with one `statx` more per entry for the identity of each
file written, which a later entry of the same name or a hard link checks;
the TAR.GZ makes 22,389 to 22,417 instead of 22,134 to 22,139.

The review measured archives where many entries replace one another or
wait for their items. Before the fixes each replacement filtered the
report's lists and each new path searched the waiting macOS metadata, so
the work grew with the square of the count. Means of the same session, two
rounds; user time in parentheses:

| Archive | e2abfc0fb | ede079a4b | b5f955bcb |
| --- | ---: | ---: | ---: |
| 100,000 FIFOs named `p`, gzip, 269,938 bytes | 0.35 / 0.51 s (0.28 / 0.42 s) | 6.63 / 7.46 s (6.43 / 7.24 s) | 0.41 / 0.45 s (0.26 / 0.29 s) |
| 300,000 FIFOs named `p`, gzip, 807,950 bytes | 2.08 / 2.16 s (1.79 / 1.87 s) | 110.86 / 111.13 s (109.68 / 109.94 s) | 1.81 / 1.66 s (1.18 / 1.08 s) |
| 30,000 `._wN` members, then 30,000 files `wN` | 1.83 / 1.97 s (0.63 / 0.66 s) | 11.90 / 11.87 s (10.23 / 10.12 s) | 1.92 / 1.92 s (0.56 / 0.55 s) |

Tripling the FIFOs multiplied the streamed time by 15 to 17 before the
fixes and by 3.7 to 4.4 after; the peaks after are 33.4, 69.9 and 77.1 MiB,
against 181.7, 418.8 and 125.6 MiB for the opened archive. The builds write
the same tree from each archive (the 300,000 FIFOs compared for e2abfc0fb
and b5f955bcb only), and from `input.tar` and `input.tar.gz`. A unit test bounds the bookkeeping of
replacing and waiting entries to a fixed number of visits per entry.

### Deflate on zlib-rs

Follow-up task 6 ([#875](https://github.com/stokaro/arcforge/issues/875)).
flate2 1.1.11 compresses and decompresses Deflate with miniz_oxide 0.9.1,
ArcForge's backend until now, or with zlib-rs 0.6.9, the Rust port of zlib
that ouch uses. 39cd4a288 moves ArcForge to zlib-rs, with runtime CPU
detection, for ZIP, gzip, zlib and MSZIP alike.

`research/deflate-backends` times the codec alone, with its input in
memory. Each build compresses every file of a folder on its own with raw
Deflate, as ZIP does, and the folder's TAR as one gzip stream written in
64 KiB pieces, at levels 1 to 9, then decompresses each result and compares
it with its input. Times are the process's CPU time from `getrusage`, the
median of three runs. Each host ran two rounds with the builds taking
turns; a cell gives the lower of the two rounds' medians, and the raw
files keep both. The inputs are the `compiler` tree (2,163 files of
23,015,556 bytes; its TAR from `afc create` is 27,402,240 bytes) and the
compression corpus of [archive compression](archive-compression.md) (36
files of 10,518,528 bytes, mostly random data with runs shared between
files; its TAR is 10,588,160 bytes). The Mac ran on 2026-12-19 from 11:57
to 12:02 local time at a 1-minute load of 33 to 74 from other sessions'
builds. The laptop ran from 12:08 to 12:15 while its load rose from 5.5 to
70 with other work on the shared machine; the CPU times of the two rounds
there stay within about 20 percent of each other.

The sizes are the same on both hosts:

| Level | `compiler`, each file: miniz_oxide | zlib-rs | Change | `compiler` TAR as gzip: miniz_oxide | zlib-rs | Change |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 7,573,498 | 8,396,142 | +10.86 % | 7,594,907 | 8,097,077 | +6.61 % |
| 2 | 6,417,383 | 6,506,420 | +1.39 % | 6,146,557 | 6,264,048 | +1.91 % |
| 3 | 5,992,101 | 6,102,952 | +1.85 % | 5,583,979 | 5,758,343 | +3.12 % |
| 4 | 5,922,679 | 5,941,510 | +0.32 % | 5,532,085 | 5,552,001 | +0.36 % |
| 5 | 5,859,031 | 5,827,814 | -0.53 % | 5,441,472 | 5,402,232 | -0.72 % |
| 6 | 5,801,348 | 5,808,444 | +0.12 % | 5,352,396 | 5,370,988 | +0.35 % |
| 7 | 5,791,423 | 5,778,728 | -0.22 % | 5,339,634 | 5,341,554 | +0.04 % |
| 8 | 5,785,523 | 5,765,662 | -0.34 % | 5,332,759 | 5,324,141 | -0.16 % |
| 9 | 5,782,879 | 5,783,682 | +0.01 % | 5,329,571 | 5,316,309 | -0.25 % |

| Level | Corpus, each file: miniz_oxide | zlib-rs | Change | Corpus TAR as gzip: miniz_oxide | zlib-rs | Change |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 8,457,347 | 8,909,736 | +5.35 % | 8,464,957 | 8,915,815 | +5.33 % |
| 2 | 8,442,568 | 8,448,778 | +0.07 % | 8,449,447 | 8,455,828 | +0.08 % |
| 3 | 8,442,568 | 8,448,778 | +0.07 % | 8,449,164 | 8,455,731 | +0.08 % |
| 4 | 8,442,568 | 8,448,778 | +0.07 % | 8,449,035 | 8,455,392 | +0.08 % |
| 5 | 8,442,568 | 8,448,778 | +0.07 % | 8,448,893 | 8,455,185 | +0.07 % |
| 6 | 8,442,568 | 8,448,778 | +0.07 % | 8,448,878 | 8,455,161 | +0.07 % |
| 7 | 8,442,568 | 8,441,278 | -0.02 % | 8,448,859 | 8,447,810 | -0.01 % |
| 8 | 8,442,568 | 8,441,278 | -0.02 % | 8,449,010 | 8,447,725 | -0.02 % |
| 9 | 8,442,568 | 8,441,475 | -0.01 % | 8,449,012 | 8,447,841 | -0.01 % |

CPU time in ms, miniz_oxide → zlib-rs, on the Mac:

| Level | `compiler`: compress each file | compress the TAR | decompress each file | decompress the TAR | Corpus: compress each file | compress the TAR | decompress each file | decompress the TAR |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 108 → 87.3 | 88.8 → 61.7 | 72.9 → 35.3 | 67.5 → 28.7 | 23.7 → 70.5 | 27.1 → 81.8 | 18.3 → 22.4 | 20.6 → 24.3 |
| 2 | 152 → 149 | 119 → 131 | 68.8 → 36.0 | 58.6 → 31.3 | 132 → 93.7 | 145 → 105 | 4.8 → 1.7 | 5.6 → 2.4 |
| 3 | 178 → 180 | 163 → 147 | 59.4 → 33.4 | 50.8 → 25.4 | 132 → 127 | 167 → 115 | 5.0 → 1.7 | 6.9 → 2.4 |
| 4 | 194 → 183 | 186 → 178 | 60.1 → 33.3 | 53.3 → 24.1 | 152 → 118 | 168 → 113 | 4.9 → 1.7 | 5.7 → 2.3 |
| 5 | 224 → 226 | 228 → 221 | 65.3 → 36.1 | 50.4 → 22.5 | 144 → 113 | 179 → 106 | 5.2 → 1.9 | 5.6 → 2.3 |
| 6 | 334 → 262 | 432 → 206 | 65.5 → 33.0 | 55.8 → 21.6 | 197 → 99.7 | 273 → 101 | 5.7 → 1.7 | 6.2 → 2.3 |
| 7 | 456 → 280 | 552 → 318 | 70.9 → 28.6 | 48.0 → 21.4 | 185 → 102 | 324 → 104 | 4.8 → 1.8 | 7.1 → 2.2 |
| 8 | 442 → 529 | 649 → 664 | 57.7 → 29.5 | 50.1 → 24.9 | 194 → 103 | 284 → 107 | 5.2 → 1.7 | 6.7 → 2.3 |
| 9 | 519 → 377 | 801 → 581 | 58.8 → 32.4 | 49.6 → 25.5 | 197 → 127 | 288 → 138 | 5.5 → 1.6 | 6.4 → 2.4 |

On the laptop:

| Level | `compiler`: compress each file | compress the TAR | decompress each file | decompress the TAR | Corpus: compress each file | compress the TAR | decompress each file | decompress the TAR |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 177 → 130 | 165 → 114 | 102 → 55.4 | 98.1 → 60.8 | 71.2 → 150 | 70.7 → 138 | 34.2 → 36.0 | 33.4 → 28.7 |
| 2 | 255 → 237 | 234 → 202 | 86.8 → 63.4 | 79.6 → 51.6 | 296 → 199 | 326 → 196 | 8.8 → 2.9 | 10.6 → 4.7 |
| 3 | 325 → 314 | 358 → 271 | 82.2 → 60.6 | 68.4 → 48.8 | 291 → 230 | 333 → 225 | 8.8 → 3.5 | 10.4 → 4.2 |
| 4 | 374 → 309 | 403 → 265 | 85.8 → 51.4 | 69.7 → 37.5 | 302 → 236 | 324 → 239 | 9.2 → 3.0 | 10.4 → 4.4 |
| 5 | 437 → 316 | 502 → 298 | 86.1 → 51.1 | 78.6 → 37.1 | 297 → 241 | 343 → 240 | 9.3 → 2.9 | 12.9 → 4.4 |
| 6 | 621 → 374 | 791 → 385 | 82.2 → 51.2 | 68.9 → 37.8 | 306 → 244 | 423 → 237 | 8.8 → 3.0 | 11.6 → 4.2 |
| 7 | 714 → 492 | 1,000 → 527 | 87.0 → 52.4 | 73.5 → 43.2 | 296 → 210 | 475 → 209 | 9.4 → 3.1 | 10.7 → 4.6 |
| 8 | 871 → 876 | 1,409 → 1,125 | 84.9 → 52.4 | 70.8 → 40.1 | 314 → 219 | 494 → 216 | 8.9 → 3.2 | 11.0 → 4.5 |
| 9 | 954 → 669 | 1,707 → 836 | 96.0 → 56.6 | 78.8 → 42.8 | 338 → 273 | 515 → 287 | 9.2 → 3.1 | 10.8 → 4.6 |

- **Levels 4 to 9.** zlib-rs writes within 0.72 percent of miniz_oxide's
  size, larger at some levels and smaller at others; at the default level
  6, 0.12 percent more for the files of `compiler`, 0.35 percent for its
  TAR and 0.07 percent for the corpus. It compresses the `compiler` TAR at
  level 6 in 206 instead of 432 ms on the Mac and 385 instead of 791 ms on
  the laptop; across both inputs and shapes it needs 37 to 80 percent of
  miniz_oxide's time at level 6. Level 8 is the exception: on `compiler` it is no faster than miniz_oxide's, and slower
  than zlib-rs's own level 9.
- **Levels 1 to 3.** zlib-rs's level 1 is zlib-ng's quick strategy and
  its levels 2 and 3 the fast one; they write 1.4 to 10.9 percent more than
  miniz_oxide on `compiler` and 5.3 percent more on the corpus at level 1.
  Level 1 is faster than miniz_oxide's on `compiler` but two to three times
  slower on the corpus, which hardly compresses.
- **Decompression.** zlib-rs takes 39 to 74 percent of miniz_oxide's time
  on `compiler` at every level, and a third to a half on the corpus at
  levels 2 to 9, where both store most of it. Every extraction, test and read-back of
  ZIP, gzip and TAR.GZ decodes this way.
- **Runtime detection.** Without flate2's `runtime_detection`, zlib-rs on
  the laptop uses the baseline x86-64 instructions only: it decoded the
  `compiler` TAR at level 6 in 67.0 instead of 37.8 ms and compressed it in
  426 instead of 385 ms. ArcForge turns it on.
- **Pieces.** zlib-rs's output depends a little on how the input arrives.
  `afc create` hands the TAR over in other pieces than this program, and its
  TAR.GZ of `compiler` is 5,372,845 bytes, against 5,370,988 here;
  miniz_oxide's is 5,352,396 bytes both ways. A given build still writes
  the same bytes for the same input.

39cd4a288 moved every level to zlib-rs: at the default level it needs 37
to 80 percent of miniz_oxide's CPU time for at most 0.35 percent more size,
and it decodes in about half the time. Levels 1 to 3 paid for it with 1.4
to 10.9 percent larger archives, and level 1 with two to three times the
time on data that does not compress. [Each level's
encoder](#each-levels-encoder) gives those levels back to miniz_oxide, or
to a higher zlib-rs level, wherever zlib-rs at the same level loses. zlib-rs
decodes everything. In the end-to-end runs below, `afc`'s TAR.GZ at level
6 is 0.38 percent larger and its ZIP 0.11 percent larger than with
miniz_oxide.

### gzip on several threads

Follow-up task 5 ([#874](https://github.com/stokaro/arcforge/issues/874)).
ArcForge now writes gzip as pigz does: it cuts the data into blocks of 128
KiB and compresses each on a thread of its own, with the last 32 KiB before
the block as a preset dictionary, so matches still reach back across the
cut. Each block but the last ends with an empty stored block, which leaves
the output on a byte boundary, and the blocks are joined in order into one
Deflate stream in one gzip member, with the CRC-32 and size of the whole
input ([streams](../streams.md)). The writer is ArcForge's own code on the
standard library's threads and channels, flate2 and crc32fast, so it adds
no dependency.

gzp 2.0.4, which ouch 0.8.3 uses, was the other candidate. Its dictionary
between blocks needs a zlib built with C (libz-sys); with the Rust backends
alone, as ouch builds it, every block is compressed without one. Its gzip
of `afc`'s TAR of `compiler` is then 3.08 percent larger than one stream
from the same zlib-rs and 3.44 percent larger than ArcForge's miniz_oxide
stream before this work, over the 2 percent the task allows.

`research/deflate-backends parallel` compresses the TAR at level 6 in
memory with each writer: flate2's own writer on one thread, the block
writer at each thread count with blocks of 64, 128 and 256 KiB, and gzp at
every logical CPU. A cell gives the lower of two rounds' medians of five
runs; sizes are against flate2's one stream. On the Mac it ran at 12:29
at a 1-minute load of 32 to 43 from other sessions; on the laptop at 12:43
and 12:44 at 4.5 to 5.9 (k3s and other services, no build).

| Writer, `compiler` TAR | Bytes | Size | Mac wall ms | CPU ms | Laptop wall ms | CPU ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| flate2, one thread | 5,370,988 | | 203.8 | 204 | 416.5 | 416 |
| blocks of 128 KiB, 1 thread | 5,373,557 | +0.05 % | 205.2 | 205 | 486.0 | 486 |
| 2 threads | 5,373,557 | +0.05 % | 103.7 | 210 | 246.4 | 499 |
| 4 threads | 5,373,557 | +0.05 % | 53.9 | 216 | 150.4 | 605 |
| 8 threads | 5,373,557 | +0.05 % | 33.9 | 265 | 154.4 | 929 |
| 11 threads | 5,373,557 | +0.05 % | 30.6 | 283 | | |
| blocks of 64 KiB, all threads | 5,378,635 | +0.14 % | 32.5 | 297 | 129.8 | 943 |
| blocks of 256 KiB, all threads | 5,372,899 | +0.04 % | 30.0 | 280 | 154.9 | 1,039 |
| gzp, all threads | 5,536,255 | +3.08 % | 29.1 | 272 | 112.1 | 829 |

| Writer, corpus TAR | Bytes | Size | Mac wall ms | CPU ms | Laptop wall ms | CPU ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| flate2, one thread | 8,455,161 | | 99.1 | 99 | 303.1 | 303 |
| blocks of 128 KiB, 1 thread | 8,456,430 | +0.02 % | 100.0 | 100 | 283.0 | 283 |
| 2 threads | 8,456,430 | +0.02 % | 51.2 | 103 | 132.1 | 266 |
| 4 threads | 8,456,430 | +0.02 % | 27.3 | 108 | 97.7 | 385 |
| 8 threads | 8,456,430 | +0.02 % | 17.5 | 132 | 90.4 | 573 |
| 11 threads | 8,456,430 | +0.02 % | 14.6 | 141 | | |
| blocks of 64 KiB, all threads | 8,457,518 | +0.03 % | 19.0 | 152 | 77.0 | 547 |
| blocks of 256 KiB, all threads | 8,455,792 | +0.01 % | 15.7 | 139 | 73.4 | 527 |
| gzp, all threads | 8,457,497 | +0.03 % | 14.2 | 129 | 78.8 | 491 |

The Mac has 11 cores and scales to about 6.7 times one thread; the
laptop's i7-1060NG7 has 4 cores with two threads each and gains little
past 4 threads, 2.8 to 3.4 times one thread. A block with a dictionary costs more
than one without: on the laptop gzp's blocks take 112 ms against 150 ms.
Blocks of 128 KiB, as pigz uses, are within 0.01 percent of 256 KiB in
size and as fast. Every output, two rounds of both inputs on each host,
passed `gzip -t` and Python's `gzip` module with the TAR's SHA-256, and
bsdtar on the Mac and GNU tar on the laptop listed it.

### Both changes in `afc`

The same cases as above for the `compiler` tree, with three `afc` builds
and ouch beside them: 0a35489e6 (miniz_oxide, before both changes),
39cd4a288 (zlib-rs) and 525d78523 (zlib-rs and gzip on several threads),
each `cargo build --locked --release -p arcforge-cli` with Rust 1.100.1.
`research/deflate-backends/afc.py` first checks what each tool writes: the
names and data of every entry against the tree with Python's `zipfile`,
`tarfile` and `gzip`, then `gzip -t`, `tar -tzf` and, on the Mac, bsdtar
for each TAR.GZ. Every output passed. It then runs hyperfine 2.0.0 with `-N
--warmup 4` (at least 10 runs) and `--prepare 'rm -rf output'` in two
rounds, the builds taking turns; a cell gives both rounds' means. The
extraction inputs are `input.zip` from Info-ZIP (6,359,222 bytes) and
`input.tar.gz` from GNU tar on the laptop (5,282,232 bytes) and from macOS
`tar` with `COPYFILE_DISABLE=1` on the Mac (5,413,151 bytes).

The laptop, on 2026-12-19 from 12:45 to 12:49 local time, at a 1-minute
load of 2.7 to 4.8 with no build running:

| Command | 0a35489e6, miniz_oxide | 39cd4a288, zlib-rs | 525d78523, gzip on threads | ouch 0.8.3 |
| --- | ---: | ---: | ---: | ---: |
| `create output.tar.gz compiler` | 1.305 s / 1.397 s | 727.0 ms / 704.8 ms | 364.0 ms / 371.0 ms | 164.5 ms / 159.5 ms |
| user / system time | 1208 / 56 ms, 1277 / 69 ms | 614 / 56 ms, 596 / 57 ms | 980 / 78 ms, 998 / 79 ms | 894 / 110 ms, 886 / 110 ms |
| peak memory | 24.8 / 24.6 MiB | 24.9 / 25.0 MiB | 30.1 / 30.4 MiB | 17.6 / 17.5 MiB |
| `create output.zip compiler` | 1.106 s / 1.136 s | 775.2 ms / 744.5 ms | 753.3 ms / 801.9 ms | 515.2 ms / 573.0 ms |
| user / system time | 893 / 125 ms, 910 / 131 ms | 569 / 120 ms, 541 / 122 ms | 547 / 117 ms, 568 / 136 ms | 470 / 70 ms, 516 / 84 ms |
| `extract input.tar.gz -o output` | 141.4 ms / 174.9 ms | 119.6 ms / 138.4 ms | 123.7 ms / 125.9 ms | 245.1 ms / 201.8 ms |
| user / system time | 128 / 98 ms, 158 / 121 ms | 72 / 93 ms, 86 / 104 ms | 78 / 94 ms, 78 / 96 ms | 108 / 162 ms, 90 / 131 ms |
| `extract input.zip -o output` | 312.8 ms / 330.0 ms | 316.7 ms / 299.2 ms | 332.8 ms / 300.3 ms | 225.2 ms / 229.2 ms |
| user / system time | 163 / 149 ms, 175 / 155 ms | 149 / 166 ms, 142 / 157 ms | 154 / 178 ms, 142 / 158 ms | 99 / 147 ms, 103 / 146 ms |

The Mac, from 12:30 to 12:36 at a load of 21 to 59 from other sessions'
builds. At that load the wall times of one build differ by up to a factor
of two between rounds; the user times are steadier.

| Command | 0a35489e6, miniz_oxide | 39cd4a288, zlib-rs | 525d78523, gzip on threads | ouch 0.8.3 |
| --- | ---: | ---: | ---: | ---: |
| `create output.tar.gz compiler` | 1.050 s / 1.086 s | 503.5 ms / 468.2 ms | 287.7 ms / 318.7 ms | 112.3 ms / 146.9 ms |
| user / system time | 591 / 166 ms, 598 / 160 ms | 323 / 154 ms, 299 / 140 ms | 435 / 155 ms, 422 / 182 ms | 303 / 106 ms, 318 / 132 ms |
| peak memory | 24.0 / 24.3 MiB | 24.3 / 24.0 MiB | 30.3 / 29.6 MiB | 14.2 / 13.7 MiB |
| `create output.zip compiler` | 1.050 s / 982.6 ms | 745.8 ms / 721.8 ms | 826.0 ms / 765.6 ms | 465.0 ms / 699.4 ms |
| user / system time | 473 / 336 ms, 450 / 308 ms | 308 / 311 ms, 319 / 328 ms | 305 / 310 ms, 312 / 319 ms | 251 / 136 ms, 251 / 136 ms |
| `extract input.tar.gz -o output` | 515.4 ms / 350.0 ms | 520.6 ms / 260.2 ms | 601.8 ms / 410.6 ms | 1.115 s / 817.1 ms |
| user / system time | 106 / 270 ms, 91 / 235 ms | 70 / 294 ms, 54 / 226 ms | 70 / 292 ms, 65 / 273 ms | 75 / 388 ms, 74 / 404 ms |
| `extract input.zip -o output` | 1.291 s / 679.9 ms | 766.5 ms / 552.1 ms | 978.1 ms / 1.873 s | 373.8 ms / 815.3 ms |
| user / system time | 137 / 464 ms, 128 / 434 ms | 107 / 475 ms, 93 / 408 ms | 106 / 464 ms, 107 / 477 ms | 59 / 308 ms, 68 / 349 ms |

| Archive | 0a35489e6 | 39cd4a288 | 525d78523 | ouch |
| --- | ---: | ---: | ---: | ---: |
| `output.tar.gz` | 5,352,396 | 5,372,845 (+0.38 %) | 5,373,557 (+0.40 %) | 5,451,870 on the laptop, 5,455,278 on the Mac |
| `output.zip` | 6,300,810 | 6,307,906 (+0.11 %) | 6,307,906 | 6,315,881 |

zlib-rs halves the TAR.GZ create and takes about 30 percent off the ZIP
create on both hosts; the extractions use 14 to 72 ms less user time.
Compressing on several threads takes another 47 to 50 percent off the
TAR.GZ create on the laptop and 32 to 43 percent on the Mac, so it is 3.4
to 3.8 times faster than before both changes, and the archive grows by
0.40 percent, within the 2 percent #874 allows. The writer's threads add 5
to 6 MiB to the peak memory at 8 and 11 threads.

#874 also asks for TAR.GZ create within 1.5 times ouch's time. It is not:
2.21 and 2.33 times on the laptop, 2.56 and 2.17 times on the Mac. Deflate
is no longer what holds it back. In a session of its own on the laptop at
a load of 2.6, the 525d78523 build took 221.5 ± 22.7 ms for `afc create
output.tar compiler`, the same work without compression (58 ms user, 70 ms
system time), 115.0 ± 10.0 ms for `afc test` of its TAR.GZ, the read-back
that follows the write, and 387.0 ± 31.5 ms for the TAR.GZ create itself.
ouch neither reads its archive back nor flushes it. The rest is the
create's own work: the read-back
([#873](https://github.com/stokaro/arcforge/issues/873)), the input walk
([#876](https://github.com/stokaro/arcforge/issues/876)) and the PAX
headers ([#877](https://github.com/stokaro/arcforge/issues/877)).

### Each level's encoder

Moving every level to zlib-rs made the low levels worse: on the corpus,
level 1 took two to three times as long and wrote 5.3 percent more, and on
`compiler` levels 1 to 3 wrote 1.4 to 10.9 percent more. A user who picks
the fastest level must not get a slower or noticeably larger archive than
before, so each level now keeps miniz_oxide 0.9.1 at its own level, as
ArcForge wrote it before 39cd4a288, unless a zlib-rs level meets the rule
below ([#875](https://github.com/stokaro/arcforge/issues/875)).

**Why level 1 falls behind.** zlib-rs's level 1 is zlib-ng's quick
strategy. It codes every block with the fixed Huffman code and never falls
back to a stored block, so a byte that does not compress costs 8.44 bits
instead of 8 (5.5 percent more), and text compresses less than with a code
built for its block. miniz_oxide's level 1 tries one earlier position per
byte, builds a code for each block and stores a block that coding would
not make smaller. `deflate-backends files` compresses each corpus file
alone, as a ZIP entry; lowest CPU time of five runs, Mac / laptop:

| Corpus files | Bytes | miniz_oxide 1 | zlib-rs 1 | zlib-rs 2 |
| --- | ---: | ---: | ---: | ---: |
| 4 of random bytes, 1 MiB each | 4,194,304 | 4,198,216, 13.7 / 29.7 ms | 4,423,758 (+5.37 %), 33.9 / 54.8 ms | 4,195,604 (-0.06 %), 59.9 / 87.6 ms |
| 32 records: 1 KiB random, 64 KiB text, 128 KiB random shared by all | 6,324,224 | 4,259,131, 11.8 / 31.1 ms | 4,485,978 (+5.33 %), 28.8 / 55.2 ms | 4,253,174 (-0.14 %), 49.7 / 83.7 ms |

On these files zlib-rs's level 1 takes 1.8 to 2.5 times miniz_oxide's
time and writes 5.3 to 5.4 percent more; on `compiler`'s text it is faster
but 10.9 percent larger. No zlib-rs level fixes both: level 2 is as small
and takes 2.7 to 4.4 times miniz_oxide's level 1 here, and a stored
fallback would not help the text.

**The rule.** Each level is decided for each writer: ZIP, where every file
is a Deflate stream of its own, and gzip and zlib, where the parallel
writer compresses a TAR in blocks. The candidates are miniz_oxide at the
level, and zlib-rs at the level or higher. A candidate has to stay within 1
percent of what miniz_oxide wrote at that level, on `compiler` and on the
corpus (for TAR.GZ, its one-thread stream). It replaces miniz_oxide only if
its CPU time, summed over the two inputs, is lower on both hosts (for
TAR.GZ, both in the parallel writer); among
several, the one with the lowest time relative to miniz_oxide's, averaged
over the hosts, wins. A level never gets a lower encoder than the level
below it. Without the lower bound on the zlib-rs level, the rule would
put ZIP levels 3 and 5 to 9 on zlib-rs 5 (level 4 on zlib-rs 4), TAR.GZ
level 6 on zlib-rs 5 and levels 7 to 9 on zlib-rs 6: within 1 percent of
miniz_oxide, but up to 1.1 percent larger than zlib-rs at the level asked
for, so asking for 9 would compress no more than 5.

**Method.** `deflate-backends ways` is one build, with zlib-rs (runtime
detection) through flate2 and miniz_oxide called directly, that compiles
ArcForge's own `stream/encode/deflate.rs` and `parallel.rs`. For
miniz_oxide levels 1 to 9 and zlib-rs levels 1 to 9 it compresses each file
of a folder alone, the folder's TAR on one thread in 64 KiB writes, as
ArcForge wrote gzip before #874, and the TAR through the parallel writer
on all of the host's threads (11 on the Mac, 8 on the laptop), then decodes
each output with zlib-rs and compares it with its input. Three rounds of
three runs; a cell gives the lowest of the rounds' medians. The TARs are
`afc create` output at 47398468c, after the PAX change: `compiler.tar` is
24,852,480 bytes and `corpus.tar` 10,547,200. The Mac ran on 2026-12-19
from 13:33 to 13:37 local time at a 1-minute load of 13 to 19; the laptop
from 13:38 to 13:47 at 2.0 to 4.6, under the lock it shares with other
work.

CPU ms summed over both inputs, Mac / laptop, for every way within 1
percent (TAR.GZ in the parallel writer); `*` is faster than miniz_oxide at
the level on both hosts:

| Level | ZIP | TAR.GZ |
| ---: | --- | --- |
| 1 | miniz_oxide 1: 120 / 290; zlib-rs 2: 237 / 447 | miniz_oxide 1: 182 / 656; zlib-rs 2: 269 / 823 |
| 2 | miniz_oxide 2: 248 / 640; zlib-rs 3: 263 / 502; zlib-rs 4: 282 / 544 | miniz_oxide 2: 367 / 1,536; zlib-rs 3: 334 / 1,028\*; zlib-rs 4: 356 / 1,130\* |
| 3 | miniz_oxide 3: 279 / 659; zlib-rs 4: 282 / 544; zlib-rs 5: 275 / 578\* | miniz_oxide 3: 479 / 1,867; zlib-rs 4: 356 / 1,130\*; zlib-rs 5: 362 / 1,222\* |
| 4 | miniz_oxide 4: 305 / 763; zlib-rs 4: 282 / 544\*; zlib-rs 5: 275 / 578\* | miniz_oxide 4: 509 / 1,987; zlib-rs 4: 356 / 1,130\* |
| 5 | miniz_oxide 5: 337 / 776; zlib-rs 5: 275 / 578\*; zlib-rs 6: 313 / 659\* | miniz_oxide 5: 574 / 2,234; zlib-rs 5: 362 / 1,222\* |
| 6 | miniz_oxide 6: 429 / 998; zlib-rs 6: 313 / 659\* | miniz_oxide 6: 821 / 2,956; zlib-rs 6: 438 / 1,344\* |
| 7 | miniz_oxide 7: 490 / 1,104; zlib-rs 7: 392 / 703\* | miniz_oxide 7: 977 / 3,293; zlib-rs 7: 560 / 1,621\* |
| 8 | miniz_oxide 8: 587 / 1,311; zlib-rs 8: 602 / 1,157; zlib-rs 9: 425 / 930\* | miniz_oxide 8: 1,195 / 3,930; zlib-rs 8: 968 / 2,611\*; zlib-rs 9: 680 / 2,149\* |
| 9 | miniz_oxide 9: 637 / 1,355; zlib-rs 9: 425 / 930\* | miniz_oxide 9: 1,342 / 4,320; zlib-rs 9: 680 / 2,149\* |

The table shows the nearest candidates; `summarize.py candidates` lists all.

The result. Sizes are the same on both hosts; the change is against
miniz_oxide at the level, as before:

| Level | ZIP | `compiler` | corpus | TAR.GZ | `compiler` | corpus |
| ---: | --- | ---: | ---: | --- | ---: | ---: |
| 1 | miniz_oxide 1 | 7,573,499 (+0.00 %) | 8,457,347 (+0.00 %) | miniz_oxide 1 | 7,471,899 (+0.01 %) | 8,463,194 (+0.00 %) |
| 2 | miniz_oxide 2 | 6,417,383 (+0.00 %) | 8,442,568 (+0.00 %) | zlib-rs 3 | 5,648,619 (-6.59 %) | 8,454,224 (+0.09 %) |
| 3 | zlib-rs 5 | 5,827,814 (-2.74 %) | 8,448,778 (+0.07 %) | zlib-rs 4 | 5,436,884 (-0.69 %) | 8,454,127 (+0.09 %) |
| 4 | zlib-rs 5 | 5,827,814 (-1.60 %) | 8,448,778 (+0.07 %) | zlib-rs 4 | 5,436,884 (+0.16 %) | 8,454,127 (+0.09 %) |
| 5 | zlib-rs 5 | 5,827,814 (-0.53 %) | 8,448,778 (+0.07 %) | zlib-rs 5 | 5,295,581 (-0.66 %) | 8,454,059 (+0.09 %) |
| 6 | zlib-rs 6 | 5,808,444 (+0.12 %) | 8,448,778 (+0.07 %) | zlib-rs 6 | 5,267,220 (+0.40 %) | 8,454,056 (+0.09 %) |
| 7 | zlib-rs 7 | 5,778,728 (-0.22 %) | 8,441,278 (-0.02 %) | zlib-rs 7 | 5,239,133 (+0.13 %) | 8,446,451 (+0.00 %) |
| 8 | zlib-rs 9 | 5,783,682 (-0.03 %) | 8,441,475 (-0.01 %) | zlib-rs 9 | 5,214,906 (-0.18 %) | 8,446,829 (+0.00 %) |
| 9 | zlib-rs 9 | 5,783,682 (+0.01 %) | 8,441,475 (-0.01 %) | zlib-rs 9 | 5,214,906 (-0.07 %) | 8,446,829 (+0.00 %) |

Time before → now. ZIP: CPU ms of compressing each file. TAR.GZ: ms on one
thread before → CPU ms (wall ms) of the parallel writer now. On the Mac:

| Level | ZIP `compiler` | ZIP corpus | TAR.GZ `compiler` | TAR.GZ corpus |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 97.9 → 97.9 | 21.8 → 21.8 | 82.3 → 137 (15.9) | 22.9 → 45.3 (5.0) |
| 2 | 128 → 128 | 120 → 120 | 105 → 175 (20.2) | 129 → 159 (22.6) |
| 3 | 159 → 169 | 121 → 105 | 152 → 205 (24.8) | 144 → 150 (27.2) |
| 4 | 184 → 169 | 121 → 105 | 167 → 205 (24.8) | 136 → 150 (27.2) |
| 5 | 214 → 169 | 123 → 105 | 224 → 218 (25.5) | 146 → 144 (26.9) |
| 6 | 301 → 200 | 128 → 113 | 373 → 292 (38.9) | 200 → 146 (25.1) |
| 7 | 356 → 272 | 134 → 121 | 473 → 414 (46.3) | 240 → 146 (21.1) |
| 8 | 425 → 310 | 162 → 115 | 619 → 517 (58.5) | 319 → 163 (25.7) |
| 9 | 488 → 310 | 149 → 115 | 734 → 517 (58.5) | 340 → 163 (25.7) |

On the laptop:

| Level | ZIP `compiler` | ZIP corpus | TAR.GZ `compiler` | TAR.GZ corpus |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 207 → 207 | 82.2 → 82.2 | 196 → 442 (64.7) | 76.2 → 214 (30.6) |
| 2 | 324 → 324 | 316 → 316 | 273 → 567 (77.1) | 335 → 461 (67.8) |
| 3 | 357 → 341 | 302 → 236 | 400 → 663 (86.4) | 342 → 467 (62.7) |
| 4 | 455 → 341 | 308 → 236 | 422 → 663 (86.4) | 330 → 467 (62.7) |
| 5 | 475 → 341 | 301 → 236 | 519 → 711 (95.6) | 345 → 511 (69.4) |
| 6 | 677 → 412 | 321 → 247 | 867 → 864 (119) | 422 → 480 (66.2) |
| 7 | 757 → 499 | 347 → 204 | 1,182 → 1,193 (163) | 557 → 428 (63.4) |
| 8 | 965 → 683 | 346 → 247 | 1,429 → 1,621 (215) | 549 → 528 (76.6) |
| 9 | 1,017 → 683 | 338 → 247 | 1,587 → 1,621 (215) | 516 → 528 (76.6) |

- **Level 1** writes miniz_oxide's bytes again: the same ZIP entries as
  before, and a TAR.GZ 0.01 percent larger for the sync points between
  blocks. On several threads the TAR.GZ takes a fifth of the one-thread
  time on the Mac and a third to two fifths on the laptop.
- **ZIP level 2** stays on miniz_oxide: zlib-rs 3 is 22 percent faster on
  the laptop but 6 percent slower on the Mac. For TAR.GZ, zlib-rs 3 is
  faster on both and 6.6 percent smaller on `compiler`.
- **ZIP levels 3 to 5** all use zlib-rs 5, which is smaller than
  miniz_oxide's levels 3 to 5 on `compiler` and faster on the corpus. At
  level 3 it is the closest call of the table: 1.4 percent faster than
  miniz_oxide 3 on the Mac, summed, and 6 percent slower for `compiler`
  alone there, which it writes 2.7 percent smaller.
- **Level 8** uses zlib-rs 9, which is faster than zlib-rs 8 and no larger
  than miniz_oxide 8.
- No cell is both slower and larger than before: every larger one, up to
  0.40 percent, is faster on both hosts, counting the parallel writer's
  wall time against the one-thread time it replaces. The parallel writer
  spends more CPU time than one thread did, at level 1 up to 2.8 times on
  the laptop, where half of the 8 threads are hyperthreads; that is the
  price of #874.
- miniz_oxide takes no preset dictionary, so in the parallel writer it
  compresses the 32 KiB before each block up to a sync flush and drops
  that output. At level 1 its CPU time there is 1.7 and 2.0 times its
  one-thread time on the Mac, against 1.5 and 1.2 times for zlib-rs's
  level 1.
- The default level 6 is the same zlib-rs 6 as in 32c9ceeb9, so the
  end-to-end runs above stand.

ArcForge takes this table: ZIP writes levels 1 to 9 with miniz_oxide 1 and
2, then zlib-rs 5, 5, 5, 6, 7, 9 and 9; gzip and zlib with miniz_oxide 1,
then zlib-rs 3, 4, 4, 5, 6, 7, 9 and 9. `stream/encode/deflate.rs` holds
it, and a unit test pins it. A ZIP create test checks that each level's
entry has the bytes of its encoder, and the parallel writer's tests round
trip every level of both encoders with the same bytes on one and three
threads. The ZIP writer reaches miniz_oxide through a patched zip 9.8.2 in
`vendor/zip` ([notice](../../THIRD_PARTY_NOTICES.md#zip-writer-source)),
because flate2 builds one backend for the program.

### Creating an archive

Four more commits on the branch take up follow-up tasks 4, 7 and 8:

- [#877](https://github.com/stokaro/arcforge/issues/877), 43f2142c0: a new
  PAX archive gives a member an extended header only for what the USTAR
  header cannot hold, and always to the first member, so the archive reads
  back as PAX ([TAR](../tar.md)). Times are whole seconds, as GNU tar's
  default format and bsdtar store them, and to the nanosecond where a
  member has an extended header anyway.
- [#873](https://github.com/stokaro/arcforge/issues/873), ae434a911: the
  read-back of a created TAR reads the stage in order in reads of 256 KiB,
  and the listing that opens it as the new document reads up to 64 KiB at
  once after a small member (only work without a read limit). The ZIP
  reader reads at an offset and never seeks, and a pass over the entries
  checks the path and the identity it names where it starts and where it
  ends, and between entries the stamp of the handle it reads.
- [#876](https://github.com/stokaro/arcforge/issues/876), f50501468: the
  ZIP and TAR writers open each planned folder once, through the folder
  that holds it and without following a link, check it against the plan,
  open the files in it through its handle and check, when they leave it,
  that its parent still holds it. The planning walk reads a folder's stamp
  from its own handle and checks its path with one `stat`.
- [#873](https://github.com/stokaro/arcforge/issues/873), a4683b6df: the
  ZIP reader reads a local header in one call, and a small entry's header,
  data and data descriptor in one call of up to 64 KiB.

The laptop is the one above, on 2026-12-19. Each commit was built with
`cargo build --locked --release -p arcforge-cli` and Rust 1.100.1;
0a35489e6 is the branch before them. `input.zip` is `zip -q -r` of
`compiler`, and `base.tar` is the TAR of `rust` that 0a35489e6 writes
(160,716,800 bytes). Syscalls are from `strace -c -f` of one run, with the
count per entry in parentheses; the TAR test row tests the TAR that the
same build wrote ([raw](ouch-comparison/linux-x86_64/create-speed.json)).

| Command | 0a35489e6 | 43f2142c0 | ae434a911 | f50501468 | a4683b6df |
| --- | ---: | ---: | ---: | ---: | ---: |
| `afc create output.tar rust` | 805,172 (20.4) | 562,675 (14.2) | 448,700 (11.4) | 356,074 (9.0) | 356,074 (9.0) |
| `afc test output.tar` | 198,122 | 79,548 | 41,659 | 41,659 | 41,659 |
| `afc create output.zip compiler` | 153,888 (61.9) | 153,887 (61.9) | 62,508 (25.1) | 55,912 (22.5) | 44,185 (17.8) |
| `afc test output.zip` | 123,360 (49.6) | 123,360 (49.6) | 31,980 (12.9) | 31,980 (12.9) | 20,254 (8.1) |
| `afc extract input.zip -o output` | 140,725 (56.6) | 140,725 (56.6) | 51,171 (20.6) | 51,171 (20.6) | 46,258 (18.6) |

The TAR create of a4683b6df makes 163,578 `statx`, 73,859 `read`, 47,738
`close`, 42,261 `openat2` and 11,794 `write` calls: for each file a look
before opening it, the open, a `stat` before and after reading it, the
read of its data and the read that finds its end, and the close; and one
`stat` per entry in the planning walk. The read-back of the TAR makes
2,100 `pread64` calls instead of 353,201.

Times ran under hyperfine 2.0.0 with `-N --warmup 4 --min-runs 10`, in two
rounds with the builds in turn, between 13:17 and 13:26 local time at a
1-minute load of 0.6 to 1.8; a cell gives both rounds' means.

| Command | 0a35489e6 | 43f2142c0 | ae434a911 | f50501468 | a4683b6df |
| --- | ---: | ---: | ---: | ---: | ---: |
| `afc create output.tar rust` | 1.826 / 2.016 s | 1.385 / 1.624 s | 1.357 / 1.450 s | 1.374 / 1.331 s | 1.308 / 1.296 s |
| user / system time | 0.90 / 0.75 s, 1.01 / 0.81 s | 0.61 / 0.63 s, 0.71 / 0.74 s | 0.57 / 0.62 s, 0.64 / 0.66 s | 0.65 / 0.57 s, 0.63 / 0.54 s | 0.61 / 0.55 s, 0.60 / 0.54 s |
| `afc test base.tar` | 571.2 / 655.6 ms | 647.6 / 638.4 ms | 444.2 / 433.4 ms | 394.8 / 428.4 ms | 513.4 / 452.4 ms |
| `afc create output.zip compiler` | 1.030 / 1.163 s | 1.052 / 1.142 s | 1.127 / 1.094 s | 1.077 / 1.025 s | 1.013 / 1.026 s |
| `afc extract input.zip -o output` | 305.4 / 343.0 ms | 320.0 / 342.4 ms | 289.8 / 290.3 ms | 272.5 / 283.4 ms | 281.5 / 275.9 ms |

The test of `base.tar` varied most: the a4683b6df cell of the first round
has a standard deviation of 159 ms. Timed again on its own right after,
20 runs of each build in two rounds with the order reversed in the second
and a 30-second pause before each, at a load of 2.2 to 4.1, a4683b6df took
411.5 and 402.7 ms (medians 381.5 and 387.9 ms; 313 and 305 ms of user
time) and 0a35489e6 552.8 and 604.3 ms (medians 548.6 and 573.4 ms):
below half of the 881 ms measured above. Most of the rest is the listing:
`afc list base.tar` takes 236.7 ms. The ZIP create's time is still
Deflate's ([task 6](#follow-up-tasks)); its system time went from 115 and
130 ms to 63 and 61 ms.

The TAR that a4683b6df writes of `rust` is 120,248,320 bytes, against
160,716,800 before and 120,524,800 for GNU tar 1.35, which writes a
long-name record for each of the 275 paths over 100 bytes where USTAR's
155-byte prefix holds them. GNU tar 1.35 extracts it to the same contents,
symbolic links, modes and modification times (in whole seconds) as
`rust`; Python 3.14's `tarfile` extracts the same contents and links and
reads the same modes and times; bsdtar 3.5.3 on the Mac extracts the same
contents.

## After all the speed work

The six cases ran again on the same two machines, with the same driver
(SHA-256 `762762b3…a825`, unchanged), the same `rust` and `compiler` trees
(the same inventory digests) and the same ouch 0.8.3, hyperfine 2.0.0,
`tar`, `zip`, `unzip` and `gzip` binaries (the same SHA-256 as in #867).
`afc` was built from 7fd301f10, the head of
[#882](https://github.com/stokaro/arcforge/pull/882) with follow-up tasks
1 to 8 done, as `cargo build --locked --release -p arcforge-cli` with Rust
1.100.1 on each host, so the driver ran with `--cli`; the Mac rows of #867
came from a package. The commits after it on the branch, up to 55a76c1ee,
change only tests, package metadata and code these cases do not run.
Every command of every case passed the round trip, `afc create output.tar
rust` included.

In the tables, "afc before" is the efa0c12f row of #867 above, and for the
TAR create, which failed its round trip then, its separate timing. "ouch"
and "System tool" are the fastest row of each from this run, with or
without the list of names, as in the short tables above. Each extraction
also has the `afc --preserve-metadata` row, which restores times and modes
as the other tools do.

### Linux x86_64, all cases

The laptop, on 2026-12-19 from 14:47 to 14:56 local time. The driver waited
once for a 1-minute load below 3 and found 1.3 to 3.3 before and after each
case; no build ran, and a lock kept other measurements on the laptop out
of the run
([report](ouch-comparison/linux-x86_64/final/report.json)).

| Case | afc before (efa0c12f) | afc now (7fd301f10) | ouch | System tool | afc/ouch now |
| --- | ---: | ---: | ---: | ---: | ---: |
| TAR create | 2.079 s, failed round trip | 1.187 s | 787.3 ms | 417.2 ms | 1.51 |
| TAR extract | 2.630 s | 1.665 s | 2.219 s | 979.0 ms | 0.75 |
| TAR extract, with metadata | 3.604 s | 2.308 s | 2.219 s | 979.0 ms | 1.04 |
| TAR.GZ create | 1.294 s | 392.2 ms | 158.6 ms | 825.1 ms | 2.47 |
| TAR.GZ extract | 278.7 ms | 92.6 ms | 168.3 ms | 114.8 ms | 0.55 |
| TAR.GZ extract, with metadata | 337.2 ms | 157.6 ms | 168.3 ms | 114.8 ms | 0.94 |
| ZIP create | 1.080 s | 639.1 ms | 486.5 ms | 767.4 ms | 1.31 |
| ZIP extract | 333.4 ms | 239.4 ms | 237.5 ms | 286.9 ms | 1.01 |
| ZIP extract, with metadata | 426.2 ms | 306.8 ms | 237.5 ms | 286.9 ms | 1.29 |

`afc` is now faster than ouch at extracting a TAR and a TAR.GZ, as fast at
extracting a ZIP, and faster than GNU tar at TAR.GZ and Info-ZIP at ZIP
create. It still takes longer than ouch to create each archive and to
extract a TAR or a ZIP with metadata.

### macOS arm64, all cases

The Mac, on 2026-12-19 from 14:55 to 15:17 local time, shared with other
sessions' builds: the 1-minute load, sampled each minute, was 14.9 to 113.5,
and `cargo` or `rustc` of other sessions ran in 18 of the 22 samples
([load](ouch-comparison/macos-arm64/final/load.json)). The load never fell
near 3 that day, so the driver ran with `--max-load 0`. The wall times vary
widely: the standard deviation is 23 percent of the mean in the median row
and up to 118 percent, and the first five cases of #867 started at a load
below 3. The second table gives user plus system time, which the load
disturbs less
([report](ouch-comparison/macos-arm64/final/report.json)).

| Case | afc before (efa0c12f) | afc now (7fd301f10) | ouch | System tool | afc/ouch now |
| --- | ---: | ---: | ---: | ---: | ---: |
| TAR create | 2.576 s, failed round trip | 3.707 s | 1.803 s | 3.999 s | 2.06 |
| TAR extract | 6.446 s | 4.012 s | 5.006 s | 4.734 s | 0.80 |
| TAR extract, with metadata | 9.366 s | 14.564 s | 5.006 s | 4.734 s | 2.91 |
| TAR.GZ create | 621.2 ms | 205.0 ms | 117.2 ms | 972.0 ms | 1.75 |
| TAR.GZ extract | 421.8 ms | 338.5 ms | 460.1 ms | 301.3 ms | 0.74 |
| TAR.GZ extract, with metadata | 7.454 s (the bug fixed by d3d52d570) | 859.2 ms | 460.1 ms | 301.3 ms | 1.87 |
| ZIP create | 630.3 ms | 445.4 ms | 307.1 ms | 523.6 ms | 1.45 |
| ZIP extract | 1.063 s (under load) | 561.9 ms | 445.0 ms | 751.0 ms | 1.26 |
| ZIP extract, with metadata | 1.220 s (under load) | 785.6 ms | 445.0 ms | 751.0 ms | 1.77 |

User plus system time, the lowest mean of each tool:

| Case | afc before (efa0c12f) | afc now (7fd301f10) | ouch | System tool | afc/ouch now |
| --- | ---: | ---: | ---: | ---: | ---: |
| TAR create | 2.446 s, failed round trip | 1.793 s | 1.824 s | 3.370 s | 0.98 |
| TAR extract | 6.296 s | 3.287 s | 4.890 s | 4.082 s | 0.67 |
| TAR extract, with metadata | 9.159 s | 7.021 s | 4.890 s | 4.082 s | 1.44 |
| TAR.GZ create | 614.6 ms | 442.1 ms | 469.1 ms | 722.7 ms | 0.94 |
| TAR.GZ extract | 470.7 ms | 297.7 ms | 438.7 ms | 279.5 ms | 0.68 |
| TAR.GZ extract, with metadata | 7.941 s | 542.9 ms | 438.7 ms | 279.5 ms | 1.24 |
| ZIP create | 612.4 ms | 414.5 ms | 312.8 ms | 485.8 ms | 1.33 |
| ZIP extract | 771.5 ms | 319.0 ms | 373.8 ms | 431.0 ms | 0.85 |
| ZIP extract, with metadata | 941.0 ms | 558.7 ms | 373.8 ms | 431.0 ms | 1.49 |

The medians of the noisiest rows: 2.546 s for the `afc` TAR create against
1.775 s for ouch, and 10.795 s for the TAR extraction with metadata against
5.103 s for ouch. By CPU time `afc` now uses no more than ouch to create a
TAR or a TAR.GZ and less to extract without metadata; it uses more for the
ZIP create and for every extraction with metadata.

### Archive sizes

| Archive | afc before | afc now | ouch | System tool |
| --- | ---: | ---: | ---: | ---: |
| TAR of `rust` | 160,706,560 | 120,248,320 | 120,519,168 | 120,524,800 (GNU tar), 160,708,096 (macOS `tar`) |
| TAR.GZ of `compiler`, laptop | 5,358,952 | 5,267,139 | 5,451,788 | 5,282,214 |
| TAR.GZ of `compiler`, Mac | 5,374,435 | 5,267,073 | 5,455,424 | 5,442,042 |
| ZIP of `compiler` | 6,300,810 | 6,307,906 | 6,315,881 | 6,359,222 |

`afc`'s TAR is now the smallest of the three, and its TAR.GZ is 3.4
percent smaller than ouch's and 0.3 percent smaller than GNU tar's. Its ZIP
grew by 0.11 percent with zlib-rs and is still the smallest. The extraction
inputs are the system tool's archives of this run: 120,524,800, 5,282,214
and 6,359,222 bytes on the laptop, 160,708,096, 5,442,042 and 6,359,222 on
the Mac.

### Where afc still loses

Each create of `afc` writes under a temporary name, flushes the archive,
reads it back, checks every entry and only then gives it its name; ouch,
`tar` and `zip` do none of this ([fairness](#fairness)). To see what that
costs, each create was timed beside `afc test` of the archive `afc` wrote,
the same reading as the read-back, and the flushes were timed with `strace
-w` on the laptop and with `fcntl(F_FULLFSYNC)` on a file of the same size
on the Mac, where `afc` flushes that way
([laptop](ouch-comparison/linux-x86_64/final/create-split.json),
[Mac](ouch-comparison/macos-arm64/final/create-split.json)).

| Create | Laptop: create | `afc test` | flushes | rest | Mac: create | `afc test` | rest |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| TAR of `rust` | 1.138 s | 331.1 ms | 179 ms | 628 ms | 1.810 s | 136.3 ms | 1.673 s |
| TAR.GZ of `compiler` | 375.5 ms | 106.0 ms | 74 ms | 195 ms | 176.0 ms | 60.6 ms | 115 ms |
| ZIP of `compiler` | 664.9 ms | 108.0 ms | 76 ms | 481 ms | 375.2 ms | 68.3 ms | 307 ms |

On the Mac the full flush of a file just written took 9 to 11 ms on
average for the size of the TAR.GZ and the ZIP and 30 to 39 ms for the
TAR, measured in the same session; the "rest" column there still includes
it. The Mac split ran at a load of 47 to 93.

- **TAR.GZ create, 2.47 times ouch on the laptop, 1.75 on the Mac.** The
  read-back decodes the whole gzip stream on one thread (106 ms of user
  time on the laptop), and the three flushes take 74 ms. Without them the
  create would take about 195 ms on the laptop against ouch's 159 ms, and
  115 ms on the Mac against 117 ms. The compression itself is level with
  ouch: `afc` used 1.01 s of user time on the laptop, ouch 0.90 s, and the
  read-back accounts for the difference.
- **ZIP create, 1.31 and 1.45 times ouch.** Without the read-back (108 and
  68 ms) and the flushes, 481 ms on the laptop against 487 ms for ouch and
  307 ms on the Mac against 307 ms. Both compress one entry after another
  on one thread.
- **TAR create, 1.51 times ouch and 2.85 times GNU tar on the laptop.** The
  read-back takes 331 ms and the flushes 179 ms; the 628 ms left is less
  than ouch's 787 ms and more than GNU tar's 417 ms. The create makes 9.0
  syscalls per entry, 4.1 of them `statx` (the planning walk, a look before
  each file is opened, and a `stat` before and after it is read), and keeps
  121 MiB at its peak against 3.4 MiB for GNU tar and 9 to 11 MiB for
  ouch. On the Mac the create used 1.79 s of CPU time against ouch's 1.82
  s; its wall time is the load's (CPU/wall 0.48), and its medians are 2.546
  s against 1.775 s.
- **TAR and ZIP extraction with metadata, 1.04 and 1.29 times ouch on the
  laptop, and 1.24 to 1.49 times its CPU time on the Mac for all three
  formats.** With `--preserve-metadata` the TAR extraction makes 817,145
  syscalls on the laptop, 20.7 per entry, against 346,189 (8.8) without
  it. Each folder is made in a hidden staging
  folder with a lock file and renamed into place (two `mkdirat`, a
  `renameat2` and three `unlinkat` per folder) instead of one `mkdirat`,
  each time and mode is set through a duplicated handle (`F_DUPFD_CLOEXEC`),
  and `statx` rises from 2.9 to 5.9 per entry. ouch makes 932,922 syscalls
  for the same TAR, 607,504 of them failed `readlink` calls, and GNU tar
  183,302. On the Mac these calls cost more: 6.53 s of system time with
  metadata against 3.02 s without. The ZIP extraction makes 93,634 syscalls
  with metadata and 46,207 without, against 56,449 for ouch.

### What is still open

- The original laptop test charged verification and storage flushes
  with the full ZIP gap and 180 of the 234 ms TAR.GZ gap. See
  [the phase measurements](#time-spent-on-the-staged-archive) for the
  revised TAR reader and the cost of each step.
- The original `--preserve-metadata` path made 20.7 system calls per TAR
  entry against 8.8 without it. See [the follow-up](#restoring-modification-times-and-permissions)
  for the change to staging and handle use.
- The original TAR create peaked at 121 to 132 MiB, made 4.1 `statx`
  calls per entry and took 2.85 times GNU tar's time on the laptop.
  [The new paging results](#tar-creation-memory) measure the ordinary
  text command.
- An extraction that the streamed path does not take still lists the
  archive first, so a TAR.GZ is decoded twice there: the desktop's Extract
  All and Extract Selected, `--entry`, filters, `--into`, `--flat`,
  `--dry-run`, Midnight Commander and the library.
- The streamed extraction's memory grows with the number of output paths,
  about 390 bytes each.
- The Deflate level table rests on two hosts and two inputs. ZIP levels 2
  and 3 were close calls on the Mac
  ([each level's encoder](#each-levels-encoder)).
- The original ZIP writer used one thread. See the [worker comparison](#zip-worker-counts)
  for the files that still use that path.

### macOS arm64 with a low starting load

On December 20, 2026 the one-minute load was below 3 at the start of
each timed case. We used the Free package at
[`457f8d1e9`](https://github.com/stokaro/arcforge/commit/457f8d1e9fedc8846ff6c6b57f6363558bd7539f)
on an 11-core M3 Pro with 36 GB of RAM, macOS 27.2.1, AC power and
external APFS storage. The checks compared the source, compiler subset
and extraction input inventories before accepting a repeat. All 33
commands passed their round trips before timing. The driver took four
warm-ups per command and hyperfine 2.0.0 recorded 382 timed samples.

[All 33 measurements](ouch-comparison/macos-arm64/quiet/README.md)
include medians, CPU time, peak memory, archive sizes and one-minute
load at both ends of each case. The largest relative standard deviation
was 7.38% for ZIP creation with `afc`. Its median was 343 ms and its
mean was 357 ms. These are baseline measurements for #887. The round
trips verified contents and link targets. They did not compare the
restored modes and modification times.

The table reports mean wall time in milliseconds. Each comparison uses
the lower mean of the ordinary and quiet forms of ouch 0.8.3 and the
system command. The last column divides the ArcForge time by the ouch
time. Times within a row use the same machine and volume. Changes in
storage and host activity make differences from the December 19 table
unsuitable for estimating the effect of a code change.

| Case | afc | ouch | System tool | afc / ouch |
| --- | ---: | ---: | ---: | ---: |
| TAR create | 1,258.3 | 1,417.8 | 2,388.8 | 0.89 |
| TAR extract | 3,171.1 | 4,787.4 | 3,719.7 | 0.66 |
| TAR extract, preserve metadata | 4,030.5 | 4,787.4 | 3,719.7 | 0.84 |
| TAR.GZ create | 152.8 | 85.9 | 534.2 | 1.78 |
| TAR.GZ extract | 216.9 | 337.3 | 253.4 | 0.64 |
| TAR.GZ extract, preserve metadata | 256.2 | 337.3 | 253.4 | 0.76 |
| ZIP create | 356.5 | 281.2 | 410.9 | 1.27 |
| ZIP extract | 260.6 | 297.2 | 355.7 | 0.88 |
| ZIP extract, preserve metadata | 309.5 | 297.2 | 355.7 | 1.04 |

With the default extraction settings, `afc` took less time than ouch
in all three formats. The ZIP comparison changed direction when `afc`
also restored metadata. The largest creation gap was TAR.GZ, where
`afc` needed 153 ms and ouch 86 ms on the compiler subset. Plain TAR
creation used the full Rust tree, so comparing the two rows cannot isolate
compression cost.

The [six-case run](ouch-comparison/macos-arm64/quiet/initial/report.json)
supplied five cases. Its TAR extraction ended with Cargo active. This
case includes removing and recreating thousands of files between runs.
Load rose during the test. We repeated the complete case on
the same input without changing the order, options or warm-ups. A second
run ended with `xtask` active. In a third, 15 of 27 timed load samples
included a build process. In both the fourth and fifth attempts, one of
25 did, even though no build was active at the end. We excluded all five
intervals for this case.

The [sixth TAR interval](ouch-comparison/macos-arm64/quiet/rested/report.json)
started at a load of 2.92 and ended at 5.55. None of its 26
twenty-second samples during timing found `cargo`, `rustc` or `xtask`.
Other work could still have run between samples. We did not record
continuous load during the other five cases. The [observations](ouch-comparison/macos-arm64/quiet/load.json)
list the available samples for each TAR attempt. Each report has the
raw hyperfine output next to it in `raw/`. The reports replace the
filesystem's local device and mount point with a description.

To repeat, use the commands below with a package from the stated
revision. Use `--max-load 3 --poll 30`, then `--case tar-extract` and
a fresh output directory to rerun just that case.


### Restoring modification times and permissions

[Issue #890](https://github.com/stokaro/arcforge/issues/890) follows up on
the per-folder work measured above. We reran the same Rust inputs in a
Debian 13 container on Linux x86_64. The table compares means on this host.
The afc columns use the same release profile before and after the change.
The ouch column is the regular command on the final run. Times include
process startup. Each command wrote a fresh tree.

| Format | afc before | afc after | ouch | After / ouch |
| --- | ---: | ---: | ---: | ---: |
| TAR | 3331.5 ms | 2450.6 ms | 2744.2 ms | 0.893 |
| TAR.GZ | 245.6 ms | 173.4 ms | 209.9 ms | 0.826 |
| ZIP | 364.6 ms | 289.0 ms | 261.4 ms | 1.106 |

One extraction of the 39,522-entry TAR with metadata went from 817,076
system calls to 427,703 (10.82 per entry). ZIP went from 93,628
to 64,941, a 30.6% reduction from the original 93,634. The
non-preserving path still made about 346,200 and 46,200 calls.

This run missed the ZIP goal by 0.006. On **the same ZIP bytes** in all 24 orders of
four commands, afc with metadata averaged 282.7 ms and ouch 260.2 ms.
The ratio was 1.086. A paired bootstrap interval of 1.069 to 1.102 spans
the 1.10 goal. With this workload a different order or host can change
which side of the line a run lands on.

Checks of every output file, directory and link found no content or
metadata discrepancies in the preserving afc extractions. Some tools
apply a different timestamp policy, so wall time alone does not measure
the same work. See the [runs, error cases and raw samples](ouch-comparison/linux-x86_64/preserved/README.md).

## Creating archives with verification

On the same Rust input tree, an ordinary TAR creation no longer builds a
document index after verifying the output. On the smaller compiler tree,
the CLI now creates a ZIP 45–47% faster by compressing independent members
in parallel. Both changes keep the read-back and the flushes before
publication. The following comparisons separate the changes to the serial
writers from the later worker measurements. [Source revisions, commands,
fixtures and raw samples](../../research/creation-costs/README.md).

### Time spent on the staged archive

These measurements compare the original release with the new TAR report
path, buffered TAR writes and right-sized input buffers. ZIP still uses
one thread here. Each cell shows the old and new results for ten alternating
trials after two warm-ups. Wall and process CPU times are medians. RSS is
the largest peak in the series. All `afc` outputs matched the independently
checked reference bytes.

| Host | Format | Wall ms | Change | CPU ms | Peak MiB | Archive bytes |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Linux x64 | TAR | 1568.1 → 1442.4 | -8.0% | 1420.4 → 1309.7 | 121.3 → 22.1 | 120,248,320 |
| Linux x64 | TAR.GZ | 274.6 → 245.0 | -10.8% | 521.1 → 476.2 | 31.4 → 26.7 | 5,267,127 |
| Linux x64 | ZIP | 486.3 → 460.9 | -5.2% | 475.5 → 453.7 | 20.9 → 21.2 | 6,307,906 |
| macOS ARM64 | TAR | 1375.3 → 1352.9 | -1.6% | 1336.6 → 1316.2 | 132.7 → 28.7 | 120,248,320 |
| macOS ARM64 | TAR.GZ | 159.2 → 132.9 | -16.5% | 433.5 → 403.5 | 31.5 → 29.3 | 5,266,352 |
| macOS ARM64 | ZIP | 349.3 → 341.5 | -2.2% | 335.1 → 327.8 | 20.3 → 20.7 | 6,307,906 |

A second set of builds measures the work between phase boundaries. Each
number is a median of six trials in milliseconds, except the sync counts.
Write includes opening the planned inputs and finishing the encoder.
Verify reads the stage back. Open builds a browsable document. A zero in
the TAR Open column is the time to return the report, rounded to the nearest
tenth of a millisecond. Sync time sums all instrumented storage flushes in a
trial, including calls within other phases. Publication gives the verified
archive its final name. These columns overlap and omit planning and startup,
so adding them does not give the total.

| Host | Format | Write | Verify | Open | Sync calls | Sync ms | Publish |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Linux x64 | TAR | 820.0 → 900.0 | 50.7 → 74.0 | 142.2 → 0.0 | 3 → 5 | 171.5 → 158.7 | 0.3 → 0.2 |
| Linux x64 | TAR.GZ | 91.1 → 84.8 | 30.1 → 29.5 | 33.1 → 0.0 | 3 → 3 | 6.9 → 7.1 | 0.3 → 0.3 |
| Linux x64 | ZIP | 333.1 → 330.4 | 78.1 → 75.9 | 22.3 → 16.6 | 3 → 3 | 8.3 → 7.8 | 0.3 → 0.3 |
| macOS ARM64 | TAR | 977.9 → 955.4 | 29.3 → 45.0 | 53.4 → 0.0 | 3 → 5 | 18.3 → 30.7 | 0.7 → 0.7 |
| macOS ARM64 | TAR.GZ | 75.0 → 67.8 | 24.4 → 24.4 | 26.6 → 0.0 | 3 → 3 | 10.5 → 11.2 | 0.7 → 0.8 |
| macOS ARM64 | ZIP | 265.6 → 266.7 | 47.4 → 45.3 | 11.8 → 8.8 | 3 → 3 | 11.5 → 10.6 | 0.7 → 0.7 |

Reading back a TAR.GZ used to be followed by a second pass to open a
document the command discarded. Removing that pass saves about 27–33 ms on
these inputs. For large TAR files, paging the plan costs extra writes and
two more syncs for private storage. Omitting the document recovers that time
on both hosts. Flushing a large stage is still a significant cost on Linux.
The writer keeps file synchronization and the same no-replace publication
path. A partial write, changed input, failed flush, verification failure or
competing destination must stop publication.

Here is a separate comparison with ouch 0.8.3. We used two warm-ups per
command and all six orders twice, with the same source folders and output
volume. Values are median wall times in milliseconds. Each run checked
contents outside the timer. These are paired development tests on busy
hosts. They should be compared within a row, separately from the low-load
Mac run.

| Host | Format | Previous afc | New serial afc | ouch | New / ouch |
| --- | --- | ---: | ---: | ---: | ---: |
| Linux x64 | TAR | 1531.5 | 1434.8 | 1469.0 | 0.98× |
| Linux x64 | TAR.GZ | 193.1 | 161.8 | 115.7 | 1.40× |
| Linux x64 | ZIP | 467.2 | 458.1 | 386.2 | 1.19× |
| macOS ARM64 | TAR | 1524.4 | 1494.9 | 1643.6 | 0.91× |
| macOS ARM64 | TAR.GZ | 201.2 | 167.3 | 128.1 | 1.31× |
| macOS ARM64 | ZIP | 441.0 | 440.6 | 408.8 | 1.08× |

### TAR creation memory

The largest increase used to come after verification. The CLI retained
the original inventory while building the new document. Here is median
resident memory in MiB at successive checkpoints for the 39,522-entry
Rust tree, plus the largest live byte count across the report's private
files in MiB.

| Host | Old inventory | Old plan ready | Old verified | Old opened | New scan | New verified | New scratch |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Linux x64 | 40.6 | 44.9 | 49.2 | 112.2 | 16.7 | 18.6 | 17.6 |
| macOS ARM64 | 51.5 | 55.4 | 61.6 | 131.7 | 21.0 | 26.8 | 19.6 |

The next experiment uses a deterministic synthetic tree at three sizes.
For a million entries it has 997,999 files, 1,001 directories and 1,000
links. Each row is a single old/new pair, including verification and
publication. The two outputs were byte-identical. Python, GNU tar and
bsdtar each checked the complete tree. The Linux scratch column samples
open private files and is a lower bound. It excludes the archive being
built beside the destination. macOS has no corresponding descriptor
sample here. No run left temporary payloads or sessions behind.

| Host | Entries | Wall s | CPU s | Peak MiB | TAR bytes | Scratch MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Linux x64 | 3,214 | 0.135 → 0.114 | 0.120 → 0.104 | 24.1 → 16.9 | 4,608,000 | 0.0 → 0.0 |
| Linux x64 | 100,000 | 4.028 → 3.582 | 3.878 → 3.475 | 283.8 → 20.9 | 143,267,840 | 0.0 → 46.9 |
| Linux x64 | 1,000,000 | 141.717 → 133.781 | 83.029 → 77.126 | 2255.9 → 17.3 | 1,432,586,240 | 722.0 → 473.2 |
| macOS ARM64 | 3,214 | 0.108 → 0.120 | 0.084 → 0.104 | 23.8 → 17.1 | 4,608,000 | — |
| macOS ARM64 | 100,000 | 3.041 → 3.218 | 3.004 → 3.169 | 305.8 → 20.2 | 143,267,840 | — |
| macOS ARM64 | 1,000,000 | 138.539 → 137.836 | 58.467 → 56.036 | 2582.2 → 20.8 | 1,432,586,240 | — |

Peak memory at one million entries fell from more than 2 GiB to 17–21 MiB.
The trade-off is temporary disk space. The writer streams plan and
verification records through private pages. It retains page seals, active
directory state and warnings. Selecting a source that could contain
scratch storage disables spilling. [Memory bounds and exceptional
cases](../architecture.md#plan-once-and-verify-the-stage) explain why these
measurements are not a process-wide memory cap. The desktop, JSON, filters,
presets and post-creation commands still use the full plan.

### ZIP worker counts

The serial baseline here includes the earlier buffer changes. Values are
median wall times in milliseconds. Each row used two warm-ups and ten
measured orders, shuffled with a fixed seed. We repeated the tiny case
with 100 measured orders because startup noise dominated the short Linux
runs. Both samples are in the raw results. Max is six workers on Linux and
eight on the Mac. The setting is an upper bound. Single and tiny jobs
always use the serial path. Change compares Max with the previous serial
writer.

| Host | Input | Old | 1 | 2 | 4 | Max | ouch | Change | Max / ouch |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Linux x64 | compiler | 468.34 | 471.40 | 333.45 | 272.85 | 259.34 | 390.88 | -44.6% | 0.66× |
| Linux x64 | mixed | 197.44 | 193.14 | 181.45 | 150.47 | 175.65 | 169.13 | -11.0% | 1.04× |
| Linux x64 | noise | 366.40 | 370.53 | 205.45 | 128.88 | 110.73 | 325.48 | -69.8% | 0.34× |
| Linux x64 | single | 293.60 | 289.69 | 285.69 | 289.60 | 298.19 | 270.87 | +1.6% | 1.10× |
| Linux x64 | tiny | 9.49 | 9.55 | 9.47 | 9.46 | 9.45 | 3.11 | -0.4% | 3.04× |
| macOS ARM64 | compiler | 352.77 | 355.63 | 239.15 | 204.78 | 187.32 | 319.99 | -46.9% | 0.59× |
| macOS ARM64 | mixed | 113.83 | 112.95 | 93.10 | 84.37 | 79.85 | 101.79 | -29.9% | 0.78× |
| macOS ARM64 | noise | 245.09 | 240.97 | 133.55 | 87.89 | 68.52 | 236.76 | -72.0% | 0.29× |
| macOS ARM64 | single | 199.65 | 200.28 | 196.86 | 192.46 | 199.66 | 181.18 | +0.0% | 1.10× |
| macOS ARM64 | tiny | 17.35 | 17.29 | 17.26 | 17.12 | 17.41 | 6.98 | +0.4% | 2.49× |

| Host | Input | CPU ms, old → Max | Peak MiB, old → Max | ZIP bytes | Private bytes, Max | Stage + private bytes, Max |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Linux x64 | compiler | 456.7 → 528.8 | 25.3 → 25.3 | 6,307,906 | 509 | 6,308,415 |
| Linux x64 | mixed | 178.4 → 190.5 | 31.5 → 31.5 | 6,777,204 | 823 | 6,778,027 |
| Linux x64 | noise | 348.6 → 441.6 | 31.5 → 31.5 | 16,791,176 | 823 | 16,791,709 |
| Linux x64 | single | 278.8 → 278.6 | 52.6 → 52.6 | 12,587,025 | 533 | 12,587,558 |
| Linux x64 | tiny | 7.2 → 7.2 | 21.1 → 21.1 | 812 | 823 | 1,635 |
| macOS ARM64 | compiler | 340.5 → 427.4 | 20.7 → 25.6 | 6,307,906 | 1,395 | 6,308,827 |
| macOS ARM64 | mixed | 100.5 → 115.9 | 15.1 → 23.4 | 6,777,204 | 654 | 6,777,858 |
| macOS ARM64 | noise | 231.9 → 311.5 | 14.9 → 31.1 | 16,791,176 | 654 | 16,792,121 |
| macOS ARM64 | single | 185.3 → 183.8 | 15.0 → 14.9 | 12,587,025 | 945 | 12,587,970 |
| macOS ARM64 | tiny | 9.4 → 9.3 | 14.7 → 14.5 | 812 | 945 | 1,757 |

CPU is the median of user plus system time. RSS is the largest measured
peak. The last two columns come from a separate 2 ms sampling pass over
named files. They show logical sizes, including the final ZIP in the last
column. Short-lived files can fall between samples. Workers hold their
payloads in memory.

The compiler tree scales on both hosts. Independent incompressible files
benefit too. The mixed tree contains two files over the 2 MiB worker
limit. They drain the queue and stream through the writer. Four workers
beat six here on Linux. At the maximum the mixed case took 4% longer than
ouch on Linux. One large member has no independent work, and process
startup and verification still make very small archives slower than ouch.
The writer does not change compression levels or omit verification to
close those gaps.

All `afc` worker counts produced the same bytes as the serial release for
each input. Python checked the inventory, supported metadata and contents,
and Info-ZIP tested the archives. A separate 65,537-entry ZIP crossed the
classic count limit on both hosts. Both writers produced the same
10,531,309 bytes, the ZIP64 count fields agreed, and classic mode refused to
publish the file. [How the writer bounds the queue](../architecture.md#zip-compression-in-input-order).

## Extracting with read-ahead

A second thread can now inflate a ZIP entry while the extraction loop
writes an earlier one. The [reader](../architecture.md#zip-extraction-read-ahead)
only uses the result after matching the complete compressed payload from
the current read. This costs a second read of eligible compressed data.
Small files stay on the serial path.

On Linux x86_64 the [six-case run](ouch-comparison/linux-x86_64/ordered/README.md)
at `83224c202` used 399 hyperfine samples. Times below are means in
milliseconds, including startup. All three preserving runs kept the
supported modification times and modes of every file and directory.
The ratio compares that afc run to the regular ouch command.

| Format | afc default | afc with metadata | ouch | Ratio | Calls with metadata |
| --- | ---: | ---: | ---: | ---: | ---: |
| TAR | 2,205.0 | 2,577.5 | 2,852.3 | 0.904 | 427,699 |
| TAR.GZ | 142.8 | 177.8 | 212.3 | 0.838 | 32,241 |
| ZIP | 207.9 | 278.0 | 269.5 | 1.031 | 67,412 |

For a closer look at ZIP, we ran the same bytes in
[72 groups](ouch-comparison/linux-x86_64/ordered/README.md#isolating-the-zip-worker)
balanced across every command order. The preserving run fell from
289.1 to 268.9 ms, a 7.0% improvement. Ouch took 268.2 ms. The ratio
was 1.003 with a paired 95% interval of 0.987–1.019. That comparison
does not establish which command is faster. Ouch retained the modes
but differed on 2,487 timestamps in this ZIP.

## macOS on one Apple silicon runner

We measured the [two builds on a single Mac](ouch-comparison/macos-arm64/ordered/README.md)
for [#887](https://github.com/stokaro/arcforge/issues/887). The original
M3 Pro was busy, so the baseline and the update both ran on a virtual M1
with three CPUs, 7 GiB of RAM and macOS 26.7.3. APFS enforced ownership.
The Rust 1.65.0 input inventories, ouch 0.8.3 and hyperfine 2.0.0 matched
the physical machine. All 23 case starts had a one-minute load below 3.
No build process appeared in the CPU samples.

These are wall medians in milliseconds from the
[first updated pass](ouch-comparison/macos-arm64/ordered/ordered/README.md).
The metadata column restores the supported modification times and modes.
For each format all readers used one archive. The system columns use
bsdtar, Zip and UnZip, with the regular command first.

| Workload | afc | With metadata | ouch | ouch quiet | System | System quiet |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Create TAR | 1,438.2 | — | 1,955.3 | 1,595.9 | 1,540.8 | 2,071.2 |
| Extract TAR | 6,288.4 | 8,307.4 | 9,030.7 | 9,179.7 | 7,432.7 | 7,282.7 |
| Create TAR.GZ | 219.2 | — | 173.7 | 161.7 | 644.8 | 628.8 |
| Extract TAR.GZ | 395.7 | 611.9 | 679.6 | 577.4 | 485.2 | 480.1 |
| Create ZIP | 402.8 | — | 482.4 | 406.7 | 633.0 | 648.4 |
| Extract ZIP | 480.1 | 752.1 | 595.0 | 639.2 | 784.3 | 597.0 |

ZIP creation improved in both passes. TAR.GZ creation still took 1.26×
and 1.16× as long as ordinary ouch. For TAR and TAR.GZ, bsdtar restored
metadata faster than afc on both passes. Preserving ZIP extraction took
1.26× and 1.08× as long as ordinary ouch. Only afc with metadata and
UnZip reproduced every checked ZIP time and mode. Ouch differed on 2,487
times. All commands reproduced the contents and link targets.

[Repeated measurements](ouch-comparison/macos-arm64/ordered/README.md#variability)
show considerable variation even on this otherwise idle runner. The same
ouch binary took 132.8 to 201.0 ms to create TAR.GZ across the passes.
A second job [alternated commands on a single Mac](ouch-comparison/macos-arm64/ordered/alternating.md)
for 258 more timings. Both builds and ouch matched the first job
byte for byte. Each extraction used one fixed archive per format.
The update created ZIP faster in 12 of 12 rounds and restored metadata
faster in 29 of 30 rounds. TAR.GZ creation still took 1.21 times as
long as ouch. For default TAR.GZ extraction the paired median ratio
was 1.033, with four wins in ten rounds. The 40% increase in the first
passes did not repeat. Ouch matched ZIP file times in this job but
differed on all 324 directory times. See the
[four-file check](ouch-comparison/macos-arm64/ordered/alternating.md#a-four-file-timestamp-check)
for the effect of ZIP timestamps.

## Reproduce

Use the unpacked package's archive with its SHA-256 sidecar beside it,
Python 3.11 or later, Git, ouch and hyperfine 2.0 or later, and the
system's `tar`, `zip` and `unzip` in `/usr/bin` or `/bin`. The driver
unpacks the package after it checks the sidecar, clones the Rust 1.65.0 tag
(or copies `--rust-clone`, an existing `git clone -b 1.65.0 --depth 1`),
makes the inputs, checks every command's output and runs hyperfine. It
needs about 1.5 GB of free space in the output folder.

```sh
python3 -B scripts/benchmark_ouch_comparison.py \
    --package dist-free/arcforge-0.1.0-dev-aarch64-apple-darwin-free.zip \
    --source "$(git rev-parse HEAD)" \
    --ouch "$OUCH" --hyperfine "$HYPERFINE" \
    --output "$NEW_DIR"
```

`--cli PATH` replaces `--package` for a binary that is not from a package,
and the report says so. `--case` runs one case, `--runs` and `--warmup`
change hyperfine's counts for a quick trial, and `--max-load 0` skips the
wait for a quiet machine. The driver writes `report.json`, `summary.md` (the
table on this page) and hyperfine's exports in `raw/`, and exits with 1 when
a command fails the round trip. `scripts/test_benchmark_ouch_comparison.py`
checks its commands, readers and table without running the tools.

The six cases ran with the driver as added in 85ee2c945 (SHA-256
`762762b3045062e54868a22f659dc23be51f8e475a1920efc371f655a757a825`).

## Raw evidence

Each host's folder holds the driver's `report.json` (host, tools and their
SHA-256, inputs, every validation, load before and after each case) and
hyperfine's JSON export of each case:
[macOS arm64](ouch-comparison/macos-arm64/report.json),
[Linux x86_64](ouch-comparison/linux-x86_64/report.json).
`afc-tar-create.json` is the separate timing of the TAR create that failed
the round trip, and `afc-read-steps.json` times `afc list` and `afc test`.
`create-speed.json` holds the syscall counts and timings of [creating an
archive](#creating-an-archive). Each host's `final` folder holds the
driver's report and hyperfine's exports of [after all the speed
work](#after-all-the-speed-work), and `create-split.json` the timings of
each create beside `afc test` with, on Linux, `strace` summaries of the
creates and extractions and, on macOS, the full flush timings; `load.json`
on macOS is the load sampled each minute during the run. `profile.json` holds the syscall counts, flush times and GNU time figures
of the profile runs on Linux, and the BSD time figures and Time Profiler
shares on macOS. `metadata-order.json` on Linux traces the metadata bug,
and `metadata-fix.json` on each host holds the timings before and after
d3d52d570 and the checks of the extracted trees. For the Deflate work,
`deflate-levels.json` holds every run of the backend comparison,
`deflate-parallel.json` every run of the gzip writers and
`deflate-afc.json` the end-to-end report (tools and their SHA-256, inputs,
validations, hyperfine's summary of each round); `deflate-floor.json` on
Linux holds hyperfine's exports of the TAR create, the `afc test` and the
TAR.GZ create without the other builds. `deflate-ways.json` holds every
run of [each level's encoder](#each-levels-encoder) and `deflate-files.json`
the corpus file by file at levels 1 and 2. The programs are in
[`research/deflate-backends`](../../research/deflate-backends/README.md).
