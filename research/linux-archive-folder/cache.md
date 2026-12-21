# Reusing a solid prefix on Linux

A user reading a late file may want to look back. A decoder reaching it
has already walked past earlier data. The mount can keep checked files
from that walk even when another member between them is too big to keep.
There is no second walk just to populate the cache.

## Cost

These are medians of five reads in **milliseconds** on Debian 12 arm64,
Rust 1.100.1, release profile. The [raw observations](cache.json) use
microseconds. The control is `26efc4277` with the same test driver.
Each comparison uses fresh sessions in the Linux volume adapter. It
excludes kernel transport, file-manager startup and archive opening.

| Format | Read | Before | After |
| --- | --- | ---: | ---: |
| Solid 7z | First byte of a 64 MiB member | 18.490 | 18.571 |
| | Seek to the last 128 KiB, then repeat | 0.013 / 0.012 | 0.014 / 0.013 |
| | Read all 64 MiB in a fresh session | 25.619 | 25.961 |
| | First 4 KiB request in the late file | 16.152 | 17.317 |
| | Look back across a 5 MiB gap, then repeat | 14.090 / 0.008 | 0.008 / 0.007 |
| Gzip TAR | First byte of a 64 MiB member | 14.487 | 14.114 |
| | Seek to the last 128 KiB, then repeat | 0.014 / 0.013 | 0.015 / 0.013 |
| | Read all 64 MiB in a fresh session | 22.940 | 22.523 |
| | First 4 KiB request in the late file | 7.958 | 9.072 |
| | Look back across a 5 MiB gap, then repeat | 6.525 / 0.008 | 0.009 / 0.008 |

Keeping the earlier member added about 1.1 ms to the first late read.
It saved a second decode of the prefix. This helps the return trip.
It does not establish a speedup for the first byte of a large compressed
member. These files contain repeated bytes, so compression and timings
will differ on other data. Do not extrapolate to cold storage.

## Repeat the check

Run on Linux from the repository root. For the control, use this test
driver with only [neighbors.rs](../../crates/core/src/archive/positioned/cache/neighbors.rs)
restored from the baseline in a second checkout. Use separate build
directories for the two checkouts. The test with `a_late_read` in its
name fails on the control and should pass on the new implementation.

```sh
cargo test --locked --release -p arcforge-cli --bin afc -- measure_folder_reads --ignored --nocapture --test-threads=1
cargo test --locked -p arcforge-cli --bin afc -- mount::tests::
cargo test --locked -p arcforge-core --lib -- decoded_cache provider_tests::sevenz::
```

[The driver](../../apps/arcforge-cli/src/mount/tests/cache_measure.rs)
creates a solid 7z and a gzip-compressed TAR with five siblings of 5,
64, 1, 5 and 2 MiB. File number *i* contains only byte *i*, starting at
zero. A separate note sits outside their directory. Each trial times
the first byte and two distant reads, starts over to read the entire
64 MiB file, then starts over again for the 2 MiB file and two reads
of the 1 MiB file. The last three requests read 4 KiB at offset 512.
The driver checks every returned byte outside the measured intervals.
Full read time sums the 512 individual 128 KiB calls. Creation and
one warm-up trial per format are outside the samples.

## When a range is usable

Stored ZIP and ordinary raw TAR members retain direct positioned reads.
A compressed member without independent range verification still needs
the provider to finish the copy. A request can reuse any range in a
completed copy. The mount never presents a partly decoded file as
verified. The [cache contract](../../docs/architecture.md#read-only-archive-folders-on-linux)
sets the file, space and work limits. Encrypted entries, links, another
folder and another compression block stop speculation. Eviction or a
different block may require a new pass.

The [Linux tests](../../apps/arcforge-cli/src/mount/tests.rs) overlap reads
on independent open handles. The [cache tests](../../crates/core/src/archive/provider_tests/decoded_cache.rs)
check eviction, private-copy lifetime and source replacement. The
[7z tests](../../crates/core/src/archive/provider_tests/sevenz.rs) cover
the volume reserve, cancellation during a later member and a bad later
checksum. A failed speculative batch cannot publish any of its files.
