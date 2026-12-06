# Decision: decoders take the memory the data needs

Status: decided and implemented, 2026-12-06; RAR 5 and 7 windows follow
the same rule since [#583](https://github.com/stokaro/arcforge/issues/583).
Rule: work the user starts has no fixed size or time limit, shows progress
and can be canceled ([#543](https://github.com/stokaro/arcforge/issues/543)).
Contracts: [size and work limits](../reference/limits.md#resource-constraints),
[single-file streams](../streams.md), [7z](../sevenz.md).

## What changed

Fixed numbers bounded the memory of a decoder in work the user started:

| Former limit | Where it applied |
| --- | --- |
| 256 MiB stream window or dictionary (`MAX_DECODER_MEMORY`) | XZ, LZMA, lzip and Zstandard, alone or under a TAR |
| 128 MiB 7z dictionary (`DICTIONARY_BYTES`) | Reading 7z blocks |
| 128 MiB decoded 7z header (`USER_HEADER_MEMORY_KIB`) | Opening a 7z, and the estimate for a new one |
| 4 GiB RAR 5 and 7 dictionary (`DICTIONARY_LIMIT`, #405; removed in #583) | Every read of a RAR file's data |

Valid files were refused: `xz --lzma2=dict=1536MiB`, `zstd --long=31`,
7-Zip's `-md=192m` and larger, 7z archives with more than about 500,000
entries, and RAR 7 archives with a dictionary over 4 GiB, even for a file
of a few bytes. The owner decided that no fixed number stays.

## The rule

A decoder takes what the data needs: the declared dictionary or window, or
the unpacked size where that is smaller and known, since a window never
holds more than the data decoded so far. The XZ index, the lzip trailer, the
`.lzma` header, a Zstandard frame's content size, the size a TAR's outer
stream records and the 7z block's unpacked size all give that size. The
need is checked before anything is allocated for it:

- Work the user starts (open, extract, test, hash, save, Load Preview)
  takes it while it fits in the physical memory available at the time, as
  the platform measures it (`available_memory` in `arcforge-platform-fs`:
  free, speculative, purgeable and file-backed pages from `sysctl` on
  macOS, `GlobalMemoryStatusEx` on Windows, `MemAvailable` and the cgroup
  v2 limit on Linux). Up to 256 MiB is taken
  without measuring, as background work takes it.
- A need past the memory available stops the work before it decodes or
  writes anything, with `ArchiveError::MemoryNeeded`, which names the
  amount needed and the amount available.
- The desktop then asks once, in the platform's alert: "Allow ArcForge to
  use 1.5 GiB of memory?", with Continue and Cancel. Opening an archive
  asks in its open-failure alert, with Open Anyway. Continue lets decoders
  take that much for the rest of the run (`memory::confirm`) and repeats
  the work; a later need of as much or less is not asked about again.
- The command line refuses with the same message and names the option:
  `--max-memory-bytes N` sets the most one decoder may take, whatever is
  available, and exists next to `--max-read-bytes` and
  `--time-limit-seconds` on every command that opens an archive. A smaller
  value is a bound the script chose. Midnight Commander's F2 extraction
  refuses in the same way, names the option of `arcforge-cli extract`, and
  takes `--max-memory-bytes` in its menu command too.
- Work that runs on its own (the automatic preview, the inspector's reads
  on selection, sidebar scans) keeps a 256 MiB bound, and a 2 MiB bound for
  a 7z header, and says why it stopped; Load Preview or an open goes past
  it.
- A RAR 5 or 7 window past 4 GiB waits for the user even when the memory
  is there, as RAR 7 reads a dictionary over 4 GiB only when `-md` or
  `-mdx` allows it, "to prevent the unexpected large memory allocation"
  (RAR 7.23's `rar.txt`). The desktop asks in the same alert, which then
  says "Like RAR, ArcForge takes more than 4 GiB for a dictionary only when
  you allow it"; the command line says the need is "more than the 4 GiB
  taken without asking" and names `--max-memory-bytes`, which plays the
  part of `-mdx` (`MemoryLimit::Unasked`). RAR asks by the declared
  dictionary, because UnRAR allocates all of it; ArcForge asks by what the
  window can hold, because rars allocates only that. A dictionary past
  RAR 7's 64 GiB is refused for its entry as unsupported, as UnRAR reads
  such a file as an unknown version.

## Where the decoders allocate

- lzma-rust2 0.26 grows its LZ window with the output, in steps from
  64 KiB, up to the dictionary it was given; ArcForge gives it
  min(dictionary, unpacked size). Its XZ reader checks each block's
  dictionary against a memory limit before allocating; ArcForge sets that
  limit from the rule above, and lifts it when the size the index records
  keeps every window within it.
- ruzstd 0.9 reserves the whole window when a frame starts. A frame with a
  content size smaller than its window is decoded as a single-segment frame
  of that size, so the window is the content size; the frame's checksum is
  of the content and is unchanged. The decoder's window maximum is the
  frame's own window, up to Zstandard's 2^31 bytes for `--long=31`.
- The vendored sevenz-rust2 decodes the 7z header. ArcForge changed its
  `add_decoder` to give an LZMA or LZMA2 coder a dictionary no larger than
  its output, and `init_archive` to refuse a header whose declared decoded
  size is over the limit before decoding it; the
  [notices](../../THIRD_PARTY_NOTICES.md#7z-parser-source) record both.
  7z payload blocks are decoded by ArcForge's own reader, with the same
  window.
- rars (pinned `74f75a1e` on its `arcforge` branch) grows a RAR 5 or 7
  window with the output, up to the declared dictionary. A streamed file's
  ring starts empty and doubles as decoded bytes arrive, up to the
  dictionary plus a 64 KiB flush slack (`StreamingOutput::new` and
  `make_room` in `crates/rars/src/codec/rar50.rs`). A file of up to 16 MiB
  (`BUFFERED_DECODE_LIMIT` in `crates/rars/src/rar50/extract.rs`) is
  decoded whole, and its window is kept from that output
  (`remember_history`). The decoder refuses output past the file's
  declared size, so a window never holds more than the data the headers
  declare. A solid stream keeps its window from file to file; a file
  without the solid bit starts over in the same allocation. rars has no
  largest dictionary of its own; ArcForge gives it RAR 7's 64 GiB
  (`DICTIONARY_MAX`) and checks the need itself. That need is the smaller
  of the dictionary and the unpacked sizes the window can reach: the file,
  or every compressed file of its solid stream up to it; in a solid
  archive, which a read decodes from its start, the largest such need up
  to the file (`window_needs` in `crates/core/src/archive/rar/mod.rs`).
  Stored files never pass through the window. Extraction, test, hash and
  preview check the need of each file before rars decodes it, and a save
  checks the files it keeps before it writes anything. Recovery repairs
  and rebuilds without decoding file data, and an archive comment is
  decoded under its 128 MiB output bound, so neither has a window to
  check.
- UnRAR 7.3.2, for comparison, allocates the declared dictionary at once,
  at least 256 KiB, whatever the file's size (`Unpack::Init`, `unpack.cpp`
  lines 78 to 156, called from `extract.cpp` line 1011). It refuses a
  dictionary over its 4 GiB `WinSizeLimit` (`options.cpp` line 8) unless
  `-md` or `-mdx` raises it or the user agrees (`CmdExtract::CheckWinLimit`,
  `extract.cpp` lines 1907 to 1915). A dictionary over 64 GiB
  (`UNPACK_MAX_DICT`, `rardefs.hpp` line 40) makes the file an unknown
  version (`arcread.cpp` lines 892 to 906). RAR 7 fits the dictionary it
  writes to the data, so archives it writes rarely declare much more than
  they hold. The RAR 7 sample `tests/fixtures/rar-v70-dictionary.hex`
  does: RAR chose a 4480 MiB dictionary for a 4400 MiB file that was then
  deleted, and left two text files of about 30 KB with it. UnRAR refuses
  it unless `-md` allows 4480 MiB; ArcForge reads each file with a window
  of its size.

## Options considered

1. Raise the numbers. Rejected: any fixed number refuses some valid file,
   and a large one lets a crafted header allocate it unasked.
2. Allocate what the header declares, unchecked. Rejected: a few header
   bytes could make the computer page or the process be killed, with no
   word to the user.
3. Allocate by need and check against available memory, asking past it.
   Chosen: valid files of any window decode, small payloads with huge
   declared windows take little memory, and the user decides when a large
   need is real.

## Trade-offs and limits

- Available memory is a snapshot: other programs can take memory after
  the check. The check prevents the common case, a need far past what the
  computer has; it is not a reservation.
- A platform that does not report available memory (none of the supported
  three) is treated as having enough.
- Zstandard frames without a content size, such as `zstd --long=31` from a
  pipe, need the whole declared window.
- A RAR window is counted from the sizes the headers declare. A header
  that declares more than its file holds asks for more than the read
  takes; one that declares less fails the read when the output passes it,
  since rars refuses output past the declared size.
- A desktop action that does not go through the extraction, test, hash,
  save, Load Preview or open paths, such as Open With on one file, reports
  the amount in its error and does not ask; the user can extract the file
  instead.
