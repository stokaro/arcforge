# Large preview acquisition

[#545](https://github.com/stokaro/arcforge/issues/545) tracks how a preview can
display a small part of an entry while keeping archive I/O, decoder memory,
and scratch space accountable. The desktop currently shares a complete
`EntryPreviewPayload` between its views. The automatic view reads up to
25 MiB, and the explicit view reads up to 64 MiB. [Preview limits](../reference/limits.md#previews-545).

## Acquisition choices

| Source or renderer | Acquisition path | Integrity and cost |
| --- | --- | --- |
| Plain Stored ZIP entry | Evaluate a positional view of the payload from the checked local record. Read just the requested windows while the archive snapshot and backing file are current. | A window acquires original bytes. Whole-entry CRC requires reading the entire entry. |
| Independent compressed member | Stream the one member into a private, seekable file. Supply available Text or Hex windows as the write frontier advances. | Reopening an earlier window reads the spool. Progress counts the selected member's output. |
| Sequential or solid provider | Use the same spool after reading the bytes that precede the selected member. Record the predecessor work and the selected member's output separately. | Reaching a late member can dominate the time to the first page. Preserve the provider's source and decoder budgets. |
| Unknown decoded length | Offer explicit preparation with bytes done and Cancel. Backpressure comes from the scratch-volume reserve and the decoder's working-set limit. | The UI can show progress in bytes; a percentage and final seek range become available when the length is known. |
| PDF | Measure the file layout and decoder reads against the complete-spool baseline. Hayro's `PdfData` takes a stable contiguous byte view. | Page caching begins after document access is established. A file-backed adapter needs its own mapping and lifetime review. |
| Raster image | Measure bounded downsampling from sequential input separately from the decoders that need a seekable file. | Pixel limits, decoder memory and the payload-read budget are independent. |
| macOS Quick Look | Prepare a complete file in a private location and keep its lease while the system reads the URL. | The system renderer needs an asynchronous file lifetime. Share the same preparation and cleanup policy with the built-in viewer. |

Use the existing provider stream and a private, seekable spool first for
explicit Text and Hex preparation. Give the preview a generation-bound
lease carrying the completed frontier and a separate integrity state. A
page on the frontier is **Pending** until the stream completes and its
source revalidation succeeds. After completion the state gives the
provider's verification result. Cancel, a source change, or a decoding
error ends the lease and clears its pending pages. A reopened selection
starts with the current archive generation.

Keep automatic preview on its background budget. An explicit preview
should show opening, predecessor decoding, and selected-entry preparation
as separate phases, then keep the displayed page available for repeated
seeks. Use the existing [progress contract](open-progress.md#large-file-preview-preparation-545)
for cancellation and report a scratch-space failure at the point it occurs.

## Scratch-file experiment

The test opens a generated archive through the shared registry and calls
`begin_stream`, `preflight_entries`, `copy_entry`, and `finish`. Its sink uses
the existing private session and free-space check. When the producer's
progress callback first reports at least 4 KiB written, a separate read
handle reads exactly 4 KiB from the spool. After success it seeks to four
4 KiB windows and checks the expected block marker. Its cancellation run
requests cancellation at the first progress report at or beyond 8 MiB.
Every run checks that the scratch folder and session were removed. The
driver verifies the input archive's hash before and after the replays.

The fixtures each contain a 96 MiB text member. The gzip-compressed TAR
fixture places a 64 MiB member before it. The fixture generator writes in
1 MiB blocks. Each measurement starts a fresh test process. Input data may
already be in the filesystem cache because the driver hashes the archive
before it runs. The measured process RSS includes the Rust test runner.

The opening counter is separate from the acquisition counter. The
first-page decoded count describes bytes written to the spool when the
test read the page. Spool high-water marks measure logical payload bytes.
Cancel latency measures the request through the copy's return on these
local fixtures. A TAR producer can finish after the consumer drops its
reader, so that latency covers the consumer only.

### Measured on macOS ARM64

Three completion runs and three cancellation runs per fixture passed on
macOS 27.2.1 (26B131), Rust 1.100.1, with the unoptimized test profile and
the experiment applied to source `7be09db5`. Each completed spool held a
96 MiB payload. Each completed seek sequence read 16 KiB in total across
four windows. Both ZIP cases reported verified checksums. The TAR reader
completed and reported that an entry checksum was unavailable.

| Fixture | First 4 KiB page | Whole entry | Highest process RSS on completion | Bytes read at open | Bytes read during acquisition |
| --- | ---: | ---: | ---: | ---: | ---: |
| Stored ZIP | 18.7–22.8 ms | 372–439 ms | 22.4 MiB | 131,816 | 100,663,659 |
| Deflated ZIP | 18.6–20.7 ms | 837–846 ms | 22.6 MiB | 131,816 | 636,166 |
| Late gzip-compressed TAR | 1.91–3.11 s | 2.75–4.46 s | 30.4 MiB | 541,216 | 409,102 |

The first sample arrived after 16 KiB of selected-entry output for either
ZIP, and after 63 KiB for the TAR. In the TAR, the provider reported
67,109,888 predecessor bytes before the first page, including TAR
structure. Opening the TAR already took 1.38–1.79 s in the completion
runs. This makes archive opening and member preparation separate costs
even when the two passes read the same compressed bytes.

The four seeks took 21–81 µs across the nine completion runs. Cancellation
returned in 13–57 µs for Stored ZIP, 17–22 µs for Deflate, and 194–660 µs
for the TAR. The ZIP cancellations stopped at exactly 8 MiB of logical
spool payload. The TAR returned in its next progress batch, at
8.12–8.62 MiB. All 18 processes removed the private spool and left the
generated source hash unchanged.

### Reproduce

Use Python 3.11 or later and either macOS `time -l` or GNU `time` on Linux.
Start from the commit containing this experiment and choose a scratch
volume with room for the generated fixtures and spool.

```sh
scratch=$(mktemp -d)
cargo test --locked -p arcforge-core --lib \
  preview_spool_yields_a_pending_page_and_cleans_up --no-run \
  --message-format json > "$scratch/build.jsonl"
test_binary=$(jq -r 'select(.reason=="compiler-artifact" and .target.name=="arcforge_core" and .profile.test and .executable!=null)|.executable' "$scratch/build.jsonl")
python3 -B scripts/probe_preview_spool.py --test-binary "$test_binary" --scratch "$scratch"
```

Record the source revision, Rust version, OS, profile, and report when
replaying. On macOS, `time -l` needs access to `kern.clockrate` for the
process memory report.

## Remaining experiments

- Instrument Stored ZIP positional reads and compare actual byte ranges
  with the spool run.
- Measure the PDF adapter, raster dimensions and a solid archive. Check
  late and unknown-length sources with an explicit viewer request.
- Drive the visible preparation and cancellation UI, including a blocked
  source, a view change, source replacement, and an asynchronous Quick
  Look read. Check decoder shutdown and private-file lifetime independently.
