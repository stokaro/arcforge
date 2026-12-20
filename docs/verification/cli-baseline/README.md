# Command-line baseline on fixed hardware

These are the first measurements of the packaged command-line tool on two
machines that stay the same, for
[#673](https://github.com/stokaro/arcforge/issues/673). Later versions
measured on the same machines are compared with these numbers. The
[performance report](../../release.md#performance-report) describes what
`bench-package` measures.

## Build

| Item | Value |
| --- | --- |
| Commit | `d887841284db108a3f158ac7e784a79252083ef2` |
| CI run | [50521053433](https://github.com/stokaro/arcforge/actions/runs/50521053433), push to main |
| Linux package | `arcforge-0.1.0-dev-x86_64-unknown-linux-gnu.tar.gz`, variant full, SHA-256 `7877373e5947802ebb4b40aced2cb2317a2ac239d66c0186e7cb21cdbddfde88` |
| macOS package | `arcforge-0.1.0-dev-aarch64-apple-darwin-free.zip`, variant free, SHA-256 `a65afe95bd68aba2467c7eca1c6b88b0d1f87c8fe9fa6841773779b73efe9954` |
| Date | 2026-12-19, from 18:39 to 18:59 UTC |

The packages come from the artifacts `arcforge-x86_64-unknown-linux-gnu`
and `arcforge-aarch64-apple-darwin` of that run. The jobs that built them,
"Native x86_64-unknown-linux-gnu" and "Native aarch64-apple-darwin", passed.
The run's Windows ARM64 leg failed on an unrelated timing flake in one test,
`streaming_detects_replaced_source_before_writing_an_entry`. That leg does
not build these packages.

## Machines

| Folder | Machine | CPU | Memory | Disk | OS |
| --- | --- | --- | --- | --- | --- |
| [linux-x86_64](linux-x86_64/machine.md) | MacBook Air 2020 (MacBookAir9,1) running Linux | Intel Core i7-1060NG7, 4 cores, 8 threads | 16 GB | Internal NVMe SSD, ext4 | Ubuntu 26.04.1 LTS |
| [macos-arm64](macos-arm64/machine.md) | MacBook Pro (Mac17,8) | Apple M5 Pro, 18 cores | 48 GB | Internal SSD, APFS | macOS 27.2.1 (26B131) |

Each `machine.md` has the details, the background load and the
temperatures. Windows was not measured: no Windows x64 PC that stays the
same was available.

## Method

On each machine a fresh clone of the repository at the commit held the
downloaded package files, in `dist` on Linux and in `dist-free` on macOS.
On macOS a push run without signing packages the free variant, so the
command names it. Rust was 1.100.1. Each command ran three times, one
minute apart, with a new report folder each time:

```sh
cargo xtask bench-package --target x86_64-unknown-linux-gnu --variant full --report ../perf-1
cargo xtask bench-package --target aarch64-apple-darwin --variant free --report ../perf-1
```

Then the temporary disk use of a RAR extraction was measured as the issue
describes, with the `afc` of the unpacked package:

```sh
mkdir -p in && cp -R SOURCE_FOLDERS in/
df -k . | tail -1 > start.txt
afc create --format rar --json -- big.rar in > create.json
( while true; do df -k . | tail -1; sleep 0.2; done ) > df.log &
afc extract big.rar --output out --json > extract.json; kill %1
```

`afc create` takes the archive name as its first argument. The issue's
`--output big.rar` form is older than the `afc` command line.

The source folders were system files, not personal files:

- Linux: `/usr/share/libreoffice`, `/usr/share/locale-langpack`,
  `/usr/share/ibus`, `/usr/share/mythes` and `/usr/share/backgrounds`,
  40,800 files and 53 symbolic links, 1,071,008 KiB on disk.
- macOS: `/System/Library/Fonts` and `/System/Library/Desktop Pictures`,
  631 files, 1,328,104 KiB on disk.

On Linux every command ran under the machine's shared benchmark lock. On
macOS the commands ran only while no test virtual machine was running.

The spread of a row is the largest of the three runs' medians minus the
smallest, divided by the smallest. Each run's median comes from three
samples, except creation, which is one sample per run.

Each machine folder holds `run-1` to `run-3` with `report.json` and
`summary.md`, then `start.txt`, `df.log`, `create.json` and
`extract.json` from the disk-use check. In `create.json` and
`extract.json` the absolute destination path is replaced with the name
given on the command line, and the list of completed entry numbers is on
one line. `df.log` is complete. `first-attempt` holds the reports of the
first set of runs, which was repeated as explained below.

## Results: Linux x86_64

All three runs ended with the table and exit status 0. Every row's spread
is under 20 %; the largest is 19.4 %, for the RAR preview.

| Format | Operation | Run 1 ms | Run 2 ms | Run 3 ms | Spread |
| --- | --- | ---: | ---: | ---: | ---: |
| zip | create | 479.3 | 558.8 | 499.6 | 16.6 % |
| zip | list | 16.6 | 15.4 | 17.6 | 14.3 % |
| zip | preview | 14.3 | 14.1 | 14.2 | 1.4 % |
| zip | test | 50.2 | 48.5 | 48.6 | 3.5 % |
| zip | extract | 83.1 | 84.8 | 86.0 | 3.5 % |
| 7z | create | 5,872.7 | 5,694.5 | 5,785.9 | 3.1 % |
| 7z | list | 13.3 | 15.7 | 13.4 | 18.0 % |
| 7z | preview | 12.1 | 13.3 | 13.0 | 9.9 % |
| 7z | test | 204.9 | 209.2 | 210.3 | 2.6 % |
| 7z | extract | 240.7 | 245.8 | 249.3 | 3.6 % |
| tar.gz | create | 285.8 | 259.7 | 301.5 | 16.1 % |
| tar.gz | list | 37.0 | 35.9 | 37.9 | 5.6 % |
| tar.gz | preview | 47.2 | 48.8 | 52.9 | 12.1 % |
| tar.gz | test | 51.5 | 53.6 | 54.8 | 6.4 % |
| tar.gz | extract | 48.1 | 48.6 | 49.3 | 2.5 % |
| tar.zst | create | 572.8 | 626.2 | 563.4 | 11.1 % |
| tar.zst | list | 95.4 | 86.6 | 89.2 | 10.2 % |
| tar.zst | preview | 145.5 | 137.9 | 137.3 | 6.0 % |
| tar.zst | test | 153.1 | 160.3 | 159.7 | 4.7 % |
| tar.zst | extract | 82.8 | 81.3 | 78.8 | 5.1 % |
| rar | create | 2,430.0 | 2,380.1 | 2,504.1 | 5.2 % |
| rar | list | 16.8 | 14.5 | 16.9 | 16.6 % |
| rar | preview | 12.3 | 10.3 | 11.0 | 19.4 % |
| rar | test | 74.8 | 78.3 | 67.5 | 16.0 % |
| rar | extract | 70.7 | 74.1 | 69.6 | 6.5 % |

Cancellation: the 2 GiB bzip2 test stopped 6.6, 5.3 and 7.1 ms after its
1,000 ms deadline, under the 500 ms limit.

The first set of runs, 18:39 to 18:43 UTC, had six rows over 20 %: zip
list 26.6 %, 7z list 45.1 %, 7z preview 41.5 %, 7z test 21.3 %, tar.gz
create 36.2 % and tar.zst create 29.9 %. Four of them, 7z list, preview
and test and tar.gz create, are slow in the third run. The system journal
shows that a timer on this machine, which writes host metrics every five
minutes, ran a job from 18:42:40 to 18:42:57 UTC, during that run. Each job
takes about 16 s and 3.4 to 4.3 s of CPU time. The other two rows, zip list
and tar.zst create, were not explained. The repeat at 18:49 to 18:52 UTC,
at a one-minute load of 1.0 to 1.4, fell between two such jobs and is the
baseline above.

## Results: macOS arm64

All three runs ended with the table and exit status 0. 22 of the 25 rows
are under 20 %. Three are over: zip create 47.4 %, zip extract 25.2 % and
tar.gz extract 24.9 %.

| Format | Operation | Run 1 ms | Run 2 ms | Run 3 ms | Spread |
| --- | --- | ---: | ---: | ---: | ---: |
| zip | create | 594.0 | 403.0 | 431.1 | 47.4 % (over 20 %) |
| zip | list | 12.7 | 12.8 | 12.6 | 1.6 % |
| zip | preview | 10.9 | 12.2 | 11.1 | 11.9 % |
| zip | test | 28.9 | 27.6 | 29.6 | 7.2 % |
| zip | extract | 149.9 | 119.7 | 135.0 | 25.2 % (over 20 %) |
| 7z | create | 1,954.6 | 1,993.9 | 1,975.9 | 2.0 % |
| 7z | list | 9.6 | 9.6 | 9.5 | 1.1 % |
| 7z | preview | 9.4 | 9.4 | 7.9 | 19.0 % |
| 7z | test | 101.2 | 99.8 | 101.1 | 1.4 % |
| 7z | extract | 199.4 | 207.8 | 198.1 | 4.9 % |
| tar.gz | create | 104.3 | 104.4 | 121.4 | 16.4 % |
| tar.gz | list | 21.5 | 20.1 | 20.9 | 7.0 % |
| tar.gz | preview | 28.5 | 27.5 | 29.6 | 7.6 % |
| tar.gz | test | 30.6 | 30.2 | 31.3 | 3.6 % |
| tar.gz | extract | 104.8 | 98.4 | 122.9 | 24.9 % (over 20 %) |
| tar.zst | create | 258.4 | 239.2 | 239.5 | 8.0 % |
| tar.zst | list | 38.0 | 41.3 | 36.8 | 12.2 % |
| tar.zst | preview | 56.2 | 58.4 | 56.2 | 3.9 % |
| tar.zst | test | 63.7 | 62.2 | 62.1 | 2.6 % |
| tar.zst | extract | 115.7 | 114.3 | 110.4 | 4.8 % |
| rar | create | 625.8 | 667.3 | 586.9 | 13.7 % |
| rar | list | 9.6 | 10.7 | 9.6 | 11.5 % |
| rar | preview | 7.9 | 7.9 | 7.9 | 0.0 % |
| rar | test | 29.1 | 30.5 | 29.0 | 5.2 % |
| rar | extract | 113.6 | 114.0 | 116.8 | 2.8 % |

Cancellation: the 2 GiB bzip2 test stopped 9.2, 8.6 and 9.4 ms after its
1,000 ms deadline, under the 500 ms limit.

The first set of runs, 18:46 to 18:50 UTC, had 16 rows over 20 %, up to
193 % for zip extract. The one-minute load was 5.0 to 7.4, and the
benchmark's temporary folder was inside the home folder, where Spotlight
indexes new files. The repeat waited for a one-minute load under 3 and used
a temporary folder that Spotlight skips; it is the baseline above. Its
extraction medians are 98 to 208 ms; in the first set they were 139 to
631 ms.

The three rows still over 20 % all write to disk. Other programs on this
shared machine used CPU during every run: `fseventsd` about one full core,
a Go language server up to 132 % and OrbStack up to 52 %. The cause of
the remaining spread was not isolated. The issue asks for one repeat, so
these rows stay as measured. Treat a change in them as a regression only
if more runs confirm it.

## Results: temporary disk use

The limit is the free space in `start.txt`, minus the size of `big.rar`,
minus the size of the extracted folder, minus 10 % of those two sizes. The
issue does not say what the 10 % applies to; 10 % of the free space would
allow tens of gigabytes and test nothing. Sizes are in KiB, as `df -k`
reports them.

| Item | Linux x86_64 | macOS arm64 |
| --- | ---: | ---: |
| Free space at start | 792,903,976 | 122,566,588 |
| `big.rar` | 333,675 (341,682,709 bytes) | 1,000,718 (1,024,735,063 bytes) |
| Extracted folder, `du -sk` | 1,071,008 | 1,328,104 |
| Limit | 791,358,825 | 120,004,884 |
| Lowest free space in `df.log` | 791,500,692 | 120,225,424 |
| Margin above the limit | 141,867 | 220,540 |
| Fall from the start | 1,403,284 | 2,341,164 |
| `big.rar` plus extracted folder | 1,404,683 | 2,328,822 |
| Extraction time | 5.3 s | 1.0 s |
| Samples in `df.log` | 31 | 10 |
| Result | Pass | Pass |

On both machines the lowest free space is the last sample, after the
extraction ended. Free space fell by the size of the RAR and of the
extracted files and no more, apart from about 12 MiB on the Mac, which
shares its APFS container with other programs. No sample shows a second
copy of the output.

Observations from the check:

- The Linux sources compress well, so its RAR is 326 MiB, not about 1 GB.
  The extraction still wrote 999,179,956 bytes. The macOS RAR is 977 MiB.
- RAR creation does not store links: `create.json` on Linux reports the 53
  symbolic links as skipped. The 40,800 regular files extracted equal to
  the input.
- A first Linux attempt with `/usr/share/fonts` stopped before writing
  anything: that folder holds both `cMap` and `cmap`, and `afc create`
  refuses two inputs whose archive names differ only in case.
- On macOS, 12 font names in the source are in decomposed Unicode form.
  They were extracted in composed form. All 631 files match the input by
  content.

## Comparing later versions

Run the same commands on the same machines from a clean clone of the new
commit, wait one minute between runs, and compare each row's median with
the tables above. On the Linux machine, start the three runs just after a
host-metrics job ends (the jobs start at 2 min 40 s, 7 min 40 s and so on
past each hour); the set takes about three minutes and then fits between
two jobs. A difference larger than that row's spread here is worth a look.
On macOS, repeat the runs before calling a change in zip create, zip
extract or tar.gz extract a regression. Repeat the disk-use check with the
same source folders and the same limit.
