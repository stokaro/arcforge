# Decision: progress and Cancel while an archive opens

Status: proposed, 2026-12-06. Issue: #544. Builds on #454 and #458 (done).
Related: #46 (job states and scheduling), #66 (large-input measurements),
#545 (preview preparation), #543 (size limits, not changed here).
Contracts: [document generations and background results](../architecture.md#document-generations-and-background-results),
[TAR opening](../tar.md).

## Recommendation

1. Adopt the **progress contract** below for every open, in core, desktop and
   CLI: named stages, one unit per counter, a total only where it is known,
   and three terminal states that say what happened. The existing
   `OpenProgress` and its 100 ms sink stay; the contract adds what is
   missing rather than replacing them.
2. **Any wait on another thread checks Cancel.** A reader that waits for a
   decoder or producer thread waits in short steps (20 ms) and checks the
   cancellation token and the deadline between them; the thread it leaves
   behind ends at its own next check and is not joined. Short of a helper
   process, this is the only remedy that bounds a canceled open whose
   source read is blocked in the operating system; cooperative chunked
   work alone does not.
3. **Report inside long units of work**, not only between records: a skip,
   copy or decode of one large item reports in steps of at most 1 MiB, so
   the user sees the source advance.
4. **A canceled desktop open must not hold up the next one.** Run each open
   on a thread of its own and abandon a canceled one, as its ticket already
   makes its result stale; say "Stopping…" honestly only when the work
   that is still unwinding blocks something the user asked for.
5. This change implements items 2 and 3 for the compressed TAR listing, the
   confirmed worst gap. The other gaps are filed as follow-up issues, in the
   order of the [implementation sequence](#implementation-sequence).

Measured at the prototype on macOS, debug builds (details and release runs
on both platforms under [Measurements](#measurements)): a 64 MiB
compressed member read at 16 MB/s showed its first report after 6232 ms
and now after 112 ms; Cancel while the decoder's read was blocked returned
when that read did (2005 ms) and now returns in 24 ms.

## What exists

Verified at main f5a38a7; the source references are to it. The base of
this change, 16c0170a, has the same code apart from one line of
`support/records.rs`.

- `OpenProgress` (`crates/core/src/archive/open_progress.rs`) has the phases
  Reading, Checking, Verifying, Listing and Copying, with `entries`,
  `total_entries`, `bytes` and `total_bytes`. `OpenProgressSink` passes a
  phase change at once and other reports at most every 100 ms; `finish`
  always passes.
- `CancellationToken` (`crates/core/src/archive/mod.rs:654`) is an atomic
  flag with child tokens and a shared flag for libraries. Nothing wakes a
  blocked wait: a waiter must look.
- The desktop ran every archive job on **one** worker thread until #562
  (`crates/ui-egui/src/jobs.rs:1456-1504`). Stop on an open clears the
  current ticket and shows "Operation canceled" at once
  (`crates/ui-egui/src/lib.rs:3812-3908`); a reply or progress report with an
  old ticket is ignored (`lib.rs:5082`). The next request waits in the
  channel until the canceled job returns (`jobs.rs:1506-1533`). After the
  provider returns, the worker reports `Preparing` as it indexes entries
  for the list. When indexing is complete, the status reads **Finalizing
  the list…** while the worker builds the remaining view and sorts it.
  Only the completed document can replace the current one.
- The CLI shows an open's progress on stderr when it is a terminal, after a
  quiet 300 ms (`apps/arcforge-cli/src/open_progress.rs:11`). Ctrl+C or
  SIGTERM sets the shared flag, and the command waits for the open to
  return; a second signal, or 2 s after SIGHUP, makes the handler remove
  private copies and end the process with 130, 143 or 129
  (`apps/arcforge-cli/src/interrupt.rs`). A blocked call in the CLI is
  therefore bounded by a second Ctrl+C (#57).

## Coverage by provider and stage

Paths are under `crates/core/src/archive/` unless they name a crate.

Every open starts with `cancel.check` (`registry.rs:902`) and a budget
check (`source/nested.rs:175`), opens and stats the file
(`source/nested.rs:180`, `source.rs:324-357`) and runs detection
(`source/detect.rs:206-315`). Detection checks cancellation per read of at
most 64 KiB and reads the first 512 bytes, 512 decoded bytes of a
compressed stream and the last 64 KiB. For a RAR after a program it scans
up to 8 MiB and tries up to 32 candidate parses (`rar/mod.rs:303-333,449-495`),
and the open repeats that search. At this commit the scan read 1 MiB
steps and reported nothing; since #563 it reads 64 KiB steps and, when it
reads more than 1 MiB, reports Detecting with the bytes scanned of the
bytes it will scan. At first the open searched again and reported a second
Detecting run that started over from 0; since the review of #563 the open
starts where detection found the archive, so the search runs and reports
once. An archive whose headers are encrypted is still searched again, since
detection without the password cannot say where it starts.

| Provider | Header or directory reads | Decode or scan to list | Verification | List in core |
| --- | --- | --- | --- | --- |
| ZIP, ZIP64 | Reading: directory window copy in bytes of its size, every 1 MiB, Cancel per 64 KiB (`provider.rs:634-640`, `provider/io.rs:351-396`); then each central record, entries of the recorded count (`provider.rs:674-681`). Silent: preflight, a hash of the copy, the `zip` crate's `try_new` (`645-655`). **Since #563** the copy is hashed as it is made, so that pass is gone | None | Checking: one local header per entry (`716-729`). **Silent**: identity check and a re-hash of the whole directory from the file (`737-740`). **Since #563** the re-hash reports Verifying with the bytes hashed of the directory's size, then Verifying per entry (`743-750`) | Listing per entry (`1198-1204`); collision warnings report nothing (`1392-1441`). **Since #565** repeated names are found in the same pass, under the same count |
| TAR, raw | Reading: file offset of file length (`tar/mod.rs:357-365`); members are passed with a seek. At 16c0170a the last report fell back to the header bytes read (`tar/mod.rs:398,482`). **Fixed here**. Moving the member index to its file at 64 MiB was a silent stretch; **since #563** the members held stay in memory and later ones go to the file | None | None | Listing (`tar/entries.rs:237,389`), then a silent pass that read every member back for the metadata revision. **Since #563** the revision is computed in the listing pass |
| TAR, compressed | Reading: compressed bytes of file length. At 16c0170a a member was passed whole before a report, and reports needed 4 MiB of source (`tar/parse.rs:1592,1656`); the reader waited on `recv()` (`tar/input.rs:394`). **Fixed here** | The whole stream is decoded on a thread; the decoder's own progress callback is a no-op (`tar/input.rs:336`), the listing reports the compressed position instead. **Since #564** it reports the TAR position as decoded bytes too, with no total | The stream's own check at the end | Listing, as raw |
| 7z | Reading: header bytes read, with **no total** although the header size is known (`sevenz.rs:294-299,370`). **Since #563** the total is the start header and the header it names, plus the packed bytes an encoded header names once it is read | An encoded header (up to 128 MiB) is decoded in `sevenz-rust2`; reads report and check Cancel, the in-memory parse after it has neither (in `sevenz-rust2`). **Since #958** ArcForge decodes it itself, and the parse gets the plain header. Solid blocks are not read | Stamp and handle recheck (`sevenz.rs:225`) | Cancel per entry, report every 1,024 (`sevenz.rs:205-223`); `layout()` has no Cancel check |
| RAR, single or solid | rars reads headers and seeks over data, solid or not; Reading is the archive offset of the file length (`rar/mod.rs:1721-1757`) | Encrypted headers are parsed twice (`377-381`); the first parse has no password and derives nothing | With a password, RAR 5 key derivation ran with no progress and no Cancel (`rar/mod.rs:735,2317-2320`). **Fixed in #566**: it reports the Password phase with its iterations as steps and stops within 4096 iterations of Cancel, and every parse of one open shares one key cache, so a header-encrypted set derives its key once and a password checked at open is not derived again to read. Since the review of #566 the checks of the headers that listings, inventories and filename reviews make parse through that cache as well, under their own Cancel, and a refused password's key is not kept in it | Cancel and a report every 1,024 entries (`1431-1438`) |
| RAR volume set | Volume 1 as above; **`volumes::open_set` takes no sink** and parses every later volume and the selected one again (`rar/mod.rs:585-595`, `rar/volumes.rs:200-209,546-837`). **Since #563** each parse reports Reading with the volume's number, the count of volumes named in order beside the first one, and the volume's bytes. Since the review of #563 the set keeps the open's parse of the selected volume rather than parse it again from its start, and counts the volumes named beside the first one, which lists their folder, only for an open that reports | – | Per-volume checks, silent | Cancel per volume (`volumes.rs:663`) |
| Split ZIP | **`rewrite_directory` reads every central record and local header across parts with no report** (`source/split_zip.rs:1132-1313`), then the ZIP provider repeats its phases with progress. **Since #563** the pre-pass reports the directory's bytes, in a phase of its own (Joining) since #565 | – | As ZIP | As ZIP |
| Numbered pieces (`.001`) and other joined bytes | Copying: bytes written of the known length, Cancel per 64 KiB (`source.rs:813,845-849,955`) | The provider opens the copy | A named part may be opened alone first, with detection again (`source/nested.rs:316-368`) | As the provider |
| Single-file stream | **No open progress**: the provider keeps the default `open_with_progress` (`registry.rs:310-320`) | Only the facts are read, not the whole stream (`stream/provider.rs:150-180`) | – | One entry |
| Nested (CLI `--inner`; the desktop does not open nested archives yet) | Copying: bytes of the declared size (`source/nested.rs:1045-1053`) | **The stream's progress is dropped** (`&mut \|_\| {}` at `nested.rs:1053`), so decoding the members before the entry in a solid block shows 0 bytes; the RAR producer is joined on drop (`rar/stream.rs:286`). **Since #564** the copy reports the stream's progress: the bytes written, and apart from them the bytes decoded to reach the entry in a solid 7z or RAR or a compressed TAR, counted as they are decoded. A RAR producer is canceled and never joined. The members before an entry of a solid RAR volume set are counted the same way | Detection and a full open of the copy | As the provider |
| Scan for Entries | Reading: entry offset of the file length and entries found, per entry (`recovery.rs:272-276`) | Inside one streamed entry the data-descriptor search reports nothing (`542-640`). **Since #563** every read reports the furthest offset reached | – | No report and no `finish` (`719-735`). **Since #563** Listing per entry, and a final report of Reading and of Listing |
| Desktop, after the snapshot | Preparing reports entries indexed against the snapshot count. In an empty workspace, a large open also shows the indexed names in archive order as a scrollable partial list. Folder totals, the selected view and sort run under Finalizing. A remembered filename policy may reinterpret the names before indexing | | | |

Once names are verified and the remembered policy is applied, the worker can
show the indexed prefix of a large archive. Each progress report carries the
current count and a weak reference to the same snapshot. Coalescing reports
can skip counts while retaining all rows through the newest count. The window
labels this view **Entries indexed so far**. It supports scrolling during
preparation by pointer or keyboard. Archive-entry commands become available
when the completed workspace arrives. Stop removes the partial list and
invalidates its ticket.
Revert and nested opens keep the current document on screen during preparation.

Calls that cancellation cannot interrupt, on every platform: file opens and
stats (`source/nested.rs:180,206`, `sevenz.rs:225`, ZIP's identity check
three times, `provider.rs:1539-1546`); reads (`provider/io.rs:475`,
`rar/mod.rs:1723`, `source.rs:1033`, `source/parts.rs:568`,
`source/split_zip.rs:404`, `stream/provider.rs:151`, `recovery.rs:697`);
free-space queries (`source.rs:673-693`); library work without a hook
(`sevenz-rust2`'s header parse, the `zip` crate's `try_new`; rars key
derivation until #566); and the join in `rar/stream.rs:286`, until #564. On a local disk each of
these is short. On an unresponsive network share any of them can block for
as long as the share does.

## Measurements

Reproduce with the ignored tests, in a release build:

```text
cargo test -p arcforge-core --release --lib open_progress_measure -- --ignored --nocapture --test-threads=1
cargo test -p arcforge-core --release --lib tar::tests::progress::measure -- --ignored --nocapture --test-threads=1
cargo test -p arcforge-ui-egui --release --lib measure_desktop_open -- --ignored --nocapture --test-threads=1
```

The fixtures are generated in the system's temporary folder and removed:
ZIP and split ZIP written record by record, TAR written block by block,
7z and RAR written by ArcForge from a generated folder. The slow and
stalled sources are `Read` wrappers around the compressed bytes, fed to the
TAR decoder thread (`tar/tests/progress.rs`): a throttled one that sleeps
before each read and one that blocks in `read` until the test releases it.
No other provider takes a reader, so for them only local-disk timings were
measured.

Platforms: macOS 27.2.1 on an Apple M3 Pro (11 cores, load average 24 to
40 from other work during the runs) and Linux (Debian bookworm container,
`rust:1.100-bookworm`, aarch64, 18 CPUs). Commit: 331e456f on this branch,
on top of 16c0170a; the "before" column ran the same tests with the two
fixes taken out (the generic reader kept, so the tests compile). Every
scenario ran once per platform; treat differences of a few milliseconds
as noise. Times are wall-clock; "longest gap" is the longest time without a
report reaching the sink, counting from the start and up to the return.

### Compressed TAR with a slow or stalled source

The "before" and first "after" columns ran in debug builds on macOS, one
after the other; these scenarios wait on the reader's sleeps, not the CPU.
The release rows are from the final runs on both platforms.

| Scenario | Before: first report / longest gap | After, debug, macOS | After, release, macOS | After, release, Linux | Total |
| --- | --- | --- | --- | --- | --- |
| One 64 MiB member, source at 16 MB/s | 6232 / 6232 ms | 112 / 197 ms | 107 / 202 ms | 107 / 192 ms | 5.8 to 6.2 s |
| 100,000 small members, 1,192 KiB compressed, source at 800 KB/s | 2752 / 2752 ms | 40 / 123 ms | 30 / 119 ms | 28 / 129 ms | 2.1 to 2.8 s |

| Cancel scenario | Before | After, debug, macOS | After, release, macOS | After, release, Linux |
| --- | --- | --- | --- | --- |
| Decoder blocked in a read that returns 2 s after Cancel | 2005 ms, when the read returned | 24 ms | 30 ms | 30 ms |
| Decoder ended and closed the source, after the read returned | – | 0.5 ms | 0.1 ms | 0.1 ms |

### Local opens by provider

Release builds; macOS / Linux. "Gap" is the longest time without a report
and the report that ended it. The two cancel columns give how soon an open
canceled at 50% and at 95% of the first open's time returned; "done" means
the open had already returned when the cancel came, so it completed.

| Scenario | Phases | Reports | First report | Longest gap | Total | Cancel at 50% | Cancel at 95% |
| --- | --- | --- | --- | --- | --- | --- | --- |
| ZIP64, 200,000 entries, 300-byte comments | Reading, Checking, Verifying, Listing | 25 / 20 | 18 / 3.1 ms | 274 / 216 ms, before Verifying | 2802 / 1913 ms | 12 / 37 ms | done / 93 ms |
| Split ZIP, 65,000 entries in 8 parts | Reading, Checking, Verifying, Listing | 5 / 5 | 111 / 44 ms | 111 ms before Reading / 53 ms before Listing | 410 / 215 ms | 2.8 / 2.0 ms | done / 7.8 ms |
| ZIP64 of 200,000 entries cut into 4 numbered pieces (78 MiB) | Copying, then as ZIP64 | 23 / 16 | 40 / 12 ms | 229 ms before Verifying / 151 ms before Listing | 2434 / 1415 ms | 31 / 30 ms | 44 ms / done |
| TAR, 200,000 small members | Reading, Listing | 15 / 9 | 0.3 / 0.1 ms | 351 / 265 ms, before the end | 1662 / 998 ms | 28 / 42 ms | 20 / 19 ms |
| tar.gz, 200,000 small members | Reading, Listing | 15 / 9 | 1.0 / 0.3 ms | 381 / 267 ms, before the end | 1739 / 931 ms | 28 / 39 ms | 17 / 20 ms |
| tar.gz, one 512 MiB member | Reading, Listing | 17 / 14 | 5.4 / 3.0 ms | 103 / 102 ms (the sink's pace) | 1371 / 1011 ms | 0.1 / 0.1 ms | 0.2 / 0.0 ms |
| tar.gz of 256 MiB in a stored ZIP, opened as an archive | Copying, Reading, Listing | 15 / 9 | 14 / 6.3 ms | 117 / 100 ms | 1142 / 552 ms | 11 / 3.5 ms | done / 3.5 ms |
| 7z LZMA2, 20,000 files | Reading, Listing | 3 / 3 | 0.3 / 0.0 ms | 20 / 11 ms, before Listing | 36 / 21 ms | 2.8 / 0.9 ms | done |
| RAR 5 solid, 20,000 files | Reading, Listing | 3 / 3 | 0.1 / 0.0 ms | 21 ms before the end / 8.7 ms | 53 / 23 ms | 22 / 7.2 ms | done |
| RAR 5 volume set, 80 volumes of 1 MiB, 20,000 stored files | Reading, Listing | 3 / 3 | 0.1 / 0.0 ms | 26 / 12 ms, before Listing | 46 / 25 ms | 2.4 / 0.7 ms | done |
| gzip stream of 512 MiB | none | 0 | none | the whole open | 0.3 / 0.2 ms | done | 0.0 ms / done |
| RAR 5 with a password, key derivation of 2^22 iterations (#566, macOS) | Reading, Listing, Password | 7 | 0.7 ms | 100 ms, before Password (the sink's pace) | 282 ms | 0.2 ms | 0.1 ms |

### Local opens after #563

The same scenarios after #563, release builds, macOS / Linux, once each:
macOS at 165f4403 with a load average of 5 to 10 from other work, Linux
at 3d4272f7 (165f4403 merged with feat/rar-wave8 at 35cb8341) in the
container described above, with no other job running in it. The
"before" column repeats the longest gap of the table above. The silent
stretches are gone: no stretch without a report is longer than 112 ms in
any scenario on either platform, the sink's 100 ms pace and the time to
the next report.

| Scenario | Phases | Reports | First report | Longest gap | Longest gap before | Total | Cancel at 50% | Cancel at 95% |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ZIP64, 200,000 entries, 300-byte comments | Reading, Checking, Verifying, Listing | 20 / 16 | 28 / 4.6 ms | 105 / 112 ms | 274 / 216 ms | 1851 / 1371 ms | 9.6 / 25 ms | 25 / 97 ms |
| Split ZIP, 65,000 entries in 8 parts | Reading, Checking, Verifying, Listing | 7 / 7 | 20 / 16 ms | 69 / 45 ms | 111 / 53 ms | 329 / 221 ms | 2.5 / 1.7 ms | done |
| ZIP64 of 200,000 entries cut into 4 numbered pieces (78 MiB) | Copying, then as ZIP64 | 21 / 18 | 35 / 2.8 ms | 100 / 112 ms | 229 / 151 ms | 1927 / 1387 ms | 13 / 30 ms | 38 ms / done |
| TAR, 200,000 small members | Reading, Listing | 10 / 8 | 0.2 / 0.1 ms | 103 / 102 ms | 351 / 265 ms | 729 / 626 ms | 9.7 / 34 ms | 30 / 50 ms |
| tar.gz, 200,000 small members | Reading, Listing | 9 / 8 | 0.2 / 0.2 ms | 103 / 101 ms | 381 / 267 ms | 606 / 607 ms | 13 / 41 ms | 26 ms / done 16 ms after |
| tar.gz, one 512 MiB member | Reading, Listing | 16 / 14 | 3.8 / 2.9 ms | 102 / 102 ms | 103 / 102 ms | 1252 / 1074 ms | 0.1 / 0.0 ms | 0.1 / 0.1 ms |
| tar.gz of 256 MiB in a stored ZIP, opened as an archive | Copying, Reading, Listing | 12 / 10 | 26 / 1.9 ms | 102 / 102 ms | 117 / 100 ms | 833 / 588 ms | 8.7 / 4.1 ms | done / 4.1 ms |
| 7z LZMA2, 20,000 files | Reading, Listing | 3 / 3 | 0.1 / 0.0 ms | 18 / 11 ms | 20 / 11 ms | 31 / 20 ms | 1.0 / 1.3 ms | done |
| RAR 5 solid, 20,000 files | Reading, Listing | 3 / 3 | 0.1 / 0.0 ms | 12 / 9.4 ms | 21 / 8.7 ms | 32 / 24 ms | 1.6 / 7.5 ms | done |
| RAR 5 volume set, 80 volumes of 1 MiB, 20,000 stored files | Reading, Listing | 3 / 3 | 0.1 / 0.0 ms | 19 / 12 ms | 26 / 12 ms | 38 / 27 ms | 1.3 / 2.0 ms | done |
| gzip stream of 512 MiB | none | 0 / 0 | none | the whole open | the whole open | 0.4 / 0.2 ms | done | done |
| RAR 5 with a password, key derivation of 2^22 iterations | Reading, Listing, Password | 7 / 7 | 0.4 / 0.0 ms | 100 / 100 ms | 100 ms (macOS, #566) | 278 / 205 ms | 0.1 / 0.2 ms | done / 0.2 ms |

The 112 ms gaps on Linux end the first Listing report of a ZIP: Verifying
reports every entry it checks, and the stretch after its last report and
before Listing is the sink's pace plus the work between the two phases.
"Done 16 ms after" means the open passed its last check before the
cancel came and completed.

The RAR volume set's three reports name no volume because its 80 volumes
are read in under 40 ms, inside the sink's pace; the regression tests
assert a report from each volume instead, with the sink's pace taken out.
They also assert the Detecting reports of a program scan, which no
scenario here includes.

### Desktop

`ArchiveWorkspace` driven headless, as the desktop's own tests drive it, on
a ZIP64 of 200,000 entries with 300-byte comments. Release builds; macOS /
Linux. "Statuses" counts the distinct status lines the window would show.
"Preparing" is the time from the first preparation status to the
document. The baseline and #563 runs showed a single preparation status
for that entire interval.

| Measure | macOS | Linux | macOS, after #563 | Linux, after #563 |
| --- | --- | --- | --- | --- |
| Status lines during the open | 24 | 17 | 23 | 18 |
| First progress status | 23 ms | 14 ms | 28 ms | 37 ms |
| Longest time without a new status | 241 ms, before "Verifying entry headers… 0 of 200000" | 219 ms, the same place | 112 ms, during "Reading archive metadata…" | 207 ms, preparing the list (#565) |
| Preparing the list, after the archive is read | 122 ms | 156 ms | 104 ms | 210 ms |
| Whole open | 2406 ms | 1505 ms | 2054 ms | 1676 ms |
| Stop while reading: Stop shown / next open done | 0 ms / 8 ms | 0 ms / 9 ms | 0 ms / 9 ms | 0 ms / 9 ms |
| Stop while checking: Stop shown / next open done | 0 ms / 14 ms | 0 ms / 33 ms | 0 ms / 15 ms | 0 ms / 34 ms |
| Stop while preparing the list: Stop shown / next open done | 0 ms / 48 ms | 0 ms / 96 ms | 0 ms / 53 ms | 0 ms / 84 ms |

"Stop shown" is immediate because Stop only clears the ticket; "next open
done" includes the wait for the canceled job on the one worker, as it was
before #562, then a whole open of a one-entry archive.

After #563 the archive's own stages showed a new status at least every
112 ms on both platforms. In that Linux run, the longest wait was in list
preparation, which still showed one status.

With #565 the list preparation counts its entries, the final steps are named,
and repeated names are found while the entries are listed rather than in a
pass after the last Listing report. `measure_desktop_open` now opens 1,000,000
entries too. Two runs each, release profile, macOS 27.2.1 ARM64 with a load
average under 1:

| Measure | 200,000 entries | 1,000,000 entries |
| --- | --- | --- |
| Status lines during the open | 23 | 45–47 |
| First progress status | 15–18 ms | 3 ms |
| Longest time without a new status | 102–105 ms, the pace of the reports | 175 ms, before the document |
| Preparing the list, after the archive is read | 90–93 ms | 485–497 ms |
| Whole open | 1,426–1,468 ms | 4,070–4,270 ms |

The separate pass over the names had left 373–376 ms without a new status at
1,000,000 entries. Stop during any stage leaves no partial list.

With #562 every open has its own thread, so the next open no longer waits
for the canceled one. The same measurement, twice on each system with the
release profile (macOS 27.2 ARM64, and Debian 12 x64 in a container), with
one case more: Stop while the open is held inside a read that does not
return.

| From Stop to the next document | macOS | Linux |
| --- | --- | --- |
| Stop while reading | 5–6 ms | 4 ms |
| Stop while checking | 6 ms | 4 ms |
| Stop while preparing the list | 5–6 ms | 4 ms |
| Stop while a read does not return | 6 ms | 4 ms |

### What the numbers say

- On a local disk every provider checks Cancel often enough: an open
  canceled half way returned within 42 ms in every scenario, and one
  canceled near its end within 93 ms (Linux, ZIP64, in the stretch after
  Listing). Cancellation latency is a problem only where a call blocks,
  which the slow and stalled readers show and local files cannot.
- The silent stretches on a local disk are bounded but visible at 200,000
  entries: 216 to 274 ms between Checking and Verifying in ZIP (the
  directory re-hash), 265 to 381 ms after the last TAR report, and 44 to
  111 ms before the first report of a split ZIP (the `rewrite_directory`
  pre-pass). The TAR tail is the metadata revision, a SHA-256 over every
  member's offset and header CRC read back from the member index: 229 to
  243 ms of it when timed in a scratch build. A slow source stretches each
  of these in proportion to the bytes it reads. After #563 every one of
  them reports ([Local opens after #563](#local-opens-after-563)): the
  longest stretch is 112 ms, and 175 ms at 1,000,000 entries since #565.
  The ZIP64 open takes 28 to 34% less time and
  the TAR opens 35 to 65% less: the hash of the directory copy and the
  revision pass are gone, and the TAR index no longer copies its first
  64 MiB to its file. The macOS runs before #563 had a higher load, so
  part of the macOS difference is the machine.
- A single-file stream's open reads only its facts (under 1 ms for 512
  MiB), so it needs no open progress. RAR (solid, and 80 volumes of about
  250 headers each) and 7z with 20,000 entries open in under 55 ms
  locally. Their silent stages matter on a slow share and for RAR key
  derivation, not on a local disk.
- The near-end cancels show the honest terminal states: an open that had
  returned before the cancel completed, and one that saw the token before
  its last check returned `Cancelled`, even 0.0 ms before it would have
  completed.

## The progress contract

### Stages

An open moves through these stages in order; a stage that has no work is
skipped. Where present, the phase names are those of `OpenPhase`. An open
that reads the selected file again, after only the status of a file it
read changed ([architecture](../architecture.md#sources-detection-and-nesting)),
goes through its stages again, and their counters start over.

| Stage | Phase | Work | Counters | Totals |
| --- | --- | --- | --- | --- |
| Opening | none (UI state) | Submit, open and stat the file and its parts | – | – |
| Detecting | `Detecting` (#563) | Signatures, end records, a program's scan | bytes scanned | the bytes the scan will read, when it reads more than 1 MiB |
| Copying | `Copying` | A private copy: joined pieces, an entry opened as an archive | bytes written; decoded bytes for a solid predecessor | the declared size |
| Joining | `Joining` (#565) | The directory of a split ZIP and each entry's own header, across its volumes; the joined file is then read from the start | bytes of the directory | the directory size |
| Reading | `Reading` | Headers or directory, and the decode a format needs to find them | source bytes read; entries found; decoded bytes where a decode is needed | file or directory size; the recorded entry count |
| Password | `Password` (#566) | Deriving the key of the password the archive was opened with, which reads nothing; between or after reads | iterations as steps | the iterations the archive declares |
| Checking | `Checking` | Each entry's own header against the directory | entries | the count |
| Verifying | `Verifying` | Reading the same directory and headers again | bytes re-read, then entries (#563) | the directory size, then the count |
| Listing | `Listing` | Names and the core listing; once more when the archive's filename encoding was remembered | entries | the count |
| Preparing | `Preparing` (desktop) | Index entries for the list, then finalize the view | entries indexed during the counted step, then steps of the final part | the snapshot count, then 4 steps |
| Ready | – | The reply of the current ticket replaces the document | – | – |

### Counters and units

- Each count belongs to one phase and starts again at the next.
- `bytes` counts **physical bytes read from the source** in Reading and
  Detecting (compressed bytes for a compressed stream), bytes **written**
  in Copying, and bytes **read again** in Verifying. A repeated read is
  never added to the first pass.
- Decoded bytes are a counter of their own (`decoded_bytes`, since #564),
  never mixed with compressed input: a TAR listing that decodes 2 GB from
  200 MB reports both. In Copying it counts what is decoded only to reach
  the entry, apart from the entry's bytes written. `total_decoded_bytes`
  is set only where the archive records it: a preview's offset of a TAR
  member or a 7z block's prefix.
- `total_entries` is set only when the archive records a count before the
  entries are read (ZIP end record, 7z header), and `total_bytes` only when
  the work has a known end: the file length for a forward read, the
  directory size, a declared entry size. A gzip stream's decoded size is
  unknown, so the decoded counter has no total.
- A provider reports at least after every 64 KiB of source, every 1,024
  records and every 1 MiB step inside one large item, so that the sink's
  100 ms throttle, not the provider, sets the pace. A silent stretch
  longer than 250 ms on a local disk is a defect, except an operating
  system call that blocks.

### What the interface shows

- The opening state at once, before any report: the desktop's "Opening
  archive…" under the title, the CLI's line after its quiet 300 ms.
- Stage, counters, and a percentage of the **current phase** only when its
  total is known. No overall percentage, since the phases' shares are not
  known in advance; never 100% before Ready. An estimate of the time left
  only for a byte counter with a known total after at least 2 s of steady
  throughput, and never for a decoded counter without a total.
- The desktop and the CLI take both from the core since #565
  (`OpenProgress::percent`, `OpenEstimate`), so they follow one rule:
  - Entries of a known number measure a phase before its bytes do. The
    bytes of a volume are of that volume, so a set has no percentage.
  - A copy that first decodes what comes before its entry has both to do.
    Its percentage is of the two together, and only where the archive
    records the size of both or the entry itself is being written.
  - "Steady" means that the last 2 s went between half and twice as fast as
    the phase so far. The estimate is the bytes left at the speed of those
    2 s. It changes at most once a second and is as coarse as it is
    uncertain: "a few seconds left", "about 35 seconds left", "about 2
    minutes left". It covers the current phase, not the ones after it.
- When no report has arrived for a while, the last counters stay with the
  activity indicator; that is an honest stall, not a frozen window.

### States and transitions

```mermaid
stateDiagram-v2
    [*] --> Running
    Running --> Completed: result delivered with the current ticket
    Running --> Failed: error delivered with the current ticket
    Running --> Cancelling: Cancel (token set, ticket retired)
    Cancelling --> Cancelled: the job returned or was abandoned
    Cancelling --> Cancelled: a late result arrives (discarded)
    Completed --> [*]
    Failed --> [*]
    Cancelled --> [*]
```

- **Requested**: the user pressed Stop or Ctrl+C. The token is set and the
  desktop retires the ticket in the same frame, so no later report or
  result of that job is applied. This is the acknowledgement the user sees.
- **Acknowledged by the work**: a check in the job saw the token and the
  job returned `Cancelled`. A result that was already complete is dropped
  by the ticket check; a read-only open has nothing to undo.
- **Stopped**: every thread the job started has ended and every handle and
  private file it held is released. For the compressed TAR reader this is
  later than the acknowledgement when the decoder is blocked in a read; until
  that read returns the decoder holds one read handle of the file, its own
  state (within the 256 MiB decoder memory cap) and one 64 KiB chunk; the
  chunks queued for the reader are freed when the reader drops.
- A terminal state never changes again. A late Cancel after Completed or
  Failed does nothing; a completion after Cancel is Cancelled.
- The desktop says "Operation canceled" when the ticket is retired. That
  is true for what the user sees, since nothing of the job will be
  applied. It becomes untrue when the next request has to wait for the
  unwinding job; then the status must say so ("Stopping the previous
  open…") until that job returns.

### Stale results and cleanup

Every progress report and reply carries its request ticket, and the
workspace applies only the current one (already implemented). A private
copy, a spilled member index or a session folder belongs to the job's
values and is removed when they drop, on the error path too (covered by
existing tests: `tar/tests/large.rs`, `source/tests.rs`). A thread left
behind must own nothing but its read handle and bounded buffers, and must
end by itself at its next read or check.

### Blocked calls on each platform

- **macOS and Linux**: `open`, `stat` and `read` on a local disk return in
  milliseconds. On an NFS hard mount or an SMB share that stops answering
  they can block for minutes, and on Linux in an uninterruptible state that
  no signal ends. Another thread cannot cancel such a call. Containment:
  do not wait for it. The job returns, the thread that made the call ends
  when the call does, and the user can open something else meanwhile.
- **Windows**: the same, with one more option: `CancelSynchronousIo` on the
  thread blocked in `ReadFile`, or overlapped reads canceled with
  `CancelIoEx`, end many network reads early. Whether a redirector honors
  them varies; adopt them only with a measurement on an SMB share.
- **Library calls without a hook** (the `sevenz-rust2` header parse, the
  `zip` crate's `try_new`) are bounded CPU work, not blocked I/O. They need
  a cancellation hook upstream or the same abandon-the-thread containment.
  rars key derivation got its hook on the ArcForge branch (#566): an
  observer that reports and can stop it every 4096 iterations.
- **The CLI** already ends the process 2 s after the first signal, which
  bounds every case at the cost of an abrupt exit; that stays.
- A **helper process** per open would make every case killable, but costs a
  process start, serialization of the listing and a second copy of the
  memory it holds. It is not justified by the measurements: the threads
  above bound the user's wait without it.

### Starting another open

Until #562 the single worker took the next open only when the canceled one
had returned (`jobs.rs:1506-1533`, measured under [Desktop](#desktop)). With
cooperative checks this was tens of milliseconds on a local disk, but it
was as long as a blocked call on a share. Since #562 each open runs on a
thread of its own (`ReadJobs` in `crates/ui-egui/src/jobs.rs`). At most two
canceled opens may still be ending when the next one starts; with a third,
the new open waits and the status line says "Stopping the previous open…"
until one ends. Save keeps its exclusive ticket; since #46, testing,
extraction, conversion and creation run as queued operations of their own
([queued operations](../architecture.md#queued-operations)).

The bound is two because each ending open can hold a decoder's memory and a
private copy, and because a user who stops three opens in a row on a share
that does not answer learns more from the status line than from a fourth
thread. Filename review and whole-entry previews stay on the document
worker. Paged previews use the separate limit below.

### Large-file preview preparation (#545)

A preview that has to decode an entry is the Copying and Reading stages
above for one entry: bytes decoded of the declared size, decoded bytes of
solid predecessors reported separately, the same 20 ms waits on producer
threads and the same Requested / Acknowledged / Stopped states, under its
own ticket. It can use `OpenProgress` and the sink as they are once the
decoded counter exists, without a queued-job rewrite: the preview window
holds one ticket and the workspace already applies only the current one.
Since #564 `preview_entry_payload_with_progress` reports Copying of the
entry's size, with the bytes decoded to reach it of their recorded total,
for a compressed TAR (in 1 MiB steps) and a solid 7z (every 64 KiB). A RAR
preview decodes in one rars call and has no byte counter. ArcForge's
preview surfaces show provider counters during a user-requested read,
with a spinner when no counters are available. Stop discards the pending
result and requests cooperative cancellation. Closing the separate
preview window does the same for a read it started. An Inspector read or
an existing automatic read can continue. On macOS, eligible images still
wait for a verified raster before the native Quick Look panel opens.
During that wait ArcForge can show the progress in the Inspector and in
its status line.
Paged previews, their image decoding and their Quick Look preparation use
up to two background readers per workspace. When a canceled read is still
ending, another preview can start without waiting for the document worker.
When both slots are occupied, only the latest request waits. An exclusive
operation on the document worker waits for the canceled preview readers and
discards their replies before it starts. Standalone compressed streams
open a fresh checked cursor per decode, so a held read no longer holds the
stream provider's input lock. Other providers may still serialize reads.
[Stream source checks](../streams.md#reading-and-its-results).

The [scratch-file experiment](large-preview-acquisition.md) measures the
first preview page, predecessor work, repeat seeks, cancellation, and cleanup.

## Remedies compared

| Remedy | Bounds the silent gap | Bounds Cancel during a blocked read | Cost | Use |
| --- | --- | --- | --- | --- |
| Cooperative checks and reports between records | Only between records | No | Lowest | Everywhere, as today |
| Chunked steps inside one item (skip, copy, decode) | Yes | No | One call per step | Every long item; done for the TAR listing |
| Wait on another thread in 20 ms steps, abandon on Cancel | – | Yes, for the waiting job | A thread per open stream; already present for TAR, RAR, 7z streams | Every reader of a producer thread; done for the TAR listing |
| A thread per desktop open, abandoned on Cancel | – | Yes, for the next open | One thread per open; two canceled ones at most | #562 |
| A helper process per open | – | Yes, always | Process start, serialization, memory | Rejected for now |

The TAR prototype measured the first three. The fourth follows from the
same measurement: the next open waited as long as the blocked read in the
"before" run.

## Implementation sequence

1. This change: the compressed TAR listing reports inside a member (1 MiB
   steps), reports after 64 KiB of source or 1,024 members, and waits on
   its decoder in 20 ms steps that check Cancel and the deadline.
2. #562 (done): the desktop does not make a new open wait for a canceled
   one, and says so when it must. First, because it was the only remaining
   case where one blocked read held up the open the user asked for next.
3. #563 (done): report the silent stages measured on a local disk (ZIP's
   re-hash, the TAR metadata revision, split ZIP's pre-pass, RAR volume
   sets, 7z totals, detection's program scan) and add the Detecting phase.
4. #564 (done): a decoded-bytes counter, decode progress forwarded in
   nested copies and previews (shared with #545), and no join of the RAR
   producer on drop.
5. #565 (done): counters for the desktop's list preparation and for the
   names read again with a remembered encoding, and the percentage and
   estimate rules in the desktop and CLI.
6. #566 (done): progress and Cancel for RAR 5 key derivation at open
   (rars, on the ArcForge branch), and one derivation per distinct key per
   open.

## Not checked

- No measurement on a real network share; the slow and stalled readers
  stand in for one, and only for the TAR decoder.
- Windows was not measured. Its blocked-call behavior above is from the
  Win32 documentation, not a run.
- The desktop measurement drives the workspace headlessly; it shows when
  the status line changes, not when a frame paints it.
