# PDF, PDB, SWF and FLV: what can be extracted

Research for [#111](https://github.com/stokaro/arcforge/issues/111), 2026-12-18.
The code, fixtures and sample list are in
[research/documents-debug-media](../../research/documents-debug-media/README.md).
The results below describe the prototypes. ArcForge itself reads one part,
the stored PDF attachments described next. See
[format support](../formats.md) for the current limits.

## Stored PDF attachments in ArcForge

A PDF opens as a document. To list its attachments instead, choose the
format yourself.

```sh
afc list report.pdf --open-as pdf
afc extract report.pdf --open-as pdf -o attachments
```

The reader follows the catalog to the `EmbeddedFiles` name tree and never
searches the file for signatures. A stream that the tree does not name is
not listed. Each attachment ends at its declared length, so `endstream`
inside a text file does not cut it. The length, the parameters, the names
and the lists can be separate objects. A name such as `../x.bin` becomes
one safe filename.

It refuses compressed or encrypted streams, incremental updates,
cross-reference streams, links to external files and two names for one
stream. It does not read page annotations or scripts. An attachment has no
checksum that ArcForge verifies.

Regenerate `stored-files.pdf` with `generate.py`, then compare the exported
files with Poppler. The same script checks the PAK, WAD and PE exports.

```sh
cargo test --locked -p arcforge-core --lib pdf_
AFC=target/debug/afc python3 -B research/object-fixtures/check_exports.py -v
```

## Decision

**First: PDF attachments, scripts, metadata and stored images.** Use the
hayro-syntax copy that the desktop already builds for PDF previews. It found
every attachment that pikepdf and lopdf found, with the same bytes. It builds
without image decoders, so the core and the CLI can use it. It needs three
changes first: a total limit on what it keeps in memory, a stop check, and an
error where it now returns a cut stream as a whole one.

**Second: PDB, then SWF and FLV, as small native readers** in the style of the
[object file views](../object-files.md). The layouts are short, and the Rust
candidates either allocate what a hostile header asks for or hide errors.
MSF 7.00, MSF 2.00 and portable PDB come first in that group.

**Later, each as its own task:** MSFZ, whose specification says it is
experimental; decoded PDF images beyond 8-bit gray and RGB; SWF fonts, shapes
and video; FLV codecs beyond AAC, MP3 and H.264.

**Not planned:** running or decompiling any script, opening any address found in
a file, rebuilding source code from a PDB, and decoding audio or video. No
helper program is needed for anything in the first two groups.

## Families and variants

Every result below is from this study unless it says "not run". No variant turned
out to be infeasible. "Slice" is a number under Follow-up work. "hayro" is hayro-syntax 0.7.2 (Apache-2.0 OR MIT),
which was in `vendor/pdfcraft-renderer` at the time, from storytold/pdfcraft
`059dbd6e00507cdfedd755bf6b712f883507fce0`. The prototype now builds with 0.10.0
from [`vendor/hayro-syntax`](../reference/pdf-renderer.md). Its tests on the
committed fixtures pass with that version; the public files were not read again.

| Variant | Identified by | Candidate | Fixture and result | Status | Next step |
| --- | --- | --- | --- | --- | --- |
| PDF, any version | `%PDF-` at offset 0 | hayro; lopdf 0.48.0 (MIT) | `attachments.pdf`, 8 public files | prototype works | Slice 1 |
| PDF EmbeddedFiles name tree | `/Names /EmbeddedFiles` in the catalog | hayro | 4 embedded files in a two-level tree; bytes equal pikepdf 9.5.2 and lopdf | prototype works | Slice 1 |
| PDF FileAttachment annotation | filespec with `/EF` under `/FS` | hayro | `pinned.bin`; also the pdf.js and PDFium samples | prototype works | Slice 1 |
| PDF associated files | `/AF` in the catalog or an object | hayro | `invoice.xml`, which Poppler 25.03 `pdfdetach` does not list | prototype works | Slice 1 |
| PDF external file | filespec without `/EF`, or a stream with `/F` | hayro | address listed, nothing opened; a stream with `/F` is dropped without a message | prototype works | Slices 1 and 2 |
| PDF scripts | `/S /JavaScript`, text or stream | hayro | 3 scripts as bytes | prototype works | Slice 1 |
| PDF metadata | `/Type /Metadata` stream (XMP), `/Info` | hayro | XMP bytes equal pikepdf; title, author, producer | prototype works | Slice 1 |
| PDF images, stored | `/Subtype /Image` | hayro | Raw bytes have the length `/Length` gives. JPEG is a file as stored | prototype works | Slice 1 |
| PDF images, decoded, 8-bit DeviceGray and DeviceRGB | color space and bits in the dictionary | hayro and an own PNG writer | pixels equal Poppler 26.11 `pdfimages -all` in the 4 images compared | prototype works | Slice 3 |
| PDF images, decoded: CMYK, ICC, indexed, other depths, masks | same | hayro with decoders | one indexed image in a PDFium file stays raw | candidate not run | Slice 3 |
| PDF JBIG2, CCITT and JPEG 2000 images | `/Filter` | hayro-jbig2 is in the vendor folder; the other two need a decoder | stored bytes only | candidate not run | Slice 3 |
| PDF sound, rendition, rich media and 3D | `/Sound`, `/Rendition`, `/RichMedia`, `/3D` | hayro | an embedded file in them is found through `/EF`; their own streams are not exported | no fixture | Slice 4 |
| PDF encrypted, whole document | `/Encrypt` in the trailer | hayro; lopdf | RC4 128, AES-128, AES-256 R6, user password and empty user password: same attachment hashes as the clear file in both | prototype works | Slice 1 |
| PDF encrypted attachments only | `/AuthEvent /EFOpen` | hayro with an own check | `open-me` opens `named.txt`. Without the check hayro returns ciphertext as the file | prototype works | Slice 2 |
| PDF attachments under `/EFF` alone | `/EFF` names a filter, the stream has no `/Crypt` | none | all four readers tried return ciphertext; the MD5 check finds it | prototype works (detection only) | Slice 2 |
| MSF 7.00 | `Microsoft C/C++ MSF 7.00\r\n\x1aDS\0\0\0` at 0 | native; ms-pdb 0.1.22 and pdb2 0.11.0 (both MIT OR Apache-2.0); pdb 0.8.0 not run | `sample.pdb`: 20 of 20 streams equal `llvm-pdbutil` 19.1.7; 5 public files: all streams after 0 equal ms-pdb and pdb2 | prototype works | Slice 5 |
| PDB modules, source paths, checksums | DBI stream 3, C13 block `0xF4` | native | 967 of 967 paths and MD5 values equal `llvm-pdbutil` on one MSVC file | prototype works | Slice 5 |
| PDB embedded source | `/src/headerblock` and `/src/files/…` streams | native | natvis file and 4 C# files, CRC and document hash checked | prototype works | Slice 5 |
| MSF 2.00 | `Microsoft C/C++ program database 2.00\r\n\x1aJG\0\0` at 0 | native; ms-pdb; pdb2 | converted from `sample.pdb`: 19 of 19 streams equal in all three. No file from an old Microsoft linker | prototype works | Slice 5, find a real file |
| MSFZ 0 | `Microsoft MSFZ Container\r\n\x1aALD\0\0` at 0, version 0 at 32 | native; ms-pdb-msfz 0.1.10 | converted from `sample.pdb`: equal. No file from a Microsoft tool. pdb2 refuses it | prototype works | Slice 7, experimental |
| Portable PDB | `BSJB` at 0 with a `#Pdb` stream; not MSF | native; symbolic-ppdb 14.0.0-alpha.8 (MIT) not run | 10 public files: paths and hashes; in one, 4 sources equal those of its Windows PDB twin | prototype works | Slice 6 |
| Portable PDB inside a program | PE debug entry type 17, `MPDB` | native; here `embedded_pdb.py` | 3 public files, read statically, then read as portable PDB | prototype works | Slice 6 |
| SWF uncompressed, zlib, LZMA | `FWS`, `CWS`, `ZWS` at 0 | native; swf 0.5.0 (MIT OR Apache-2.0) | one movie in three wrappers gives one body; 17 good and 2 broken Ruffle files | prototype works | Slice 8 |
| SWF images, sounds, binary data | tags 6, 21, 35, 20, 36, 14, 87 | native | JPEG, 32-bit bitmaps to PNG, PCM to WAV; equal known input or ffmpeg's decode | prototype works | Slice 8 |
| SWF fonts, shapes, video, streamed sound, ADPCM, palette bitmaps | tags 2, 10, 19, 22, 32, 48, 60, 61, 75, 83, 91 | none | counted, not exported | candidate not run | Slice 9 |
| SWF ActionScript | tags 12, 59, 72, 82 | native | bytecode as stored | prototype works | Slice 8 |
| FLV 1 container | `FLV\x01` at 0 | native | tags, AMF block, payload per track | prototype works | Slice 10 |
| FLV AAC, MP3, H.264 | audio 10, 2 and 14, video 7 | native | ADTS and MP3 equal ffmpeg 9.1 byte for byte; H.264 decodes to the same frames | prototype works | Slice 10 |
| FLV with the extended video header | bit 7 of the first video byte, then a FourCC | native | HEVC made with ffmpeg: payload only | prototype works (raw) | Slice 11 |
| FLV H.263, VP6, screen video, Nellymoser, Speex, ADPCM | codec number | native | H.263 payload only; the rest have no fixture | no fixture | Slice 11 |
| FLV encrypted tags | bit 5 of the tag type | none | refused with a message, not tested with a file | no fixture | Slice 11 |

Other crates seen on crates.io and not run: pdf 0.10.0 (MIT), flvparse 0.1.0 and
scuffle-flv 0.2.2 (both MIT OR Apache-2.0). swf-parser 0.14.0 is AGPL-3.0-or-later
and is out.

## Output classes and how to check each

A view has to keep these apart, because each has its own proof.

| Class | Example | Check |
| --- | --- | --- |
| Raw | a PDF image stream, an MSF stream, an FLV payload | exact bytes of the stated object. Hash it. There is no checksum in the file |
| Unpacked | an attachment without Deflate, a SWF body | the codec's own end and checksum, then the size and MD5 in `/Params` or the SWF length |
| Generated | PNG, WAV, ADTS, Annex B | a second program decodes it, and the pixels or samples equal the raw data |
| Note | a source path, an address, a name | nothing to save. Never offer it as a file |

An attachment without `/Params` is unverified. With a wrong MD5 it is still
shown, marked "does not match the checksum in the document".

## Hostile input: measured results

Apple M3 Pro, macOS 27.2.1, release build with overflow checks, output limit
256 MiB, `/usr/bin/time -l`. The files come from `generate.py hostile`. "Stops"
means an error and no partial file.

| Input | Size | Native or wrapped prototype | Candidates |
| --- | --- | --- | --- |
| Cyclic name tree, doubling tree, cyclic reference, cyclic `/Length` | under 4 KB | at most one file, 1 ms, 3 MiB | hayro and lopdf: the same |
| Name tree 100,000 nodes deep | 6.3 MB | one file, 0.10 s, 23 MiB | lopdf 0.07 s, 149 MiB |
| `/Length` of 4 GiB, and above 64 bits | 0.7 KB | reads to `endstream`, 3 MiB | hayro the same; lopdf finds no file in the second |
| 200,000 filespecs for one stream | 18.6 MB | one file, 0.31 s, 49 MiB | lopdf 0.22 s, 323 MiB |
| Attachment that inflates to 1 GiB | 1.0 MB | stops at the limit, 0.05 s, 262 MiB | **hayro returns the first 64 MiB as success**; lopdf stops with an error, 71 MiB |
| The same through two Flate filters | 2.5 KB | stops, 0.17 s, 135 MiB | hayro returns 64 MiB as success; lopdf stops |
| Object stream of 1 GiB that no object needs | 1.0 MB | never unpacked, 4 MiB | lopdf unpacks all of them and stops, 263 MiB |
| **24 object streams of 64 MiB** | 1.6 MB | **1,607 MiB, 4.4 s** | hayro the same; lopdf 1,509 MiB |
| MSF directory of 4 GiB | 20 KB | stops, 2 MiB | **ms-pdb panics (integer overflow), 514 MiB**; pdb2 stops |
| Two MSF streams that share a page | 20 KB | stops | ms-pdb and pdb2 read both |
| MSFZ chunk of 1 GiB | 33 KB | stops, 264 MiB | ms-pdb reads it, 2,051 MiB |
| SWF zlib body of 1 GiB | 1.0 MB | stops, 262 MiB | swf 1,060 MiB |
| SWF LZMA body of 1 GiB that declares 1 KiB | 152 KB | stops after 1 KiB, 3 MiB | **swf 1,037 MiB, 4.5 s** |
| SWF bitmap of 1 GiB | 1.0 MB | stops, 263 MiB | not decoded by the crate |
| Sprite in a sprite, 20 KB deep | 21 KB | refused, 3 MiB | swf recurses, 80 MiB, then an error |
| FLV with 4,000,000 tags | 64 MB | 0.12 s, 63 MiB (the file itself) | not run |
| Wrong FLV back pointer, tag past the end, bad AVC configuration | under 60 B | stops, 2 MiB | not run |

Memory in the rows that stop is the 256 MiB this harness collects before it
writes. A product writer streams to the destination and keeps 64 KiB.

**Cancellation**, three runs each with a stop request while work was running:

| Input | Request | Returned at |
| --- | --- | --- |
| 1 GiB inflate in PDF, SWF body, SWF bitmap, MSFZ chunk | 10 ms | 10 to 11 ms |
| FLV tags | 20 ms | 21 ms |
| deep name tree, 200,000 filespecs | 60 ms, 150 ms | 60 to 61 ms, 151 to 152 ms |
| 24 object streams | 500 ms | 539 to 545 ms: one object stream cannot be interrupted |
| two Flate filters | 20 ms | 161 to 168 ms: **not canceled**, the parser's decoder has no stop check |

`Pdf::new` cannot be canceled either. Loading the
18.6 MB file and reading its attachment took 0.08 s. The preview handles this
with a worker whose late result is dropped. A view of a large document needs the
check inside the parser.

## PDF

**Reuse.** hayro-syntax with only its `std` feature has no image decoder. Today it is a dependency of `crates/ui-egui`
alone; a view moves it to `crates/core`. lopdf would be a second parser. It
loads the whole document into its own objects, and it could not open the two
samples that encrypt attachments only ("Unimplemented"). Keep it as a check in
this harness.

**How the prototype reads.** One pass over the objects of the cross-reference
table, following no reference, then one visit to each name tree node for labels.
An attachment is keyed by its stream object, so ten names for one stream are one
file with ten names. This finds attachments that a walk from the name tree
misses, such as `/AF` and annotations. It also finds an attachment that nothing
refers to any more; show it, with that fact in Info.

**Names.** `/UF`, then `/F`, then the tree label. They can hold paths
(`../../escape.txt` in the fixture) and repeat. Use one escaped component, as
for names in object files.

**Traps in the parser**, all seen in its source and in a run unless noted:

- `decoded()` stops at 64 MiB and returns what it has. The prototype inflates a
  lone Flate stream itself and refuses any other chain that reaches the limit.
- Decoded object streams stay in memory for the life of the document. Each is
  limited to 64 MiB, their sum is not.
- A document that encrypts attachments only opens with an empty password, and
  the streams come back as ciphertext. The prototype looks for `/EFOpen` and
  asks for a password. In the pdf.js sample, which lacks that key, a missing or
  wrong password gives `Invalid`, not a password error.
- `/Length` is read as 32 bits. Streams above 4 GiB do not work (source only).
- When `/Length` is wrong, the parser looks for `endstream` and trims white
  space before it. The end is then a guess, and the caller is not told.
- The whole file has to be in memory.

**Encodings.** Raw image bytes are the `/Length` bytes. `pdfimages -all` wrote
two bytes more for JPEG images of a PDFium file: it kept the line end before
`endstream`. JPEG behind ASCIIHex is not a file as stored. A decoded image needs
the dictionary's color space, so raw Flate samples are not an image.

**Checked.** `read fixtures/attachments.pdf`, compared with pikepdf (libqpdf
12.2.0), lopdf and the generator's input:

| Output | SHA-256 |
| --- | --- |
| `notes.txt`, also named `notes copy.txt` | `c121f648d2033bc1c08e221e71f52808b9b6208b9d1bc129ba4d788a8c949688` |
| `données.csv` | `b578a6849f823dee1a5460ce863d17e64d64d617779492c14d8d9896ae97f315` |
| `invoice.xml` (`/AF` only) | `ca82c940fb9e86becff81d044d33849de1e48b0c812c568635b538c6b6834a93` |
| `pinned.bin` (annotation) | `41a8df8d7a09deeda1ce604e394aca7e77f054f4937b3e51c882a84f67de6d1d` |
| `metadata.xmp` | `a314e94eee474d232f7b92d5d05cc5930a32cc897f7d5472e0fb581ea7d68b3f` |
| stored JPEG | `c809230a37b28461201945f2f5f8bdb057e8672cbcdc0242e7ba500a99da381a` |
| stored Flate samples | `0fda113616ef18627ca4453c7b2f6b935ec3b24a3def1aa4dcf294ca9c76a46d` |
| pixels of the PNG | `c5664e42b8587f5e02bf780b7e7b0f5bcd5d51d3c7d8beba512faf2e1d2c963b` |
| `named.txt`, password `open-me` | `3063e057862f287bc4533704c570b35b86be73cffbbc23a8aaf22a19f728e6b8` |

The same document saved by pikepdf with object streams, RC4, AES-128 and AES-256
gave the same attachments, scripts and images. pikepdf rewrites the XMP when it
saves; those bytes equal what it reads back. The pdf.js sample
`encrypted-attachment.pdf` gave `6255a037…`, equal to pikepdf.

**Not run.** Files above 20 MB, public-key encryption, portfolios with folders,
incremental updates with replaced attachments, the `unpacker-free` variant
(which refuses every encrypted document), qpdf's command line tool, which could
not start in the container.

## PDB

**Containers.** MSF 7.00 has a 56-byte header with the page size, page count,
directory size and directory map; numbers are 32-bit. MSF 2.00 has 16-bit page
numbers and a page list in the first page. Stream 0 is the previous directory
and its pages may be used again, so it is exempt from the rule that a page has
one owner. A stream size of `0xFFFFFFFF` means no stream. Sources:
[LLVM's description](https://llvm.org/docs/PDB/MsfFile.html), the documents in
[microsoft/pdb-rs](https://github.com/microsoft/pdb-rs) at
`2081a0dd6f1150cf965dec10855e75cfecfde176`, and the files read here.

**MSFZ** keeps the same streams in chunks packed with Zstandard or Deflate. Its
specification says the format is experimental and can change without notice. We
found no statement that Microsoft's symbol server sends it. It also lets a
fragment run on into the next chunks; ms-pdb 0.1.22 fails on such a file
(`sample-span.pdz`, "Stream fragment byte range is out of range"), so the two
do not agree yet. The prototype reads both samples, and all streams after 0
equal `sample.pdb`.

**What a PDB says about sources.**

- A source path and a checksum are facts about a file that is elsewhere. Show
  them as a generated listing, never as source files.
- `/src/headerblock` lists embedded files. With compression 0 the stream is the
  file. With 101, written by .NET compilers, it is a document record that may
  hold only a hash: so did all 24 records in three public files, while the 4 in
  `EmbeddedSource.pdb` had text. Offer a source only when its length is not zero.
- The CRC field is CRC-32 with a zero start and no final inversion (LLVM and
  .NET files agree).
- `sourcelink` and `srcsrv` streams hold addresses and commands for a source
  server. They are text to read. Nothing in them runs or is fetched.

**Portable PDB** is .NET metadata, not MSF. The `Document` table has paths and
SHA-1 or SHA-256; custom debug records hold embedded source (a 32-bit size, 0
for stored text, then raw Deflate) and Source Link JSON. Layout:
[dotnet/runtime](https://github.com/dotnet/runtime/blob/491b502b66bc0154dc58cd5bcdcd5d7241a496f0/docs/design/specs/PortablePdb-Metadata.md).
In a program it is one Deflate block in the debug directory, and the program
view already reads that file.

**Checked.** In `sample.pdb` the two C files' SHA-256 values equal the source
files, `view.natvis` is `52cd76da266da29ab57f9817692eebccb15b53e3a61acd62e7c4ce9fee28fbf2`.
The four C# sources of `EmbeddedSource.pdb` equal those of its portable twin
byte for byte: `ac504fe6…`, `570265d5…`, `ff082428…`, `fb6c7fe4…`. The hash of
each text equals the hash in its document record.

**Candidates.** ms-pdb brings zstd-sys, a C library that needs a C compiler for
every target. ArcForge already [declined that library](../decisions/zstd-encoder.md). It also allocates from the
header before checking it. pdb2 has no MSFZ. Both are good references and stay
in this harness; product tests use the hashes.

**Not run.** pdb 0.8.0, symbolic-ppdb, types and symbols beyond raw streams, old
C7 line data, `/DEBUG:FASTLINK` files, a PDB above 100 MB.

## SWF

A SWF is an 8-byte header and a body; `CWS` and `ZWS` pack the body. Unpacking
gives one `FWS` movie. It is still one file, so name the action "Unpacked
movie", not "Extract all assets". Resources are separate entries from a walk
over the tags. Keep the tag as stored next to each conversion:

- `DefineBits` (6) needs the tables of tag 8, so its JPEG is generated. Tag 21 is
  an image file as stored. Tag 35 adds a zlib alpha plane, a second entry.
- 32-bit bitmaps store premultiplied alpha. PNG needs it divided out, which
  loses precision: in a Ruffle sample the stored `80 00 00 7E` gives blue 251.
- Sound format 3 gets a WAV header. MP3 loses a two-byte seek field.
- A sprite may not hold a sprite. Import tags and `SymbolClass` are addresses
  and names.

The LZMA header states a dictionary size. The prototype refuses more than
64 MiB; the product has its own [decoder memory rule](../decisions/decoder-memory.md).
A body shorter or longer than the header says is an error here. The swf crate
logs a decompression error and returns what it has: for Ruffle's
`lzma-length-too-large.swf` it reports success with a 43-byte body. The product
should offer such a partial body with a warning.

**Checked.** All three wrappers give the movie `492ff0dd5d3d5ab5c65b4a8daf0a5a93a084e3868e11301d4fbe823a08ebf64f`.
From Ruffle's files, the binary data equals `embed-data.txt`, the WAV decodes to
the samples of `test-sound.wav`, and the lossless bitmap equals `dummy.png`.
ffmpeg decoded the three JPEG files.

**Not run.** Encrypted or obfuscated movies, GFX files, JPEG XR, the repeated
header that some old encoders put before a JPEG.

## FLV

An FLV is a 9-byte header and tags of type, 24-bit size, time and payload, each
followed by its own size. Three levels are separate features:

1. container: list tags and times, save the `onMetaData` block and each track's
   joined payload as stored;
2. remux: wrap AAC as ADTS, H.264 as Annex B, copy MP3. No decoding;
3. decoding to pixels or samples: not planned.

**Checked.**

| Output | SHA-256 | Compared with |
| --- | --- | --- |
| `audio.aac` | `e5d00050724972018f63128688b4e795de6b975166ac37ef730a9016fc89ab23` | `ffmpeg -i h264-aac.flv -map 0:a -c copy -f adts`: equal |
| `audio.mp3` | `49bddae020ea7815d4cc556d6e12d95bef032cd8b4c5952ace0cbf1a01824dc8` | `ffmpeg -i h263-mp3.flv -map 0:a -c copy -write_xing 0 -id3v2_version 0 -f mp3`: equal |
| `video.h264` | `ea7d8b8028f70b5ee9d7b8aa4df3c161630d426f963d73347b49294a72bcd1b3` | `ffmpeg -i h264-aac.flv -map 0:v -c copy -f h264`: other bytes, same decoded frames `ca0b5758…` |

Elementary streams lose the tag times. A file with gaps or variable frame rate
plays out of step, so a later MP4 writer is worth its own task.

**Not run.** Files from real cameras or streaming servers, multiple tracks,
files cut during recording.

## Platforms and safety

The ten tests pass on macOS arm64, on macOS x86_64 under Rosetta, and on Linux
x86_64 (`rust:1.100.1-trixie`). `cargo check` passes for hayro-syntax, flate2, ruzstd, lzma-rust2, lopdf, pdb2
and swf on Windows x86_64 and arm64. Nothing ran on Windows or Linux arm64.

The sources have no network or process call. The Linux and macOS programs import
no socket, name lookup, exec, spawn, fork or dlopen function. A system call trace
was tried and did not start in the container. Tests assert that an import address
and an external filespec give a note without bytes. No sample program was started.

## Follow-up work

All slices target macOS, Windows and Linux on x86_64 and arm64, in the core and
the CLI. All are read-only views. Tests include a cut file, a bomb and
cancellation, and compare with hashes recorded here.

1. **PDF contents view.** Open a PDF as a container of attachments, scripts,
   metadata and stored images, through Open As, so a PDF stays a document by
   default. Provider: the vendored hayro-syntax, moved to the core. Fixtures:
   both PDFs here. Needs slice 2.
2. **PDF parser limits.** A total limit for object streams, a stop check in
   loading and decoding, an error for a cut stream, a distinct password error,
   `/EFOpen`, `/EFF`, streams with `/F`, and a flag for a guessed `/Length`.
   Provider: patches to the vendored copy, offered upstream. Fixtures: the
   hostile generator.
3. **PDF decoded images.** Save as PNG or TIFF: gray and RGB first, then CMYK,
   ICC, indexed, masks, JBIG2, CCITT, JPEG 2000. Provider: native, with the
   hayro decoders where they exist. Compare with `pdfimages`.
4. **PDF sound, renditions, rich media and 3D.** Save their streams as stored.
   Provider: hayro-syntax. Needs fixtures.
5. **PDB view for MSF 7.00 and 2.00.** Streams by number and name, a generated
   listing of modules, source paths and checksums, embedded sources as files.
   Provider: native. Fixtures: `sample.pdb`, `sample-msf2.pdb`. Find a real
   MSF 2.00 file that may be used.
6. **Portable PDB view**, alone and inside a .NET program. Metadata heaps,
   documents, embedded source, Source Link. Provider: native, beside the PE
   view. Needs a generated fixture.
7. **MSFZ, experimental.** The same view over MSFZ 0, refused for any other
   version. Provider: native with the existing Zstandard and Deflate decoders.
   Needs a file made by a Microsoft tool and an answer on fragments that cross
   chunks.
8. **SWF view.** Unpacked movie, images, sounds, binary data, ActionScript as
   data, names and import addresses. Provider: native. Fixtures: the three SWFs.
9. **SWF conversions.** Palette and 15-bit bitmaps, JPEG with alpha to PNG,
   ADPCM and streamed sound, embedded video to FLV, fonts, shapes to SVG.
   Provider: native. One task for each output format.
10. **FLV view.** Tags, metadata, raw tracks, ADTS, MP3, Annex B. Provider:
    native. Fixtures: both FLVs.
11. **FLV codecs and MP4.** HEVC, AV1 and VP9 under the extended header, H.263,
    VP6, Speex and others, encrypted tags, MP4 output with times. Provider:
    native for containers. Needs fixtures. Decoding stays out.
