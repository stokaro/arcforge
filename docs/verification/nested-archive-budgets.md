# Nested archive budgets and cancellation

These checks cover the work and output limits in [#66](https://github.com/stokaro/arcforge/issues/66). The [archive contract](../zip-browser.md) describes the user-facing options and the providers that enforce each option.

| Limit | Verified behavior |
| --- | --- |
| Depth and temporary disk | A two-layer ZIP chain refuses a depth of one and opens at two. A temporary-disk cap one byte below the two retained ZIPs refuses the second copy. At the exact cap the final listing opens. Refusal leaves the source bytes unchanged and does not publish an extraction destination. |
| Actual decoding | The same chain refuses a decoded-byte cap one byte below the combined outputs and opens at the exact cap. A solid 7z also charges the bytes decoded before the requested ZIP, independently of the temporary disk used for that ZIP. A cap one byte below the combined decoded bytes refuses the copy and releases its temporary space. The CLI refuses a finite nested decode cap up front when a source provider cannot enforce it. |
| Sparse expansion | An old GNU sparse TAR holds 1,024 data bytes and expands to 8,192 logical bytes. Per-entry and total limits of 8,191 bytes each refuse the file. At 8,192 bytes the extracted contents match the expected holes and data. Invalid sparse maps are rejected separately. |
| Physical reads | A cap that covers the outer open alone can refuse the sum of that open, the private copy and the inner open. The operation after the open gets the budget left by the chain. |
| Cancel and deadline | The traversal tests exercise Cancel and expired deadlines through the same chain. The release measurement below cancels after copying starts and checks that the call returns with zero charged temporary bytes. |

The boundary cases are in the [CLI nested-archive tests](../../apps/arcforge-cli/tests/archive/nested.rs), [core traversal tests](../../crates/core/src/archive/source/tests.rs), [solid 7z tests](../../crates/core/src/archive/provider_tests/sevenz.rs), and [sparse TAR tests](../../crates/core/src/archive/tar/tests/read.rs).

## Sequential open on macOS ARM64

An optimized core test built from [`da8a83bc6`](https://github.com/stokaro/arcforge/commit/da8a83bc6445584386387f0b784e807d5bdd355e) ran on macOS 27.2.1 build `26B131` with APFS scratch space. The fixture generated a 512 MiB stored member inside a ZIP, then compressed that whole ZIP as a 2,443,062-byte gzip file. The three fresh test processes used the same binary and regenerated the fixture. The input is highly compressible so the physical read and decoded counts can be compared directly.

| Run | Full open | First copied byte | Cancel requested after | Cancel-to-return | Temporary disk after Cancel |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 | 0.413 s | 0.014 s | 0.103 s | 3.591 ms | 0 B |
| 2 | 0.322 s | 0.030 s | 0.080 s | 4.571 ms | 0 B |
| 3 | 0.220 s | 0.005 s | 0.055 s | 3.810 ms | 0 B |

Each successful open decoded and temporarily held 536,871,032 bytes and read 2,706,992 physical bytes, including the archive checks. Each cancellation happened after the copy began. The observed median return time was 3.810 ms. The regression gate is one second on a local filesystem. ArcForge checks for cancellation between reads. A worker blocked in an operating-system read retires after that read returns, as described in the [open progress contract](../decisions/open-progress.md).

```sh
cargo test --locked --release -p arcforge-core --lib measure_sequential_nested_open -- \
  --ignored --nocapture --test-threads=1
```
