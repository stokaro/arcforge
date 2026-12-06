# Decision: decoders take the memory the data needs

Status: decided and implemented, 2026-12-06. Rule: work the user starts has
no fixed size or time limit, shows progress and can be canceled
([#543](https://github.com/stokaro/arcforge/issues/543)). Contracts:
[size and work limits](../reference/limits.md#resource-constraints),
[single-file streams](../streams.md), [7z](../sevenz.md).

## What changed

Three fixed numbers bounded the memory of a decoder in work the user
started:

| Former limit | Where it applied |
| --- | --- |
| 256 MiB stream window or dictionary (`MAX_DECODER_MEMORY`) | XZ, LZMA, lzip and Zstandard, alone or under a TAR |
| 128 MiB 7z dictionary (`DICTIONARY_BYTES`) | Reading 7z blocks |
| 128 MiB decoded 7z header (`USER_HEADER_MEMORY_KIB`) | Opening a 7z, and the estimate for a new one |

Valid files were refused: `xz --lzma2=dict=1536MiB`, `zstd --long=31`,
7-Zip's `-md=192m` and larger, and 7z archives with more than about 500,000
entries. The owner decided that no fixed number stays.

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
- A desktop action that does not go through the extraction, test, hash,
  save, Load Preview or open paths, such as Open With on one file, reports
  the amount in its error and does not ask; the user can extract the file
  instead.
