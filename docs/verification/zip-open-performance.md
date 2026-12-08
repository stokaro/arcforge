# ZIP indexing and payload measurements

The measurements use clean source
[`add829cd`](https://github.com/stokaro/arcforge/commit/add829cd0adaebf81b4c2ce42d963e7626836971)
on an Apple M3 Pro with 11 logical CPUs, 36 GiB RAM, and macOS 27.2.1
(build 26B131). These are local observations from December 8, 2026.
The timed reads use a warmed file cache. Use the same host and corpus for
comparisons.

## Indexing and cancellation

Run the ignored release tests sequentially. The tests generate and discard
their own fixtures. Rust 1.100.1, the committed lockfile, and measurement
scale 1 were used.

```sh
export ARCFORGE_MEASURE_SCALE=1
cargo test --locked --release -p arcforge-core --lib measure_zip64_with_many_entries -- --ignored --nocapture --test-threads=1
cargo test --locked --release -p arcforge-core --lib measure_split_zip_and_byte_split -- --ignored --nocapture --test-threads=1
```

| Generated archive | Open | First progress | Longest progress gap | Cancel at 50% | Cancel at 95% |
| --- | ---: | ---: | ---: | ---: | --- |
| ZIP64, 200,000 entries with 300-byte comments | 9,621 ms | 34 ms | 565 ms | 327 ms | 334 ms |
| Classic split ZIP, 65,000 entries across 8 parts | 2,425 ms | 15 ms | 196 ms | 27 ms | Finished before cancel |
| ZIP64, 200,000 entries cut into 4 numbered chunks, about 78 MiB | 12,683 ms | 16 ms | 656 ms | 333 ms | 469 ms |

Each row uses one full open. The two cancellation attempts start separate
opens and use delays derived from that row's full-open time. The cancellation
columns report elapsed time from the request until the operation returned.
An operation that finished before the request yields no cancellation latency.
The tests both passed. The numbered-chunk open reports Copying before the
ZIP64 reading, checking, verifying, and listing phases.

### Repeat the indexing measurements on Linux

Run CI with the `zip_index_benchmark` input on the commit to measure.
This dispatch runs the benchmark job on Ubuntu 24.04 x64. It sets scale 1,
runs the two ZIP tests sequentially, and gives each invocation up to five
minutes. On Linux, pass a new output directory to
`bash scripts/measure_zip_index.sh output-directory`.

The artifact identifies the commit, whether the source was dirty, the
toolchain, runner image, CPU, and memory. The test logs record open duration, gaps in progress, and
cancel-to-return latency. All three archives must open at the expected
entry counts. The resource logs report maximum RSS for each test invocation
and the largest sampled scratch allocation, including generated inputs.
Fixture generation and cancellation attempts are included in those
resource figures. Scratch samples are taken about every 250 ms and can
miss shorter-lived files. This dispatch measures core indexing and
cancellation. Packaged payload rates are measured separately below.

The first hosted run built clean source
`77644a3960269f5e21c003d0ef7c5a242152367b` with Rust 1.100.1.
It used Ubuntu runner image `ubuntu24 20261129.29.1`, four logical CPUs
on an Intel Xeon Platinum 8573C, and 16,366,484 KiB reported memory.
[Run and raw measurements](https://github.com/stokaro/arcforge/actions/runs/48119799429/artifacts/16195750905)

| Generated archive | Open | First progress | Longest progress gap | Cancel at 50% | Cancel at 95% |
| --- | ---: | ---: | ---: | ---: | --- |
| ZIP64, 200,000 entries with 300-byte comments | 2,427 ms | 4.2 ms | 181 ms | 64 ms | Finished before cancel |
| Classic split ZIP, 65,000 entries across 8 parts | 453 ms | 2.2 ms | 100 ms | 8.3 ms | Finished before cancel |
| ZIP64, 200,000 entries across 4 numbered chunks, 78 MiB | 2,495 ms | 1.8 ms | 180 ms | 83 ms | Finished before cancel |

The standalone ZIP64 invocation reported a maximum RSS of 523,916 KiB and
a largest sampled scratch allocation of 82,632,704 bytes. The two split
cases share one invocation, which reported 606,332 KiB maximum RSS and
255,201,280 bytes of sampled scratch allocation.

## Selective and full payload checks

The unpacked ARM64 release archive had SHA-256
`80cf568a2a11105273777d1981fa0c77547cfaf84c3ba0a40eaf34197b89de46`.
Its build record identifies the same clean source. The checks run the shipped
`arcforge-cli` with an empty PATH. Fixture generation uses CPython 3.15.2 and
zlib 1.2.12. Each fixture has 80 Stored or Deflate members of exactly 1 MiB.
The requested member is ID 0, `member-000.bin`.

| Fixture | Verified payload | Median command time | Effective rate | Highest RSS | Archive bytes read |
| --- | ---: | ---: | ---: | ---: | ---: |
| Stored | 1 MiB | 29.925 ms | 33.42 MiB/s | 8.70 MiB | 1,065,348 |
| Stored | 80 MiB | 54.818 ms | 1,459.37 MiB/s | 8.89 MiB | 83,909,804 |
| Deflate | 1 MiB | 34.586 ms | 28.91 MiB/s | 8.73 MiB | 1,065,668 |
| Deflate | 80 MiB | 53.170 ms | 1,504.61 MiB/s | 8.97 MiB | 83,935,404 |

Each row includes five measured invocations after one warm-up. Wall time
includes launch, archive open, payload check, and JSON output. Effective
rate divides the verified payload by median wall time. RSS is the largest
per-invocation macOS `time -l` result. There were no files observed under
the CLI's dedicated TMPDIR during polling. That observation does not bound
short-lived files between polls or disk use outside TMPDIR. Both commands
verified the requested members and left the source byte-identical.
[Raw samples and fixture digests](zip-open-performance-macos-arm64.json)

Generate the fixtures in a scratch directory with this script.

```python
import random
import zipfile

for compression, filename in (
    (zipfile.ZIP_STORED, "stored.zip"),
    (zipfile.ZIP_DEFLATED, "deflate.zip"),
):
    block = random.Random(43).randbytes(1024 * 1024)
    with zipfile.ZipFile(filename, "w", allowZip64=True) as archive:
        for index in range(80):
            info = zipfile.ZipInfo(
                f"member-{index:03d}.bin", (2026, 1, 15, 10, 30, 0)
            )
            archive.writestr(
                info, block, compress_type=compression, compresslevel=6
            )
```

For each fixture, run each command six times with `arc_cli` set to the
absolute path of the unpacked executable and `arc_tmp` to an empty,
private directory. Discard the first invocation. Capture stdout and
stderr in separate files per invocation.

```sh
/usr/bin/time -lp /usr/bin/env PATH= TMPDIR="$arc_tmp" "$arc_cli" test stored.zip --entry 0 --json
/usr/bin/time -lp /usr/bin/env PATH= TMPDIR="$arc_tmp" "$arc_cli" test stored.zip --json
```

Check `.data.report.outcome` for `verified`, `.data.report.verified` for 1
or 80, `.data.report.bytes_verified` for 1 or 80 MiB, and
`.data.report.whole_archive` for the expected selection. Compare each fixture's
SHA-256 before and after the commands. These samples cover local indexing,
cancellation, and payload checking. Cold reads, peak indexing memory and
scratch usage, and repeatability across the other release targets remain
unmeasured here.
