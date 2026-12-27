# Single-file compressed streams

ArcForge opens a file compressed on its own as a document with one file. The formats are gzip, zlib, bzip2, XZ, LZMA (`.lzma`), Zstandard, LZ4, lzop (`.lzo`), Brotli, lzip, Unix compress (`.Z`) and SZDD (`.ex_`). The core and CLI also read raw Deflate and raw LZMA2 when the caller specifies the format. ArcForge writes gzip, zlib, bzip2, XZ, Zstandard, Brotli and lzip from one selected file. The built-in provider is `stream-rs` (`crates/core/src/archive/stream`). Its codecs are pure Rust crates pinned in `Cargo.lock`, and no C library is linked. The [format support page](formats.md) lists the status of each operation, generated from the same records the code is checked against.

| Format | Codec crate | Recognized by | Check | Writes |
| --- | --- | --- | --- | --- |
| gzip | flate2 1.1.11 (zlib-rs); miniz_oxide 0.9.1 writes level 1 | `1F 8B 08` | CRC-32 and ISIZE per member | levels 1–9, default 6 |
| zlib | flate2 1.1.11 (zlib-rs); miniz_oxide 0.9.1 writes level 1 | `.zz` name and a valid header | Adler-32 | levels 1–9, default 6 |
| bzip2 | bzip2 0.6.1 (libbz2-rs-sys) | `BZh1`–`BZh9` | block and stream CRCs | levels 1–9, default 9 |
| XZ | lzma-rust2 0.27.0 | XZ stream header | each stream's check type, and every index record | presets 0–6, default 6, CRC64 |
| LZMA | lzma-rust2 0.27.0 | `.lzma` name and a valid header | none | read only |
| Zstandard | ruzstd 0.9.1; zstd-codec 0.10.2 writes levels 2 and 3 | frame or skippable-frame magic | content checksum when present, and the recorded content size | levels 1–3, default 1 |
| Brotli | brotli 9.1.3 | `.br` name and a first byte that is not the large-window code | none | levels 0–11, default 9 |
| lzip | lzma-rust2 0.27.0 | `LZIP`; version 1 is decoded, another is unsupported | CRC-32, data size, member size | presets 0–6, default 6 |
| LZ4 | lz4_flex 0.14.2 decodes the blocks, twox-hash 2.1.5 computes the checksums | `04 22 4D 18`; `02 21 4C 18` before a block of a legacy frame; skippable frames before either | header checksum; block checksums, content checksum and content size when present | read only |
| Raw Deflate | flate2 1.1.11 | explicit `deflate-raw` | none | read only |
| Raw LZMA2 | lzma-rust2 0.27.0 | explicit `lzma2-raw` | none | read only |
| compress | ArcForge's own LZW decoder | `1F 9D` | none | read only |
| lzop | ArcForge's own LZO1X decoder | `89 4C 5A 4F 00 0D 0A 1A 0A` | header checksum; Adler-32 or CRC-32 of each block, when present | read only |
| SZDD | ArcForge's own decoder | `53 5A 44 44 88 F0 27 33` | none | read only |

lzma-rust2 is built without its `optimization` feature, so it contains no unsafe code. The LZW decoder follows the classic `compress` 4.2 decoder that ncompress keeps.

## Routes and fallbacks

The claims follow the backend each crate actually compiles, not its name. flate2 uses its `zlib-rs` feature, so Deflate, zlib's Adler-32 and gzip's CRC-32 run in zlib-rs 0.6.9, a Rust port of zlib, which picks AVX2, PCLMULQDQ or the Arm CRC instructions when the processor has them; a rewrite that keeps the source's gzip header computes its CRC-32 with crc32fast. zlib-ng and the C zlib are not compiled. flate2 builds that one backend for the whole program, so where zlib-rs writes larger or slower output than miniz_oxide 0.9.1, ArcForge calls miniz_oxide's compressor directly: level 1 of gzip and zlib, and levels 1 and 2 of ZIP entries through a [patched zip](../THIRD_PARTY_NOTICES.md#zip-writer-source). The other levels run in zlib-rs, some at a higher zlib-rs level than their own number, and zlib-rs decodes every stream ([level table](verification/ouch-comparison.md#each-levels-encoder), [#875](https://github.com/stokaro/arcforge/issues/875)). bzip2 0.6.1 builds libbz2-rs-sys 0.2.7, a Rust implementation behind the libbzip2 API, not the C library. lzma-rust2 implements LZMA, LZMA2, XZ and lzip itself, and sha2 computes the XZ SHA-256 check. ruzstd 0.9.1 decodes Zstandard and writes level 1. zstd-codec 0.10.2, which forbids unsafe code and has no dependencies, writes levels 2 and 3 ([decision](decisions/zstd-encoder.md)). brotli 9.1.3 with brotli-decompressor 6.4.1 is Rust in both directions.

One capability has no Rust route at these versions:

- XZ and lzip presets 7 to 9: lzma-rust2 supports them, but they need 186 to 674 MiB to compress, so the limit is memory, not the backend. liblzma would need the same.

Zstandard's levels are ArcForge's 1 to 3, not the reference tool's 1 to 22: level 1 is ruzstd's fastest level, and levels 2 and 3 are zstd-codec's Better and Best, with a window of 2 MiB or, for a file of 128 KiB or less, its size rounded up to a power of two and at least 1 KiB. Long mode and the reference tool's higher levels are not written.

## Zstandard dictionaries

A Zstandard frame names the dictionary it was compressed with by a number, never by a file name ([#380](https://github.com/stokaro/arcforge/issues/380)). When the first frame of a selected file names a dictionary, the [desktop alert](../screenshots/zstandard-dialogs/README.md) shows the required ID. **Choose File…** asks for that one file, including when the file picker granted access only to the stream. No folder grant is needed. The CLI exits with code 18 and names the option, for example `--sidecar $'dictionary 1067990964'=PATH` on Unix and `--sidecar "dictionary 1067990964=PATH"` on Windows. ArcForge never looks for a dictionary beside the file. The chosen file is read whole, up to 32 MiB, and must start with the dictionary magic number `37 A4 30 EC`, have the ID the frame names and tables that decode; otherwise the open refuses it, says why, and another file can be chosen. The dictionary stays in memory while the file is open, counts toward the frame's memory, and Info shows its ID. A raw-content dictionary, which has no magic number, is refused. A frame in an archive inside another archive, and a later frame that names another dictionary, are refused with the dictionary's ID. A compressed TAR whose frame names a dictionary opens as a stream with one TAR file, which can be opened in turn.

LZMA and compress writing is left out by choice, not for lack of a route: neither format checks its data, and XZ and gzip replace them.

## LZ4 frames

ArcForge reads version 1.6.4 of the [frame format](https://github.com/lz4/lz4/blob/v1.10.0/doc/lz4_Frame_format.md) and the legacy frame that `lz4 -l` and the builds of Linux kernels write ([#1082](https://github.com/stokaro/arcforge/issues/1082)): linked and independent blocks, all four block sizes, stored blocks, several frames one after another and skippable frames. ArcForge reads the frames itself, and lz4_flex decodes the blocks with its safe decoder. lz4_flex has a frame reader as well. It is not used, because ArcForge has to count the input, output and memory of each block, start in the middle of a TAR, and name the check that failed. Writing LZ4 is not implemented. Zstandard, which ArcForge writes, makes smaller files.

- **Checks.** The header checksum is always there and always checked. The checksums of the blocks and of the content, and the content size, are checked when the header says that they are there. A content size of zero counts as unknown, as `lz4` takes it. `lz4` writes a content checksum unless it is told not to. Only a content checksum in every frame makes Test say verified. The checksum of a block covers its bytes and not the bit that says whether they are stored or compressed, so on its own it does not vouch for the data.
- **Dictionaries.** A frame that names a dictionary is refused with the ID, and the CLI has no `--sidecar` for it. This differs from Zstandard. An LZ4 dictionary is any file, with no magic number and no ID in it, so nothing can show that a chosen file is the right one, and without a content checksum a wrong one gives wrong data without an error. `lz4 -D` does not even record that it used a dictionary. Such a frame ends with an error at the first block that refers to data before its start, which says that the frame needs a dictionary if the block has a checksum, and names that possibility otherwise.
- **Legacy frames.** They have a magic number and blocks of 8 MiB of data, and no checksum, size or end mark. The magic number is accepted when the file ends there or a possible block size or another LZ4 frame follows. Test says unverified. `lz4` also reads blocks behind one that holds less than 8 MiB, and so does ArcForge when they are whole; anything else there is other data. A file that is cut inside a block is truncated. One that is cut exactly behind a block of 8 MiB, or behind the magic number, looks like a shorter file, and nothing in it can tell. The four bytes with the size of the data that a kernel build adds at the end are compared and left out.

## lzop files

lzop writes a header with the name and the time of a file, and then blocks of up to
256 KiB in LZO1X ([#1119](https://github.com/stokaro/arcforge/issues/1119)). No description
of the header was found, so it is read as lzop 1.04 wrote it with each of its options, and
the generator of the corpus has those options. The LZO1X data follows the
[description](https://docs.kernel.org/staging/lzo.html) in the Linux documentation.

- **Several files.** `lzop a b -o x.lzo` puts them one behind the other, as gzip does with
  its members. They decode to one file, as `lzop -dc` gives them.
- **Checks.** The header checksum is always compared. The blocks have an Adler-32 by
  default, a CRC-32 with `--crc32`, one of the packed form as well with `-CC`, and none with
  `-F`. Then Test says unverified.
- **Not read:** files of lzop before 0.94, headers with an extra field, and methods other than
  LZO1X. They are refused by name.

## SZDD files

COMPRESS.EXE of MS-DOS and the setups of old Windows programs have files such as
`SETUP.EX_`. The header keeps the letter that the underscore stands for, so the entry is
`SETUP.EXE`. `mscompress` keeps no letter and adds the underscore to the whole name. A file
that ends early is truncated, because the header has the size. The format has no check. It is
read from this [description](https://www.cabextract.org.uk/libmspack/doc/szdd_kwaj_format.html).
Its relative KWAJ is named and not read.

## Detection

Signatures are checked first. Zstandard and LZ4 share the magic numbers of skippable frames, so the first frame behind them decides. When a skippable frame is longer than the 512 bytes that are read, a `.lz4` or `.tlz4` name chooses LZ4 and any other name Zstandard. Opening the file then finds the first frame and uses its format. Brotli, zlib and `.lzma` have no reliable signature, so the registry consults a provider's `recognizes_name` only when no provider recognizes the first 512 bytes. A suffix therefore never overrides a signature, and these three formats are never chosen from content alone. A `.zz` file must also start with a valid zlib header and a `.lzma` file with valid properties. A `.br` file may start with any byte except the one window code RFC 7932 leaves invalid (low bits `0010001`, used by large-window Brotli), so the suffix is what chooses Brotli.

## Headerless input

Use an explicit format for a file whose producer is known ([#378](https://github.com/stokaro/arcforge/issues/378)).

```sh
afc test notes.deflate --open-as deflate-raw
afc extract notes.lzma2 --open-as lzma2-raw --output recovered
```

The core accepts the same IDs in `OpenRequest.open_as`. The selection applies to one open. Neither ID appears in automatic detection, even for these file names. A matching suffix is removed from the output name. Other names gain `.out`. The desktop does not offer a raw format picker.

Both decoders require one complete stream and reject any bytes after its end. Deflate uses a 32 KiB history window. LZMA2 uses an 8 MiB dictionary with no preset data. A stream that refers further back cannot be decoded. Neither format records a check value or identifies its wrapper. Successful decoding alone cannot establish that the choice was correct. Compare the output with an independent digest before relying on it. The same read, output, memory, cancellation and time limits apply as for the other streams.

## The one entry

The entry is named after the compressed file without the format's suffix, compared without case: `notes.txt.gz` holds `notes.txt`. A short TAR suffix gives a TAR name: `backup.tgz`, `.tbz`, `.tbz2`, `.tb2`, `.txz`, `.tzst`, `.tlz4` and `.taz` hold `backup.tar`. The files that the games of Egosoft pack with gzip get the name that the games look for: `.pbd` holds a `.bod`, `.pbb` a `.bob`, and a `.pck` holds a `.xml`, `.txt` or `.dds` by its first bytes ([#1032](https://github.com/stokaro/arcforge/issues/1032)). A file without a known suffix gets `.out` appended, as `gzip -d` refuses such a name. The name is ArcForge's own, so it is made one that extraction accepts on every system, rather than refusing the extraction: control characters, path separators and the characters Windows reserves (`< > : " | ? *`) become `_`, trailing dots and spaces are dropped, a Windows device name such as `con.txt` gets a leading `_`, the result is limited to 255 bytes, and an empty result becomes `payload`. `backup-10:15.sql.gz` therefore holds `backup-10_15.sql`. The name has provenance `source_name`. A name, time or comment stored in a gzip header is shown in Info and never decides where output goes.

The size is recorded only by XZ (every stream's index), lzip (every member's trailer) and an `.lzma` header that declares it. For the other formats the size is unknown until the stream is read, so it is shown as Unknown, `?` or an empty field, never 0; `info` prints `Uncompressed bytes: Unknown` and `info --json` has `uncompressed_size: null`. In `list --json` an entry's ZIP-shaped fields (`size`, `crc32`, `compression_method` and the raw fields) are zero or empty for a stream, which has no ZIP record; its `container` object holds what the stream records, with `null` for an unknown size ([container entry model](architecture.md#container-entry-model)). gzip's ISIZE is not used as the size: it holds the last member's size modulo 4 GiB. The packed size is the file's length. A CRC-32 is listed only for a single-member lzip file, where it covers the whole payload. The entry's codec (`deflate`, `bzip2`, `lzma2`, `lzma`, `zstd`, `lz4`, `brotli` or `lzw`) is what the Method column and `list` show.

## Reading and its results

Preview, Hash, Test and Extract decode the whole stream from its start. Concatenated members are decoded in order for gzip, bzip2, XZ, lzip, Zstandard and LZ4, and the skippable frames of Zstandard and LZ4 are skipped. zlib, LZMA, Brotli and compress hold one stream. Decoding ends with one typed result:

| Result | Meaning | Reported as |
| --- | --- | --- |
| Truncated | The input ended inside a header, member, frame or trailer. A file that ends inside its signature is truncated too. | invalid archive |
| Trailing data | Bytes follow the data of a raw Deflate, LZMA or LZMA2 file. Nothing in such a file names its format, so they say that the choice was wrong. | invalid archive |
| Check mismatch | A named check failed: gzip CRC-32 or ISIZE, zlib Adler-32, lzip CRC-32, data size or member size, a Zstandard content checksum or frame content size, an LZ4 header, block or content checksum or content size, an XZ check, or an XZ index record that does not match its block. libbzip2 reports a CRC mismatch like other damage. | invalid archive |
| Damaged | The data does not decode. | invalid archive |
| Needs dictionary | A zlib stream with a preset dictionary (its Adler-32 is named), or a Zstandard frame whose dictionary was not chosen ([#380](https://github.com/stokaro/arcforge/issues/380)), with its ID. An LZ4 frame that [needs a dictionary](#lz4-frames). | unsupported |
| Unsupported | A valid feature the decoder does not handle, such as compress codes wider than 16 bits, an XZ filter lzma-rust2 does not implement, an lzip version other than 1, or an LZ4 frame of another version or with a reserved bit. | unsupported |
| Limit | A budget below was reached. | limit exceeded |
| Canceled, source changed, I/O | As for every provider. | the matching error |

Bytes behind a complete stream do not make it damaged ([#1071](https://github.com/stokaro/arcforge/issues/1071)). `00` and `1A` bytes up to the end of the file are padding and are not mentioned. Any other data is left out, and a warning gives its place, as `gzip` and `bzip2` do. Test then still says verified, because the checks of the format covered all that the stream holds. XZ defines its own padding, in groups of four zero bytes; any other count is mentioned as other data. The start of another member that is cut off is damage. A file with the name of another format that ArcForge opens, such as a cut `.dmg` that begins with a bzip2 stream, is not a compressed file with other data behind it: Test reports it as damaged, and the extraction writes what the stream holds and says that the rest is missing. A `.tar.gz` and the compressed parts of packages follow the same rule.

Test reports an entry as verified only when a check in the format covered all of its data. A raw Deflate, raw LZMA2, Brotli, LZMA or compress file, an XZ file with any stream of check type None and a Zstandard or LZ4 file with any frame without a content checksum decode cleanly but test as unverified, and Hash labels the digest as unconfirmed. Both commands exit with code 11 for these entries. A truncated compress file reads as a shorter one, because the format records no size. An `.lzma` header that declares the size may also be followed by an end marker, as liblzma accepts.

Each decode opens its own input cursor and checks that the file's identity,
length and modification time match the opened document. At completion it
checks that the file is unchanged and that the path still names that source.
A stalled read can keep its own cursor until it returns, while a retry can
open a separate one. When concurrent reads both need an uncached decoder
memory estimate, each header walk charges its own input budget. The cache
holds the completed estimate without holding a lock during a read.

## Budgets

The decoder enforces these budgets while it reads, and checks cancellation between reads:

- Decoded bytes: the preview limit for Preview. Extract and Test, which the user starts and can stop, have no output limit, as for ZIP: extraction stops while 256 MiB (less on a small volume) are still free on the destination ([extraction limits](zip-browser.md#default-extraction-limits)). When the size is recorded (XZ, lzip, `.lzma`) and would leave less than that, nothing is written; a gzip, bzip2, Zstandard, LZ4, Brotli, zlib or compress stream, which records none for the whole file, is written until the reserve is reached and the partial file is reported. A limit that a CLI flag sets applies in the same way. Progress shows the bytes decoded.
- Input bytes: the read budget of the operation. Extract and Test have none.
- Time: the deadline of the operation that reads. Opening and Preview have the archive limits' short deadline; Extract and Test have none, and Stop ends them.
- Memory: what the data needs, with no fixed bound for work the user starts ([decision](decisions/decoder-memory.md)). The window is the declared dictionary or window, or less where the size is known: the size XZ's index, lzip's trailer, the `.lzma` header or a Zstandard frame records, or what a preview or a format check decodes before it stops. The need named is what the library takes: an LZMA window with its literal tables and state; for XZ, whose window grows as data arrives, the next power of two past the data, where that is less than the dictionary; for Zstandard, ruzstd's ring buffer of up to twice the window and its tables; for LZ4, one packed block and one decoded block with 128 KiB before it, about 8.2 MiB for the largest blocks and 16.2 MiB for a legacy frame. lzip and `.lzma` dictionaries and Zstandard windows are checked against their headers before decoding; XZ checks each block's dictionary through the decoder's own memory limit. Before an extraction or a test writes anything, the headers of every lzip member, XZ stream and block and Zstandard frame are read and the largest need is checked. A need past the memory available, or past 256 MiB when that cannot be measured, stops the work before anything is written: the desktop asks, naming the amount, and the CLI names `--max-memory-bytes`. An automatic preview takes at most 256 MiB. A Zstandard frame without a content size, as `zstd --long=31` writes from a pipe, needs its whole window. [Size and work limits](reference/limits.md) lists this and the other limits that remain.

Opening reads a few KiB of headers. For XZ it also walks back from the end of the file through each stream's footer, index and header to sum the recorded sizes, and for lzip through each member's trailer. Both walks spend the read budget, stop at the deadline or a cancel, and give up after 4,096 streams or members, or on an index over 1 MiB, leaving the size unknown; decoding still reads every stream. A gzip header is read whole, as RFC 1952 sets no limit on its name or comment: a long one counts in the open's progress and stops at Cancel. Info shows the first 1,024 bytes of the name and the comment, followed by `…` when there is more; the file keeps them whole, and a `.tar.gz` save copies them whole.

An extraction stopped by a budget or cancellation keeps the partial file and names it in the report's `incomplete` entry, as for any provider ([extraction outcomes](architecture.md#extraction-placement-and-partial-outcomes)). When the data is damaged, no file is kept: the report names it as damaged, and `afc extract` ends with exit code 11 ([damaged files](zip-browser.md#damaged-files)).

## Writing

New Archive and `create --format` write one regular file as a stream. Several inputs or a folder are refused before an output is chosen, unless Separate Outputs makes each selected file a stream of its own (see below). The writer uses the ZIP writer's input plan and its verified reader, so a file that changes while it is read is refused. The output is staged next to the destination and decoded again with ArcForge's own decoder; the decoded bytes must match the input's size and SHA-256, and the decoder must read the whole stage, before the stage is linked to the chosen name. The document shown afterwards is opened from the verified stage before it is linked, as for a new ZIP, so nothing after publication can fail or be canceled. An existing file is never replaced, and a canceled or failed write leaves no output.

Compressing one file has no time limit and no size limit. The ZIP write limits do not apply: the input is the user's own file, so there is nothing to bound but the time the user is willing to wait, and the verification decode is bounded by the input's size and the stage's length. Progress names the phase (compressing, verifying, saving) with the share done and the bytes, in the desktop status line and in each `CreateProgress`; **Stop** or **Cancel operation** in the desktop, or interrupting `create`, stops it and removes the stage.

### Separate Outputs

Separate Outputs (`create --each DIR --format FORMAT` in the CLI, **One ZIP per Input…** then **Format…** in the desktop) writes one stream per selected file, named after the file with the format's suffix: `notes.txt` becomes `notes.txt.gz` ([#379](https://github.com/stokaro/arcforge/issues/379)). Each output goes through the same path as a single stream: the same input checks, its own private stage beside the destination, the decode check against the input's size and SHA-256, and exclusive publication. Names follow the rules of One ZIP per Input: two inputs with the same file name get `notes.txt.gz` and `notes.txt (2).gz`, and a name that already exists in the destination folder refuses the whole batch before anything is written.

A stream holds one file, so a selected folder cannot become one. The plan lists it as skipped with the reason `is a folder, and a compressed file holds one file` (`folder_in_stream` in JSON), and does not read it. As with any input problem, the batch is refused until the user accepts the eligible items (**Use Eligible Items…**, `--skip-problems`). Choosing ZIP archives as the type includes the folder again.

The outputs are written one after another. A cancel, an input that changes while it is read, or a failed write stops the batch: the outputs already published stay, the one being written leaves no stage, and the inputs are never changed. The error (`create_batch_incomplete`) names the outputs that exist, for example `saved 1 gzip file before stopping`. Like a single stream, the batch has no time or size limit, keeps the free-space reserve on the destination volume, and shows which file of how many it is compressing.

The output is deterministic: no header stores a name, a time or permissions, so the same file and level always give the same bytes. gzip writes operating system 255 (unknown), as `gzip -n` writes no name or time. XZ uses a CRC64 check. Presets 7 to 9 are not offered for XZ and lzip, because they need 186 to 674 MiB of memory to compress. Zstandard writes levels 1 to 3 and a content checksum, with no content size, as `zstd` writes from a pipe. Brotli uses a 4 MiB window. lzip writes one member. LZMA, compress and LZ4 are read only. LZMA and compress have no check value, and XZ and gzip replace them.

gzip is compressed on several threads, as pigz does, whether it holds one file or a TAR ([#874](https://github.com/stokaro/arcforge/issues/874)). The data is cut into blocks of 128 KiB; each block is compressed on its own with the last 32 KiB before it as a preset dictionary, so matches still reach back across the cut, and ends with an empty stored block that brings the output to a byte boundary. The blocks are joined in order into one Deflate stream in one gzip member, with the CRC-32 and size of the whole input, so every gzip reader reads it. The bytes depend on the data and the level only, not on the number of threads or on how the data arrives; an input under 128 KiB is one block, compressed on the calling thread. At level 6 the output is 0.02 to 0.05 percent larger than one stream compressed on one thread ([measurements](verification/ouch-comparison.md#gzip-on-several-threads)). The writer uses up to 16 threads, one per processor the system offers, and holds at most two blocks per thread in flight, about 9 MiB with 16 threads; a full queue makes the writer wait, so a cancel or a failed write stops it within a few blocks and dropping it stops its threads.

## Metadata

The create policy drops modification time, permissions, ownership, ACLs, extended attributes and resource forks, because a stream stores only data, and refuses links and special files. The extract policy gives the decompressed file the current time and default permissions. A gzip header's time and comment are shown, never applied. Both policies appear in plans, reports and `doctor --json`; `create --dry-run --format` shows the stream policy, not the ZIP metadata mapping of the plan's rows.

## Desktop and CLI

In the desktop, New Archive with exactly one file lists the single-file formats, such as **XZ file**, in the save panel's file types (#502). Choosing one changes the name to the file's name with the format's suffix and, where the format has more than one level, asks for the level, the default first and at most three levels to a page. The review then says **One file, without a ZIP**, and its **Options…** asks for the level again. Adding more inputs returns the plan to ZIP and says why. While the file is compressed the status line shows, for example, `Compressing Agenda.txt as XZ · 37% · 3.0 MiB of 8.0 MiB`, with **Stop** beside it. For several files, **One ZIP per Input…** behind the review's **Options…** makes each input its own output, and **Format…**, first among its options, chooses ZIP archives or one of the single-file formats, two to a page; a format with levels then asks for the level. The review is titled **Review New Compressed Files**, names each output, and says that a selected folder is skipped and why. Choosing a destination opens the platform's folder panel, titled **Choose Folder for New Compressed Files**, and the status line counts the files: `Compressing notes.txt as gzip, 2 of 5 · 25% · 1.0 MiB of 4.0 MiB`. The result alert, **New Compressed Files**, lists the saved paths. An opened stream shows one row, the codec in the Method column and Unknown where the size is not recorded; Extract, Test, Hash, Preview and exporting the entry work as for a ZIP entry. `info` reports a stream as read only, because it takes no edits. Info lists what the headers record: a gzip header's stored name, time and comment, the check, the dictionary, window or block size, and the member count for lzip. `info` prints the same lines, and `info --json` has them in `properties.format_details`.

The CLI uses the same commands for streams as for ZIP:

```sh
afc create notes.txt.xz notes.txt --level 6
afc create --each out --format gzip --skip-problems notes.txt data.csv photos
afc list notes.txt.xz
afc test --json notes.txt.xz
afc extract --output out -- notes.txt.xz
```

`--level` follows the format's range; `--compression` and `--size` apply to ZIP only.

## Composition

`stream::decode(format, reader, writer, budget, progress)` decodes any reader into any writer under the budgets above, and `stream::read_facts` reads the headers. The [TAR provider](tar.md) ([#79](https://github.com/stokaro/arcforge/issues/79)) uses them for compressed TAR rather than duplicating codecs, and writes compressed TAR through the same encoders. It also starts a decoder [in the middle of a stream](tar.md#places-to-start), where the format allows that. A stream whose first 512 decoded bytes are a TAR header opens as that TAR in one step; any other stream keeps opening as one file.

## Evidence

`tests/fixtures/stream-corpus.txt` holds 67 fixtures written by the reference tools, never by ArcForge: gzip 1.13, bzip2 1.0.8, XZ Utils 5.8.1, lzip 1.25, zstd 1.5.7, lz4 1.10.0, brotli 1.1.0, ncompress 5.0, and CPython 3.13.5's zlib 1.3.1 for zlib streams. zlib 1.2.12 and XZ Utils 5.8.5 produced the raw streams. zlib 1.3.2 and XZ Utils 5.8.3 reproduced all six byte for byte. They include concatenated members, empty and highly compressed inputs, every XZ check type, stream padding, skippable frames, zlib and Zstandard dictionaries, and LZ4 frames with every block size, linked and independent blocks, stored blocks, each choice of checksums, a legacy frame, one with the size that a kernel build adds, and one made with a dictionary. The header lists the tool versions and each payload's size and SHA-256. ncompress 5.0's `-b 9` output is not used: neither ncompress nor gzip decodes it, because ncompress's encoder and decoder disagree on when a 9-bit table is full. To regenerate the corpus:

```sh
docker run --rm -i debian@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0 bash -c \
  'apt-get update -qq && apt-get install -y -qq --no-install-recommends gzip bzip2 xz-utils lzip zstd lz4 lzop brotli ncompress mscompress python3 >/dev/null && cat > /tmp/gen.py && python3 -I /tmp/gen.py' \
  < scripts/generate_stream_fixtures.py > tests/fixtures/stream-corpus.txt
```

`tests/fixtures/zstd-dictionary.txt` holds the dictionary the corpus's `zstd/dictionary.zst` names, a second dictionary with another ID, and a frame compressed with the first, all from zstd 1.5.7 (#380). The frame is the corpus's, byte for byte, which shows the training reproduces. To regenerate it, run the same image with `zstd python3` installed and `scripts/generate_zstd_dictionary_fixtures.py` in place of the corpus script, writing `tests/fixtures/zstd-dictionary.txt`.

`crates/core/src/archive/stream/tests.rs` decodes every fixture, and covers concatenation, named check failures, truncation, trailing data, dictionaries, a highly compressed input per decoder family stopped by the output budget, input, time and cancellation budgets, declared memory, names, preview, extraction and test outcomes, every writer at its lowest and highest level, and every level of a writer with three or fewer, and a dictionary that is not chosen, chosen wrong, damaged or right. `crates/core/src/archive/stream/decode/codecs/lz4/tests.rs` cuts LZ4 frames at every length and flips every bit of them, for each choice of checksums and of linked or independent blocks: the result is the same data or an error, and never other data that Test calls verified. `stream/tests.rs` also builds, from the fixtures, the damage an independent review found: an XZ file whose second stream has no check, an XZ index record that disagrees with its block, odd XZ padding, a file of 4,097 XZ streams, a wrong Zstandard content size, a Zstandard file cut in its first block header, an 80 KB gzip comment, another lzip version, and a creation canceled in each phase. `apps/arcforge-cli/tests/archive/streams.rs` and the desktop test `one_file_can_become_a_verified_stream_and_more_inputs_return_to_zip` cover the commands and the New Archive flow. `scripts/verify_stream_interop.py` runs in CI: the reference tools decode what ArcForge writes at each format's lowest, default and highest level, and at all three Zstandard levels, and ArcForge tests and extracts fresh output from the reference tools, including concatenations and frames compressed with a dictionary that `zstd --train` wrote, given with `--sidecar`. For headerless streams the job selects the reader explicitly. It checks empty, text and binary input from zlib in raw mode and from XZ Utils with an 8 MiB LZMA2 dictionary.
