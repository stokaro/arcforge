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

A decoder takes what the data needs: its window, the declared dictionary
or window, or the unpacked size where that is smaller and known, since a
window never holds more than the data decoded so far, and the tables and
state the library keeps beside it. The XZ index, the lzip trailer, the
`.lzma` header, a Zstandard frame's content size, the size a TAR's outer
stream records and the 7z block's unpacked size all give that size. The
amount named is what the library takes at its peak, as
[below](#where-the-decoders-allocate) records for each one. The need is
checked before anything is allocated for it:

- Work the user starts (open, extract, test, hash, save, Load Preview)
  takes it while it fits in the physical memory available at the time, as
  the platform measures it (`available_memory` in `arcforge-platform-fs`).
  On macOS that is free, purgeable and file-backed pages from `sysctl`,
  which do not overlap; speculative pages are file data read ahead and
  already among the file-backed ones. On Windows it is `ullAvailPhys` from
  `GlobalMemoryStatusEx`. On Linux it is `MemAvailable`, lowered to the
  least room of the process's cgroup v2 group and every group above it,
  and of a cgroup v1 memory group: the limit less the usage, with inactive
  file pages counted as room, since the kernel drops them first. Up to
  256 MiB is taken without measuring, as background work takes it.
- When the memory available cannot be measured, it is not taken as
  plenty: a need over 256 MiB stops with `MemoryLimit::Unmeasured`, and
  the desktop asks and the command line names the option, as for a need
  past the memory available.
- Before an extraction or a test creates anything, the need of every part
  of a stream is read from its headers: every lzip member, every XZ
  stream and block, every Zstandard frame, also under a TAR. The walk is
  done once for a document, reads only headers, indexes and trailers, one
  for each Zstandard block, and runs under the work's read budget,
  deadline and Cancel. A 7z selection checks the largest need of its
  blocks once.
- A need past the memory available stops the work before it writes
  anything, with `ArchiveError::MemoryNeeded`, which names the amount
  needed and the amount available.
- The desktop then asks, in the platform's alert: "Allow ArcForge to use
  1.5 GiB of memory?", with Continue and Cancel. Opening an archive asks
  in its open-failure alert, with Open Anyway, which opens it again with
  the password it was given. Continue lets the decoders of that document
  take that much (`DecoderMemory::Agreed`) and repeats the work; a later
  need of as much or less in the same document is not asked about
  again. Its edits, Revert and the filename review keep the agreement;
  the next file opened starts without it.
- Continue resumes the same extraction with the chosen destination,
  selection, metadata policy and conflict choices. Permission to use
  more memory during a metadata check resumes the check. Writing still
  needs the separate confirmation. Cancel leaves the destination alone.
  If the operating system cannot present the question, Activity reports
  the failure. The [native replay](../native-captures.md) checks both
  answers against the bytes in the destination. The [desktop and CLI results](../../screenshots/workspace-acceptance/replays.md)
  record the same stream on five packaged targets (#921).
- A drag out of the window takes the memory agreed for the document too
  ([#1065](https://github.com/stokaro/arcforge/issues/1065)). The system
  holds the pointer during a drag, so no alert can ask then. An item that
  needs more is not copied, and the desktop asks after the drag, with
  Allow and Cancel. Allow only keeps the agreement, and the user drags the
  item again. One drag asks once. Where the desktop cannot ask, the
  message names the item and Extract, which asks for the same memory.
- Where a part's need could not be read before the work, as in a stream
  whose structure the walk cannot follow, that part is checked when it
  starts. If the work has written something by then, the desktop does
  not ask: the alert says nothing has been written. It reports the
  refusal with the amount and keeps what it wrote, as any failed
  extraction does.
- The command line refuses with the same message and names the option:
  `--max-memory-bytes N` sets the most one decoder may take, whatever is
  available, and exists next to `--max-read-bytes` and
  `--time-limit-seconds` on every command that opens an archive. A smaller
  value is a bound the script chose. Midnight Commander's F2 extraction
  refuses in the same way, names the option of `afc extract`, and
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
- A message that names a need and a bound that round to the same amount
  adds their bytes: a 4224 MiB RAR 7 window over 4,109 MiB of data needs
  "4 GiB (4,308,598,784 bytes)", more than "4 GiB (4,294,967,296 bytes)".

## Where the decoders allocate

- lzma-rust2 0.26 grows its LZ window with the output, to twice its
  length and at least 64 KiB, up to the window it was given, and keeps
  the literal probabilities, 0x300 two-byte counters for each of the
  2^(lc + lp) literal states, and about 40 KiB of other state. ArcForge
  gives an lzip, `.lzma` or 7z decoder a window of min(dictionary,
  unpacked size) and names that window with the tables and state. For
  standalone streams and compressed TARs, the lzip walk takes that
  minimum per member and the XZ walk takes it per block, rounding XZ
  windows up to whole KiB. Only one member or block decodes at a time.
  The largest of those windows caps the actual decoder, and each member
  or block retains its own smaller declared dictionary. The XZ backend
  still verifies checks and index records against the decoded data. A
  reader without a complete walk keeps the conservative declared-window
  check and can still use a known whole-output bound.
- ruzstd 0.9 keeps the window in a ring buffer that its first reset
  reserves at a power of two, with 256 KiB of slack for windows past that:
  up to about twice the window. Decoding a block, 128 KiB, and a 64 KiB
  chunk of output can pass that capacity once, and ruzstd then allocates
  the larger buffer before it frees the old one. Its tables and scratch
  buffers take under 2 MiB. Each frame gets a new decoder, so a buffer
  grown for one frame is not copied again for the next. A frame with a
  content size smaller than its window is decoded as a single-segment
  frame of that size, so the window is the content size; the frame's
  checksum is of the content and is unchanged. The decoder's window
  maximum is the frame's own window, up to Zstandard's 2^31 bytes for
  `--long=31`. ArcForge names the reserved buffer, the growth where it can
  happen, and 2 MiB.
- ArcForge's own reader decodes 7z payload blocks and, since #958, packed
  7z headers, with the same window, tables and state. A header whose decoded
  size and decoder together are over the limit is refused before it is
  decoded, and the refusal names that sum. The parser of sevenz-rust2 then
  makes a copy of the plain header and its records from that. It reserves
  the copy before it reads the first of ArcForge's 1 MiB pieces, so the
  header is in memory twice for a moment. An open the user started counts
  that, and the parser's copy and records must fit in the memory available.
  Work with a metadata budget counts the header and its decoder, and gives
  the parser three times the header and 1 KiB for each allowed entry
  besides. So a header fits in the budget or not whatever the parser makes
  of it, and an automatic preview knows beforehand.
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
  Stored files never pass through the window. Past 4 GiB each later file
  of a solid stream needs more than the one before, so a refusal names
  what the whole work reads needs, and agreeing to it once lets the work
  finish: an extraction checks the most that any file it announces needs,
  once, before it creates anything (the held read before a review and
  the AppleDouble index's reads included); a test or hash checks, before
  each file, the most that it and the files the test reads after it need
  (`EntryStream::will_read`); a preview, or a read of one file nothing
  announced, such as the export Open With makes, checks that file's need
  alone. A save checks the files it keeps before it writes anything. Recovery repairs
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

A test allocator counted what each library held while it decoded, with a
`realloc` counted as the change in size. Before this accounting a
Zstandard frame with a 33 MiB window named 33 MiB and held 97 MiB; it now
names 66.3 MiB and holds 64.4 MiB. XZ and lzip with an 8 MiB dictionary
for 3 MiB of data hold 4.1 MiB and 3.2 MiB: what they name, and up to
152 KiB more for the input and output buffers of the decode around them.
The allocator needs unsafe code, which the workspace forbids, so it is
not part of the test suite.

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
- A platform or system that does not report available memory, such as
  Linux without `/proc`, takes up to 256 MiB without asking and asks
  past it. The measurement of a control group covers the hierarchies
  mounted at `/sys/fs/cgroup`; one mounted elsewhere leaves
  `MemAvailable` alone.
- The 7z parser uses the lower of the decoder limit and the applicable
  metadata limit. The bundled writer's headers go through the same check
  when read.
- Zstandard frames without a content size, such as `zstd --long=31` from a
  pipe, need the whole declared window, and ruzstd's buffer for it.
- The walk before an extraction reads one header for each Zstandard
  block, about one for each 128 KiB of output, before the work starts.
- A RAR window is counted from the sizes the headers declare. A header
  that declares more than its file holds asks for more than the read
  takes; one that declares less fails the read when the output passes it,
  since rars refuses output past the declared size.
- A desktop action that does not go through the extraction, test, hash,
  save, Load Preview or open paths, such as Open With on one file, reports
  the amount in its error and does not ask; the user can extract the file
  instead.
