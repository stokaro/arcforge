# Large ZIP64 verification

The tests below use ArcForge source `9855ce5a77bcd58a7eb4f0d4e34586df8d04a46a`
and Rust 1.100.1. They cover headless ZIP creation and editing for [#93](https://github.com/stokaro/arcforge/issues/93).

## Boundary results

| Case | Result |
| --- | --- |
| Stored archive | The file was 4,294,967,812 bytes on macOS. The second and third local records started at offsets 4,294,967,295 and 4,294,967,393. Their central records used a ZIP64 offset and version 4.5 or higher. |
| Save As | The tail entry acquired its new name. The retained offsets, local headers, descriptors, central attributes and other nonstructural fields matched, and the source archive's SHA-256 matched the value before Save As. |
| In-place Save | Shortening the first name by one byte moved the second record to 4,294,967,294 and removed its ZIP64 offset field. The third record moved to 4,294,967,392 and kept a ZIP64 offset. The independent reader checked every payload's CRC and SHA-256 in both outputs. |
| Read budget | A 5 GiB archive-read allowance aborted an in-place rename. The original bytes and destination directory contents were the same afterward. |
| Entry count | Creation produced 65,535 and 65,537 records, including the input directory. The verifier checked the exact footer and every CRC. A separate rewrite reduced the count from 65,536 to 65,535, then to 65,534, where the classic footer fit again. |
| Large logical file | A 4,294,967,313-byte file was created with Deflate and read back independently on macOS. Both entry headers declared at least version 4.5. The CLI's peak resident size was 7,651,328 bytes. A separate measured 4,294,967,820-byte Stored rewrite peaked at 7,143,424 bytes. |
| Full staging volume | An in-place rewrite in an 8 MiB Linux tmpfs ran out of space while staging a copy of a roughly 6 MiB Stored archive. The CLI reported `outcome: unchanged`. The original SHA-256 and CRC matched, and the directory had no extra entries after the error. |

## Platform coverage

| Supported target | Evidence for this source |
| --- | --- |
| macOS ARM64 | macOS 27.2.1 on APFS. All 889 tests in `cargo xtask check` passed. The large-offset, high-count, and large logical file cases ran locally. |
| macOS x86-64 | Large writes pending on this architecture. |
| Linux x86-64 | Debian 12 Linux container. The large-offset and high-count checks with Python’s ZIP reader passed, along with the real ENOSPC test. |
| Linux ARM64 | Large writes pending on this architecture. |
| Windows x86-64 | The GNU-target CLI ran the large-offset and high-count checks with Python 3.13.11 in a Windows Server Core 2022 Hyper-V container under ContainerUser. The CLI and its tests cross-check for MSVC. Large writes with the packaged MSVC binary are pending. |
| Windows ARM64 | The CLI and its tests cross-check for MSVC. Large writes pending on this architecture. |

The workspace gate also passed cooperative cancellation before publication and
a concurrent source change before commit. Those tests use small fixtures.
The evidence covers CLI archive operations. The desktop carries its ZIP write
profile (No Limits by default, or an explicit Standard or Large Archives)
through input planning, review and writing.
The native capture suite records the system ZIP Write Limits dialog on macOS,
Windows and Linux. [#243](https://github.com/stokaro/arcforge/issues/243)

## Packaged conformance

The six-target CI matrix runs the independent Python reader against each
unpacked package. Its `zip-write-evidence-<target>` artifact binds the
results to the package hash, source commit, and native target. The regular
suite verifies signed and unsigned 64-bit descriptors declared only in the
central directory, refusal when the CRC or either size disagrees, preservation
of a locator-shaped comment and its real ZIP64 footer, and exact headers for
small replacements. The core suite exercises the shared read and time
budgets across source revalidation and verifies that a failed retry leaves
the original and destination directory intact.

For packaged evidence across the six native targets, use the CI workflow's
`large_zip64` checkbox. The same cases can run against a local native package.

```sh
cargo xtask package
cargo xtask verify-package --zip-write-evidence target/zip64-bundle-proof --large-zip64
```

The package check uses the installed `python3` on macOS and Linux and
`python` on Windows. The evidence directory must be new. The large-offset
run requires at least 9 GiB free before starting and keeps the final
in-place archive. All inputs are synthetic. Physical offset, count and
logical entry-size checks have separate evidence.

## Scheduled stress

[ZIP64 stress](../.github/workflows/zip64-stress.yml) runs the materialized
offset and exact entry-count cases every Monday at 03:23 UTC on Linux x64.
It builds the headless release CLI, with a 45-minute job budget and a
25-minute verifier budget. The retained report includes the source commit,
target, toolchain, CLI hash, verifier runtime, and independent-reader results.
The generated fixtures use the repository's MIT-licensed verifier and stay on
the runner. The workflow can also be started by hand.

The same workflow runs the release desktop controller three times on Linux x64
with synthetic archives of 200,000 and 1,000,000 entries. The always-on
workspace tests check that Stop removes the pending open, that a new open can
finish while the canceled one is held, and that late results cannot change the
new document. The scheduled job checks the exact row counts and adds median
wall-time limits. It observes the controller before painting and does not
include native input delivery or window composition.

| Observation | 200,000 entries | 1,000,000 entries |
| --- | ---: | ---: |
| First reported progress | 250 ms | 250 ms |
| Longest gap between status updates or completion | 500 ms | 500 ms |
| Complete document | 8 s | 20 s |
| Stop to the next small archive, for each tested stage | 250 ms | Tested on the 200,000-entry fixture |

The controller budgets allow for the difference between the
[local-disk observations](decisions/open-progress.md#measurements) and hosted
CI. The scheduled job has a 45-minute job limit and a 12-minute measurement
step. It retains all three logs, the source and host metadata, runner load
before and after each sample, and the per-metric budget report. One slow sample
stays visible in the report. An incomplete replay, an incorrect document, or a
median above the budget fails the job. Inspect the reported phase and runner
load when a threshold trips, then repeat the same revision on a comparable host
before attributing a timing-only failure to a code change.

The [first Linux x64 run](https://github.com/stokaro/arcforge/actions/runs/49433283889)
at `259a709c46a508f93d617589b43641bf61ee582c` passed both the materialized
ZIP64 verifier and all ten desktop timing budgets. The median whole-open times
were 2.292 s and 7.368 s. The median longest gap was 101 ms and 268 ms,
respectively. The next small archive appeared within a median of 4 ms from
Stop at all four stages, including while a worker held a stalled read.
[Retained measurements](verification/archive-open-budgets-linux-x64.json) ·
[Runner logs and metadata](https://github.com/stokaro/arcforge/actions/runs/49433283889/artifacts/16829963193)

A local replay on macOS 27.2.1 ARM64 with APFS and the
[release CLI at `75e7fddf`](https://github.com/stokaro/arcforge/actions/runs/48967754364/artifacts/16616255514)
passed the materialized offset and record-count checks in 107 seconds. The
verifier also checked that the deliberately undersized read budget left the
original archive and its directory unchanged.

## Reproduce

Use a new evidence directory. The script checks both offsets and counts with
Python's ZIP reader and reads fixed headers separately to verify the raw ZIP64
fields. The materialized offset check keeps up to two full-size fixture files
at once. It requires at least 9 GiB free before starting.

```sh
cargo build --locked -p arcforge-cli
python3 -B scripts/verify_zip_creation.py --cli target/debug/arcforge-cli \
  --directory target/zip64-proof --large-offset --entry-count
```

Append `--large-entry` on a host with verified sparse-file support to run the
compressed file-size cases as well. On Windows pass the path to `arcforge-cli.exe`
and use the offset and count switches. See the [ZIP contract](zip-browser.md#verify-new-zip-creation)
for the verified limits and fixture options.

For the Linux space-failure probe, mount a fresh 8 MiB test filesystem and
create a roughly 6 MiB Stored ZIP called `original.zip` in its root with one
file called `large.txt`. Run the following command with that directory as the
working directory. Check that it exits with code 4 and the disk-full error,
then compare the original SHA-256 and directory entries.

```sh
arcforge-cli rename original.zip --entry 0 --name renamed.txt --in-place --json
```

## Packaged macOS ARM64 boundary replay

The complete verifier passed on APFS on macOS 27.2.1 (26B131) using the
[macOS ARM64 free package](https://github.com/stokaro/arcforge/actions/runs/49383728138/artifacts/16808430096)
from main at `194b69f10fe0f8dc6b2cb1d9c12881199aa0eb49`. The ZIP matched its
SHA-256 sidecar, and the package reported the same clean source revision.
The run combined `--large-entry`, `--large-offset`, and `--entry-count`.
[Replay record](verification/zip64-packaged-macos-arm64.json)

- The 4 GiB + 17-byte member was verified independently. The explicit
  per-entry limit one byte below the member's size left the source unchanged
  and created no destination. Default Save As preserved the full payload.
- The Stored case read back records at the reserved ZIP64 offset and beyond
  it after Save As and verified a rewrite across that boundary. The 5 GiB
  read budget refused an in-place save without changing the source or leaving
  a staged file.
- ZIP64 creation and rewrite were checked at the 65,535-record boundary and
  above it using Python's independent ZIP reader.

This replay covers CLI write boundaries for [#66](https://github.com/stokaro/arcforge/issues/66).
The 95.55-second elapsed time includes fixture generation and independent
verification. It does not measure GUI indexing or frame latency.

## Choose a write budget and recover from a refusal

On macOS 27.2.1 ARM64 with APFS scratch space, ArcForge's desktop controller
at `306bdcd99fefef006a90895fdd222cc794eff106` ran two opt-in tests with
real sparse 1 GiB + 17-byte inputs. The tests supply paths at the file picker
boundary and exercise the real review, controller, archive worker, and
output checks.

- **New Archive.** Standard skips the input in the review. Choosing Large
  Archives recalculates the review and shows its 16 GiB per-entry limit.
  The requested archive is written with the full input length.
- **Add and Save.** Standard explains the refusal and points to ZIP Write
  Limits. Switching to Large Archives makes the replacement reviewable.
  Staging preserves the source. If Standard is active again at Save, the
  save leaves the source bytes and staged edit in place. Switching back
  to Large Archives saves the replacement and retains the other file.
- **Preference.** The workspace gate at the same revision also passed the
  profile dialog test. It starts at No Limits, persists an explicit choice,
  and keeps that choice on Cancel.

The [native profile captures](../screenshots/zip-write-limits/README.md#no-limits-by-default)
show the actual dialogs. The [packaged CLI replay above](#packaged-macos-arm64-boundary-replay)
independently exercises explicit per-entry and physical-read caps and
checks the outputs. The [limits inventory](reference/limits.md) records
the scope of each profile, script override, background budget, and decoder
constraint.

```sh
cargo test --locked -p arcforge-ui-egui --all-features --lib desktop_ \
    -- --ignored --skip measure_desktop_open --test-threads=1
cargo test --locked -p arcforge-ui-egui --all-features --lib \
    a_native_write_limits_choice_persists_and_cancel_keeps_the_saved_profile
```
