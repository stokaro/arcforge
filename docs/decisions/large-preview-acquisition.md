# Large preview acquisition

[#545](https://github.com/stokaro/arcforge/issues/545) tracks how a preview can
display a small part of an entry while keeping archive I/O, decoder memory,
and scratch space accountable. The desktop currently shares a complete
`EntryPreviewPayload` between its whole-entry views. The automatic view
reads up to 25 MiB and the whole-entry explicit view reads up to 64 MiB.
Larger plain Stored ZIP entries can open a partial Text and Hex view in the
separate preview window. Supported sequential entries, including files
of unknown decoded length, can prepare a paged view on explicit request.
[Preview limits](../reference/limits.md#previews-545).

## Acquisition choices

| Source or renderer | Acquisition path | Integrity and cost |
| --- | --- | --- |
| Plain Stored ZIP entry | Use a positional view of the payload from the checked local record when the entry and source support it. Read just the requested windows while the archive snapshot and backing file are current. | A window acquires original bytes. Whole-entry CRC requires reading the entire entry. |
| Independent compressed member | Stream the one member into a private, seekable file. Supply available Text or Hex windows as the write frontier advances. | Reopening an earlier window reads the spool. Progress counts the selected member's output. |
| Sequential or solid provider | Use the same spool after reading the bytes that precede the selected member. Record the predecessor work and the selected member's output separately. | Reaching a late member can dominate the time to the first page. Preserve the provider's source and decoder budgets. |
| Unknown decoded length | Offer explicit preparation with bytes done and Cancel. Backpressure comes from the scratch-volume reserve and the decoder's working-set limit. | The UI can show progress in bytes; a percentage and final seek range become available when the length is known. |
| PDF | Use positional acquisition with a renderer that accepts ranges. Hayro's `PdfData` takes a stable contiguous byte view. [Core Graphics experiment](#pdf-positional-read-experiment). | A small read budget can make document navigation cheap. Embedded image decoding still needs a separate memory budget. |
| Raster image | Decode JPEG, PNG, and TIFF in the explicit viewer through the shared checked source. [Desktop raster view](#desktop-raster-view). | Pixel limits, decoder memory and the payload-read budget are independent. |
| macOS Quick Look | Prepare the original PDF for an ordinary ZIP entry and keep a private file lease with the native item. [Desktop Quick Look](#desktop-quick-look-for-large-pdfs). | The complete CRC must pass before ArcForge hands off a file URL. |

Use checked positional windows for a plain Stored ZIP file when the
ZIP adapter can bind its payload to the current source. Use the existing
provider stream and a private, seekable spool for explicit Text and Hex
preparation where a decoder has to consume payload data in order. Both
paths hold a generation-bound lease with a readable frontier and a
separate integrity state.

A positional page is **Partial** because the whole member's checksum is
still unchecked. A page from a running spool is **Pending** until the
stream completes and its source revalidation succeeds. The completed
state records whether the provider verified a checksum. Cancel, a source
change, or a decoding error ends the lease and clears the pages. A
reopened selection starts with the current archive generation.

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

## Stored ZIP positional experiment

The experiment opens the same 96 MiB Stored member with the ZIP adapter
and confirms that the existing whole-entry preview rejects it at the
64 MiB limit. It rechecks the ZIP directory and local record within the
metadata budget, checks the plain Stored flags and payload bounds, and
reads 4 KiB windows at 0, 48, 95, and 0 MiB. Each window is bracketed by
checks of the backing source. An end-of-entry request returned the
remaining 17 bytes. Requests at or past the end and after cancellation
performed zero additional reads.

Across three macOS ARM64 runs with the same OS, Rust version, and
unoptimized profile as above, the first window took 1.03–6.86 ms
including ZIP opening. After opening, the first request including
metadata setup took 172–343 µs. The next three requests took
135–184 µs in total. The provider counted 131,304 bytes during ZIP
opening, 161 bytes during range setup, and 16,384 payload bytes for the
four windows. Peak process RSS was 17.8 MiB. These are warm-cache timings
and reader byte counts. The test did not spool any of the payload.

The guard replay moved the opened file aside and put an identical copy
in its place inside an isolated private session. The old view rejected
the next request. The replay also confirmed the metadata limit and
rejected Deflate from the positional route. The generated inputs kept
their hashes.

### Desktop Stored view

The Inspector offers **Open Paged Preview** for a plain Stored ZIP entry
exceeding the whole-entry budget. The separate window reads one 4 KiB page
at a time and shows Text and Hex for that page. It can jump to the end of
the entry without traversing earlier bytes. Each UTF-8 character belongs
to the page on which it starts. Up to three bytes of context on each side
keep it intact. Text replaces invalid byte sequences with U+FFFD and tells
the user when that happens. Hex keeps the exact 4 KiB byte window and
entry-relative offsets. **Copy Page** copies the selected representation.
The view labels its checksum unchecked.

The range reopens an independently checked provider handle per request, so
canceling a page leaves later reads with a fresh budget and token.
Closing the window or changing the selection discards the partial bytes
and invalidates the request. The executable range replay measures the
4 KiB raw-read interface of the same provider path.

Three runs through the production adapter on macOS ARM64 27.2.1 read
161 bytes for range setup and exactly 16 KiB for four 4 KiB pages of
the 96 MiB member, with no payload spool. The first page took 0.77–9.65 ms
after opening; the next three reads took 0.69–1.62 ms combined. The
first page including the archive open took 2.84 ms, 5.65 ms and 234 ms.
Peak test-process RSS was 17.56–17.59 MiB. The guard replay rejected source
replacement, kept Deflate on the stream path, enforced the setup budget
and removed its private fixture copy.

## Solid 7z extension

The optional 7z experiment uses ArcForge's own CLI to make a solid
archive containing the 64 MiB earlier entry and the 96 MiB preview entry.
The test requires that the preview entry is in a solid stream and that
the decoder discards the full earlier entry before the first page.

The three completed runs read the first page in 431–438 ms and completed
in 1.08–1.09 s, with a peak process RSS of 22.3 MiB. ZIP and TAR comparison
fixtures in the same replay used the same generated input bytes.
The 7z provider counted 702 archived bytes at open and 26,007 during the
acquisition. It decoded 64 MiB before the first page, which arrived after
64 KiB of selected-entry output. All three completed runs verified the
entry checksum. All three cancellations returned in 19–34 µs after requesting
cancellation at 8 MiB of selected-entry output. The private spool and
session were removed in all six 7z runs.

## Desktop preparation for sequential entries

For an eligible large or unknown-size entry that needs a decoder, the
separate preview window offers **Prepare Paged Preview**. The archive worker
streams one entry into ArcForge's private spool with the normal free-space
reserve. The window shows decoded predecessor bytes separately from the
bytes written for the entry and offers **Stop**. If the decoded length is
unknown, the preparation shows bytes written and learns the page count
from the completed file. The built-in viewer waits for the entry and source
checks to finish before serving its Text and Hex pages.

The finished view reports the provider's checksum result. It checks the
spool and its original source before and after each read. Closing the
preview releases the private copy and discards a pending result.
Protected content uses the existing in-memory preview and extraction
paths. RAR uses its existing preview and extraction paths.
The partial first page in the following experiment is a candidate for
non-encrypted streams with a visible pending state.

## Gzip with an unknown decoded length

The standalone gzip fixture opens with an unknown decoded length, which
stays unknown in each progress callback. The first page arrived in
50–56 ms in three completed macOS ARM64 runs, after 64 KiB of output.
The stream verified its gzip checksum and found the actual 96 MiB length
at completion, in 829–832 ms. Peak process RSS was 28.1 MiB. In three
cancellation runs the copy stopped at 8 MiB of output and returned
within 570 µs of the cancellation request. The private spool and session
were removed in all six runs.

The user-visible progress for an entry in this state can show bytes
prepared while the reader learns the length. The missing initial size
does not prevent the worker from providing a pending first page.

## Native replay of sequential preparation

The [native observer](../../screenshots/macos-stream-preview/README.md)
opened the late 96 MiB entry of a solid 7z archive after a 768 MiB
predecessor. When the app showed predecessor bytes, the target spool was
still empty. **Stop** restored the prepare action, reported cancellation,
and removed the copy by 218 ms on macOS 26 and 250 ms on macOS 15 after
the observer posted the mouse release. These upper bounds include input
delivery and observer polling. Retrying verified the original entry and
closing its preview removed the prepared copy.

A gzip member with no recorded length showed a byte count without a
total, then opened a verified 192 MiB copy. Replacing the 7z with a
byte-identical new file while the predecessor was still decoding closed
the preview, offered Reopen, and deleted the stale copy on both systems. Selecting a
different archive row during predecessor decoding also closed the obsolete
preview and released its copy on both systems.

## Cancellation during a blocked ZIP read

The blocked-read probe generates a Deflate ZIP and starts the desktop's
checked spool preparation. The ZIP provider reads the file through its
positional source adapter. A test source forwards all reads to the real
file and gates one read after progress shows the spool has already received
bytes. The gated read deliberately ignores the cancellation token. The
probe checks the partial file before and during cancellation, releases the
read, then checks the typed result, folder deletion, and unchanged archive.
A retry must return the original page with verified CRC and remove the
private folder when its lease ends.

Five runs on macOS 27.2.1 (26B131) ARM64 used Rust 1.100.1 in the release
test profile with LTO off and 16 codegen units, on the product paths from
`1761f5d05`. Each run had written 8,155 bytes when the read blocked. The
partial file remained throughout the 200 ms hold after cancellation.
After gate release, preparation returned `Cancelled` and removed the file
and folder within 1.18–3.15 ms. The wait during the hold came from the
simulated source. An actual stalled file-system read controls how long its
worker and incomplete copy remain. All five retries verified CRC and
returned the original page.

The probe measures cancellation inside the ZIP provider. The desktop now
starts a paged preview beside one canceled preview that has not returned.
A Deflate ZIP controller replay holds two workers through Stop, cancels a
waiting request, and lets the newest request complete as soon as either
slot is free. The first canceled worker can still own its temporary copy
until its blocked read returns. Standalone compressed streams open a
checked input cursor per decode. The gzip regression holds one decoder
through Stop, verifies the retry's CRC and two original-byte pages on the
same snapshot, then releases the canceled decoder. A separate test checks
that an identical file with the same modification time is refused when it
replaces the opened source.
[Desktop scheduling](open-progress.md#large-file-preview-preparation-545).

The preview controller test uses a separate race. A verified page finishes
before Stop, but its reply arrives after a retry has been queued. The old
page and its spool lease drop, and the reply leaves the retry active.

Run the probe by itself so the spool inspection sees only its own copies.

```sh
CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
cargo test --locked --release -p arcforge-core --lib \
  canceled_zip_preview_releases_its_partial_copy_after_a_blocked_read_returns \
  -- --ignored --nocapture
cargo test --locked -p arcforge-ui-egui --lib \
  the_preview_window_offers_to_prepare_an_unknown_size_entry
```

## Windows and GNOME replay

The [native Windows and GNOME gallery](../../screenshots/native-stream-preview/README.md)
records the solid 7z and unknown-length gzip workflow using the same product
code on Windows x64, Windows ARM64 and GNOME Wayland x64. All three replays
confirmed that switching selection and replacing the source close the
obsolete preview and release the temporary copy. Stop also removed the
copy and allowed a retry to open a verified byte page. GNOME captured
15.8 MiB of gzip progress without a total. Both Windows runs saw the
initial Unknown size label and the verified 192 MiB result, with
preparation completing between polls.

## Cancellation during a blocked gzip TAR read

This probe opens a generated gzip TAR and runs the normal paged preview
preparation for its first 4 MiB member. The real file and normal decoder
run on the compressed TAR worker. A test-only gate pauses one read after
1 MiB of compressed input, by which point the preview has written part of
the member. Stop must return `Cancelled` and remove that partial copy while
the decoder is still blocked. A second preparation on the same snapshot
must complete before the test releases the first decoder. The probe checks
the first and last byte windows, drops the retry copy, and verifies that
the source archive bytes remain intact. The UI shows **Data not verified**
for the retry: ordinary TAR member reads can stop before the outer gzip
trailer.

Five isolated runs on macOS 27.2.1 (26B131) ARM64 used Rust 1.100.1 in the
optimized test profile with LTO off and 16 codegen units, on the product
paths from `2a3c28573`. The test observed 720,384–982,528 bytes in the
partial copy. After cancellation the preparation returned with the copy
already removed in 0.48–29.23 ms. The retry completed, returned both
byte windows and released its copy in 8.56–11.09 ms while the first read
remained blocked. The test then released the read and observed the old
reader begin dropping within 26–116 µs. That signal records the start of
reader cleanup. The blocked read is simulated, so these times do not
characterize a particular file system or network share.

```sh
CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
cargo test --locked --release -p arcforge-core --lib \
  canceled_tar_preview_removes_its_copy_before_a_blocked_read_returns \
  -- --ignored --nocapture
```

## Desktop raster view

A paged preview recognizes JPEG, PNG, and TIFF from the first original-byte
page. It offers an Image tab while keeping Text and Hex available. Selecting
Image starts a cancellable renderer job on the archive worker. Stop retains
the original page. An already decoded thumbnail remains available when the
user moves between byte pages.

Each decoder reads through a seekable cursor over the checked Stored range
or the completed private spool. A source read is at most 128 KiB. JPEG
metadata accounting may scan entropy through the end-of-image marker before
the decoder rewinds and decodes. PNG reduces the first frame row by row.
TIFF seeks to each strip or tile of the first image and limits each decoded
part. PNG and TIFF apply the image's orientation to the thumbnail. Working
memory, decoded dimensions, and the final texture have independent limits.

A Stored range retains its unchecked checksum status. A prepared copy
retains its provider's verification status. The renderer checks the source
again before returning a result and leaves Hex available after a format or
decoder error. Other raster formats still use the whole-entry preview.

### Measured raster acquisition

The probe generates separate 8192 × 4352 JPEG, PNG, and TIFF fixtures.
Each decoded RGB image would occupy 102 MiB. The encoded members fit the
64 MiB limit, which permits a comparison with the normal whole-entry path.
Each fixture uses the same three paths:

- Whole-entry preview acquires and verifies the complete member before decoding.
- Direct preview reads the first original-byte page and decodes from a Stored
  ZIP range. The entry's CRC remains unchecked.
- Prepared preview expands a Deflate member into a verified private spool,
  then reads the same page and uses the same seekable decoder.

Every path produced a 2048 × 1088 thumbnail with matching samples at 16
positions per fixture. The probe checks that the ZIPs stay byte-for-byte
identical and the private spool is removed between samples. Byte counts
include repeated reads below the decoder's buffer. They exclude ZIP
metadata, the first 4 KiB page and its UTF-8 context, and spool preparation.
They describe bytes delivered to the decoder buffer independently of the
OS disk cache. Peak RSS includes acquisition, rendering, and the test process.

Three runs per path on macOS 27.2.1 (26B131) ARM64 used Rust 1.100.1,
optimized builds with LTO off and 16 codegen units, and warmed local APFS
files. Time includes opening the archive, acquiring input, and producing the
first useful thumbnail. The spool stores the encoded member size on disk.

| Fixture (encoded bytes) | Path | Bytes through the decoder buffer | Time to thumbnail | Peak RSS |
|---|---|---:|---:|---:|
| JPEG (4,528,761) | Whole entry | — | 81–87 ms | 54.7 MiB |
| | Stored range | 9,187,973 | 81–82 ms | 50.5 MiB |
| | Verified spool | 9,187,973 | 116–128 ms | 51.3 MiB |
| PNG (48,003,481) | Whole entry | — | 287–301 ms | 110.4 MiB |
| | Stored range | 48,003,481 | 305–310 ms | 64.6–64.7 MiB |
| | Verified spool | 48,003,481 | 572–673 ms | 65.4 MiB |
| TIFF (39,811,252) | Whole entry | — | 431–439 ms | 103.8 MiB |
| | Stored range | 41,872,982 | 447–455 ms | 65.9 MiB |
| | Verified spool | 41,872,982 | 576–597 ms | 66.7 MiB |

Before the JPEG buffer fix, on `068ecea90`, the JPEG decoder requested
1,828,095,343 bytes from either range source. Its entropy decoder rewinds
four bytes when a read encounters `0xff`. The default relative seek threw
away the whole buffer on each rewind. Keeping short seeks within the buffer
cut the measured reads about 199-fold and reduced the Stored path from
933–1004 ms to 81–82 ms. The JPEG still makes a metadata pass before
decoding. PNG reads the complete encoded stream and TIFF rereads some bytes
while seeking. These are isolated decoder and acquisition measurements on
synthetic fixtures.

Build the optimized test binary and run the probe from the repo. Set
`scratch` to an existing local directory for the fixtures and spool.

```sh
CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
cargo test --locked --release -p arcforge-ui-egui --lib --no-run \
  --message-format json > "$scratch/raster-build.jsonl"
raster_test=$(jq -r 'select(.reason=="compiler-artifact" and .target.name=="arcforge_ui_egui" and .profile.test and .executable!=null)|.executable' "$scratch/raster-build.jsonl")
python3 -B scripts/probe_raster_preview.py --test-binary "$raster_test" \
  --scratch "$scratch" --repeats 3
```

## Desktop Quick Look for large PDFs

On macOS, the paged preview offers **Open in Quick Look** for an eligible ZIP
or ZIP64 PDF. The worker streams the member into a private, read-only file and
checks the complete CRC. A previously verified copy of the same archive
revision and entry can be reused. Core Graphics then checks that the PDF itself
is unencrypted and fits the existing page limit. The embedded Quick Look view
holds the file while AppKit uses it.

The preview window keeps its Text and Hex pages. The user can switch between
those pages and the PDF without reopening the archive or materializing the
file a second time. Switching away stops unfinished PDF preparation. Once
Quick Look has a document, Text and Hex hide the native view and return its
keyboard focus to the preview window. Returning to the document reveals the
same view. Closing the preview or replacing its entry releases the view,
then its file. The built-in PDF renderer uses the whole-entry path.
[Embedded PDF replay](../../screenshots/macos-embedded-pdf/README.md).
[Earlier separate-panel replay](../../screenshots/macos-large-pdf-quick-look/README.md).
[Quick Look item URL](https://developer.apple.com/documentation/quicklookui/qlpreviewitem/previewitemurl).

### Packaged macOS preview size

Both CI runs built the free ad hoc signed `0.1.0-dev` release for Apple silicon
with the same Rust toolchain, release profile, and support target manifest.
The baseline is `26a337951`, and the preview branch snapshot is `26d1c78a8`.
[Baseline package](https://github.com/stokaro/arcforge/actions/runs/49239427561/artifacts/16728904232).
[Preview package](https://github.com/stokaro/arcforge/actions/runs/49249843924/artifacts/16734636195).

| File | Baseline (bytes) | Preview branch (bytes) | Change (bytes) |
| --- | ---: | ---: | ---: |
| ArcForge executable in the ZIP | 46,595,904 | 46,841,488 | +245,584 |
| Release ZIP | 110,219,594 | 110,469,912 | +250,318 |
| Release DMG | 40,277,318 | 40,226,195 | −51,123 |

Verify the two packages against their bundled `.sha256` files with
`shasum -a 256 -c` from each download directory. Use `stat -f %z` for the
ZIP and DMG and `ZipInfo.file_size` from Python's `zipfile` for
`ArcForge.app/Contents/MacOS/arcforge` inside the ZIP. The executable grew by
0.53%. These figures measure the whole branch, including its other changes.

The packaged workspace dependency inventory adds `objc2-image-io` 0.3.2 and
removes no dependency. Image I/O handles eligible JPEG and PNG previews on
macOS. The portable decoder still handles other raster formats, system
decoder failures, and raster previews on Windows and Linux.

## PDF positional read experiment

The macOS probe builds a three-page PDF and stores it in an unencrypted
ZIP entry. The first and last pages draw colored rectangles. The middle
page draws an uncompressed 8,192 × 4,096 RGB image. The image stream lies
between the first and last page objects. The PDF has 100,664,395 bytes.

Core Graphics receives a direct data provider with a positional callback
and no whole-file pointer. The callback reads only within the known ZIP
payload interval or within a temporary copy of the same PDF. The fixture
generator supplies the ZIP offset. Direct reads leave the whole-entry
checksum unchecked. The copy is streamed in 1 MiB chunks and the ZIP
reader verifies its CRC before rendering. The probe checks the expected
center pixel of each light page and a grid across the scan. It returns to
page one after a jump to page three, checks that the ZIP remains
byte-identical, and removes the private copy. [Core Graphics direct callbacks](https://developer.apple.com/documentation/coregraphics/cgdataproviderdirectcallbacks).

Three samples on macOS 27.2.1 ARM64 used Swift 6.4.2 with `-O`, a 512 × 512
bitmap, and warmed local files. Each sample rendered the light pages in one
fresh process and added the scan in a second fresh process. Peak RSS covers
the renderer process. First-page time starts at data provider construction.
Preparation time covers ZIP read, CRC, spool write, and close. Read totals count repeated ranges and represent bytes delivered
to Core Graphics. They do not measure physical disk traffic.

| Measurement | Stored ZIP range | CRC-checked spool |
| --- | ---: | ---: |
| Bytes to open and render pages 1, 3, 1 | 33,615 | 33,615 after preparing 100,664,395 bytes |
| Open through first page | 3.35–4.41 ms | 31.24–50.18 ms including preparation |
| Jump to last page | 0.13–0.19 ms | 0.13–0.15 ms |
| Return to first page | 0.09–0.10 ms | 0.09–0.10 ms |
| Peak RSS for the light pages | 8.62–8.64 MiB | 8.64–8.66 MiB |
| Bytes to render the scan | 100,680,164 | 100,680,164 |
| Time to render the scan | 32.05–58.57 ms | 32.65–91.00 ms |
| Peak RSS including the scan | 138.09–138.14 MiB | 138.08–138.11 MiB |

The largest read request in either mode was 16 KiB. Core Graphics still
held substantially more decoded data on the scan page. Use independent
budgets for source I/O and decoder memory. A production adapter must also
bind each direct read to the current source, make cancellation observable,
and keep partial integrity distinct from a verified spool. These measurements
cover the standalone Core Graphics rasterizer. ArcForge continues to use Hayro
for its built-in PDF viewer.

Run the PDF probe on macOS with Python 3.11 or later and the Swift compiler.

```sh
scratch=$(mktemp -d)
swiftc -O scripts/probe_macos_pdf_ranges.swift -o "$scratch/probe"
python3 -B scripts/probe_macos_pdf_ranges.py --probe "$scratch/probe" --scratch "$scratch"
```

## PDF comparison with the built-in renderer

The paired probe renders the same 512-point pages to 1024 × 1024 bitmaps
with both engines. One fixture has one 8,192 × 4,096 image on page 2. A
control fixture divides the same RGB data between two 4,096 × 4,096
images. Both images in the control fit Hayro's limit of 16,777,216 pixels
per image. The Stored PDF entries contain 100,664,395 and 100,664,619
bytes, respectively. Core Graphics needs an explicit bitmap transform to
make the 512-point page fill a 1024-pixel canvas, so the probe scales the
context and checks scan coverage on an 8 × 8 grid.

The ignored Rust test uses ArcForge's ZIP reader, CRC-checked whole-entry
acquisition, PDF parser, and page renderer. It first verifies that normal
explicit acquisition declines the fixture at 64 MiB, then raises the
byte limits for that test alone. Each sample warms the local archive and
starts fresh processes for pages 1, 3, 1, then for a separate sequence
that also draws page 2. The return to page 1 measures a rerender. The
graphical viewer can reuse a cached texture.

Five samples per fixture ran on macOS 27.2.1 (26B131) ARM64 using Swift
6.4.2 with `-O` and Rust 1.100.1 in the release test profile with LTO off
and 16 codegen units. The product paths came from `77666772a`. Timings
cover headless work in these processes. The Rust first-page time includes
opening the archive and reading and verifying the entry. The spool
first-page time includes the Python ZIP read, CRC check, and spool write.
The spool RSS covers only the Core Graphics process that consumes the
prepared file. The built-in RSS includes ZIP acquisition and rendering.

| Layout and path | Open through first page | Peak RSS for pages 1, 3, 1 | Scan render time | Peak RSS including scan |
| --- | ---: | ---: | ---: | ---: |
| One image, Core Graphics on Stored range | 3.49–4.02 ms | 11.75–11.80 MiB | 30.36–36.35 ms | 141.22–141.23 MiB |
| One image, Core Graphics on verified spool | 36.44–39.80 ms | 11.77–11.80 MiB | 30.13–39.41 ms | 141.20–141.23 MiB |
| One image, built-in whole payload | 19.15–31.76 ms | 119.53–119.78 MiB | Image decode error | 119.80–119.84 MiB |
| Two images, Core Graphics on Stored range | 3.30–5.65 ms | 11.77–11.80 MiB | 33.60–39.16 ms | 141.30–141.33 MiB |
| Two images, Core Graphics on verified spool | 36.90–47.40 ms | 11.75–11.80 MiB | 31.04–32.88 ms | 141.28–141.31 MiB |
| Two images, built-in whole payload | 18.54–19.78 ms | 119.53–119.59 MiB | 98.47–118.59 ms | 269.75–269.83 MiB |

Core Graphics requested 33,615 bytes for pages 1, 3, 1 with one image
and 33,657 bytes with two. The scan added 100,680,164 and 100,729,373
bytes respectively, counting repeated reads. It hit all 64 grid samples
for both layouts. The built-in renderer read and verified the complete
entry before page 1. Acquisition alone took 16.18–23.81 ms across the
layouts. The single image exceeded Hayro's per-image limit and every
attempt returned `Could not decode page images.` The built-in renderer
hit all 64 samples with two images. Returning from page 3 to page 1 took
0.29–0.34 ms with Core Graphics and 1.31–1.59 ms with the built-in renderer.

Use a range-backed source when the renderer accepts one. On the light
pages this avoided reading the scan entirely. The full scan has its own
memory and pixel limits regardless of how the source is acquired. Keep
the built-in renderer's whole-entry budget until it can consume a source
without buffering the complete payload. System Quick Look continues to
receive a private CRC-verified copy under the desktop contract above.

To reproduce, build the benchmark test binary in the release profile and
run the same Swift probe as above. Repeat the Python command with
`--tiled-scan` to measure the control fixture.

```sh
CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
cargo test --locked --release -p arcforge-ui-egui --lib --no-run \
  --message-format json > "$scratch/pdf-build.jsonl"
pdf_test=$(jq -er 'select(.reason=="compiler-artifact" and .target.name=="arcforge_ui_egui" and .profile.test and .executable!=null)|.executable' "$scratch/pdf-build.jsonl")
python3 -B scripts/probe_macos_pdf_ranges.py --probe "$scratch/probe" \
  --scratch "$scratch" --builtin-test-binary "$pdf_test" --repeats 5
```

## Reproduce the archive acquisition experiments

Use Python 3.11 or later and either macOS `time -l` or GNU `time` on Linux.
Start from the commit containing this experiment and choose a scratch
volume with room for the generated fixtures and spool.

```sh
scratch=$(mktemp -d)
cargo test --locked -p arcforge-core --lib --no-run \
  --message-format json > "$scratch/build.jsonl"
test_binary=$(jq -r 'select(.reason=="compiler-artifact" and .target.name=="arcforge_core" and .profile.test and .executable!=null)|.executable' "$scratch/build.jsonl")
python3 -B scripts/probe_preview_spool.py --test-binary "$test_binary" --scratch "$scratch"
```

Add `--ranges-only` for the Stored ZIP experiment alone. Pass
`--arcforge-cli /path/to/arcforge-cli` to include the solid 7z experiment
with an ArcForge CLI built from the same product sources.

Record the source revision, Rust version, OS, profile, and report when
replaying. On macOS, `time -l` needs access to `kern.clockrate` for the
process memory report.

## Implementation follow-up

Use positional ZIP reads when the original bytes are seekable. Use a
bounded working set and a private, generation-bound spool for providers
that decode in sequence. Keep full-file work explicit when a renderer
needs a complete local copy. The native replays cover cancellation and
obsolete work on macOS, Windows, and GNOME Wayland. The stalled-read probes
cover ZIP and gzip TAR transport behavior.

The [bounded viewer work](https://github.com/stokaro/arcforge/issues/52)
owns fullscreen navigation, remaining renderer boundaries, and desktop
coverage beyond these replays. The
[macOS viewer unification](https://github.com/stokaro/arcforge/issues/542)
owns in-window system renderer selection and fallbacks. The
[progress contract](https://github.com/stokaro/arcforge/issues/544)
covers applying cancellation and honest progress to more provider and I/O
paths.
