# Provider workflows

These tests exercise [detection and nesting](../architecture.md#sources-detection-and-nesting) through the same registry used to open user files. They run in the ordinary core suite. From the repository root, run

```sh
cargo test --locked -p arcforge-core -- switching_between_installer mapped_partition_reads nested_save_
```

All five tests passed in the full edition on Debian on ARM64 and x86-64 with Rust 1.100.1. The wider run below passed 112 tests on each host. Neither run executed an installer or mounted the test image.

```sh
cargo test --locked -p arcforge-core -- archive::provider_tests::nsis:: archive::source::tests::filesystems:: archive::source::tests::partitions:: nested_save_
cargo clippy --locked -p arcforge-core --all-targets --all-features -- -D warnings
```

## Two views of one installer

The [NSIS fixture generator](../../research/installer-fixtures/nsis.py) puts the file payload after a resource-only PE image. The [view test](../../crates/core/src/archive/provider_tests/nsis.rs) opens `solid-lzma.bin` as an installer, selects the PE alternative, then reopens the installer through the PE view's alternatives. Each open creates a distinct snapshot. Returning to the installer restores its location and metadata revision. Each reader exports its own entry by ID, even after the selection has changed. The French RCDATA resource contains `Carnet` and a newline. Both installer reads recover the 80 repetitions in the second guide. The original bytes stay intact.

## A partition with real bytes beyond its end

The [mapped image test](../../crates/core/src/archive/source/tests/filesystems.rs) appends a physical sector to `journal.img` without extending the MBR partition. It observes every positional read at the backing source. The disk reader may read the entire image. Opening the partition narrows the allowed interval to 2,880 sectors of 512 bytes starting at sector 2,048. The test allows zero temporary bytes. It drops the parent and checks a long file name, an empty file, a text file and a multi-cluster pattern. A second boot sector claiming 2,881 sectors must fail before reading any of the extra bytes.

## Saving one of two identically named children

The [nested save tests](../../crates/core/src/archive/source/tests.rs) rename a file in the second of two `child.zip` entries. They stage the replacement by entry ID through `middle.zip`, publish a separate outer archive and reopen both paths. The first member stays byte-identical. The second matches the edited copy. A separate case cancels the save from its review callback after the staging copy has passed verification. The original and the edited child keep their bytes. The destination directory contains exactly the same names as before the save. A different parent, a conflicting edit or a changed child is also refused.

## Listing, preview and streaming

A large child archive costs more to open than it costs to read a file once it is open. In these runs, listing the stored ZIP took less than 1 ms. Opening it inside another ZIP took 27 ms on ARM64 and 76 ms on x86-64 at the median. Both paths returned the same first 8 MiB. A late file in the solid 7z had the opposite cost profile. Listing took less than 1 ms but previewing 23 bytes required decoding the entire prefix.

The tables report the median and range of three runs. Max RSS is the largest process peak across the three runs, including the test harness and all three operations. The [driver and probe at c9859042b](https://github.com/stokaro/arcforge/commit/c9859042b33999402f7bf5ab8ce41a79a9a8fc5b) started a fresh release process for each job, built with Rust 1.100.1. Both containers used GNU time. The page cache was warm from checking the inputs. These measurements exclude the desktop, UI scheduling and durable writes. The two hosts have different resources.

### Debian 12 on ARM64

| Input | List (ms) | Preview (ms) | Stream (MiB/s) | Max RSS (MiB) |
| --- | ---: | ---: | ---: | ---: |
| Small ZIP | 0.155 (0.134–0.396) | 0.025 (0.021–0.029) | 0.39 (0.38–0.40) | 12.72 |
| NSIS | 3.116 (3.031–3.288) | 0.085 (0.083–0.089) | 21.70 (21.15–24.38) | 19.29 |
| ZIP | 0.201 (0.194–0.208) | 1.112 (1.070–1.120) | 7522.00 (7515.53–7532.33) | 20.43 |
| Solid 7z | 0.159 (0.155–0.172) | 24.292 (24.212–24.532) | 4250.45 (3141.74–4306.30) | 21.01 |
| Nested ZIP | 27.376 (27.317–28.656) | 1.347 (1.317–1.373) | 6920.64 (6620.20–6966.84) | 21.13 |

The stop took 9 (9–10) µs for ZIP extraction and 82 (70–109) µs for the solid preview.

[Raw observations on ARM64](provider-workflows-linux-arm64.json) were collected on Linux 7.2.12 with a nine-CPU quota and 11 GiB of memory.

### Debian 13 on x86-64

| Input | List (ms) | Preview (ms) | Stream (MiB/s) | Max RSS (MiB) |
| --- | ---: | ---: | ---: | ---: |
| Small ZIP | 0.437 (0.433–0.658) | 0.133 (0.131–0.140) | 0.07 (0.06–0.07) | 15.04 |
| NSIS | 7.440 (7.390–8.071) | 0.221 (0.200–0.231) | 7.33 (7.32–10.50) | 22.19 |
| ZIP | 0.594 (0.579–0.619) | 5.406 (5.189–5.423) | 1947.50 (1740.32–1963.50) | 22.57 |
| Solid 7z | 0.378 (0.370–0.410) | 47.704 (47.080–49.176) | 1659.34 (1646.69–1742.28) | 22.91 |
| Nested ZIP | 75.627 (72.137–76.923) | 5.326 (5.129–5.382) | 1879.53 (1874.90–2005.98) | 23.61 |

The stop took 30 (25–32) µs for ZIP extraction and 448 (437–468) µs for the solid preview.

[Raw observations on x86-64](provider-workflows-linux-x64.json) were collected on Linux 7.0.0-42 with six logical Xeon E-2276G CPUs at 3.80 GHz.

### What the measurements include

| Input | Archive bytes | Preview | Stream |
| --- | ---: | --- | --- |
| Small ZIP | 127 | 11 bytes in `notes.txt` | Same file |
| [NSIS installer](../../tests/fixtures/nsis/solid-lzma.bin) | 6,426 | 2,160 bytes in `Guides/Second.txt` | Same file |
| ZIP with 16 stored members | 134,219,318 | First 8 MiB member | Same file |
| Solid 7z | 19,756 | Last 23 bytes after a 128 MiB prefix | The 128 MiB prefix |
| ZIP containing the whole stored ZIP | 134,219,438 | First 8 MiB member of the child | Same file |

Listing starts with format detection and ends when the snapshot is ready. It includes opening the parent and making the child seekable for the nested case. The traversal budget counted exactly 134,219,318 temporary bytes for that child, zero for every other profile and zero after each close. The counter tracks reservations for temporary sources. For the child, the probe also opened the private file after timing, measured its actual size, closed that handle and checked that the path no longer existed after the snapshot was dropped. Input fixtures, preview memory and delivered files are accounted for separately.

Preview ends when the payload is available in memory. The independent stream includes setup, preflight, copying to a new file and finishing the reader. Rates use decoded bytes per second. Fixed overhead dominates the 11-byte stream. GNU time reports the child's peak resident size in KiB, which the driver converts to bytes. Neither throughput nor RSS is a bound for unrelated archives.

The two stop jobs request cancellation from the first progress callback at or beyond 32 MiB plus 64 KiB. All twelve stopped at 33,619,968 bytes. The time runs from that callback to the operation returning a canceled result. The driver checks the exact prefix retained by the interrupted ZIP extraction, including the last 64 KiB of a new member. It also runs full extraction and preview, first and repeated, in separate jobs. Both reports include the input digests, byte counts and individual timings.

### Reproduce the results

The normal pull request suite runs the small nested copy test and report checks. Run those checks separately with

```sh
cargo test --locked -p arcforge-core -- the_nested_measurement_streams_the_member_and_releases_the_copy
python3 -B -m unittest discover -s scripts -p test_measure_archive_transfers.py
```

For the longer measurement, use a Linux host with Python 3.11 or later, GNU time and space for the release build and fixtures. Choose a new report name.

```sh
python3 -B scripts/measure_archive_transfers.py --report transfers.json
```

The [driver](../../scripts/measure_archive_transfers.py) checks stream bytes and preview digests outside the timed interval. After each job it checks the file identities and contents of all inputs. The [release probe](../../crates/core/src/archive/provider_tests/transfer_response.rs) uses the application registry. No installer runs. The same five inputs had identical SHA-256 digests on both hosts.

Keep timing out of the pass criteria for ordinary changes. Use the [conformance corpus](../conformance.md) to compare provider outputs, the separate [ZIP64 stress workflow](../../.github/workflows/zip64-stress.yml) for large files and the [Quantum decoder's dedicated test target](../../crates/quantum/README.md) for its longer fuzz runs. These are independent checks and have separate reports.
