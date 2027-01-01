# Decision: open an archive stored inside another

Status: accepted (owner, 2026-12-08); proposed 2026-12-05. Issue: #331,
research for #53 (source handling) and #54 (navigation and saving). The
first read-only slice is implemented; [what it decided](#decisions-made-for-the-first-slice)
where this record left a detail open is at the end. Contracts:
[sources, detection and nesting](../architecture.md#sources-detection-and-nesting),
[archives inside files](../zip-browser.md#archives-inside-files),
[archives inside the archive](../zip-browser.md#archives-inside-the-archive).

## Recommendation

1. Open a nested archive **in the same window**, as one more level of the
   window's own navigation: double-click, Command-Down on macOS or Enter on
   Windows and Linux on an entry whose content is an archive. Enclosing Folder and Back return to
   the parent in the same folder with that entry selected. The path bar
   shows every level. No new window, tab or inline expansion.
2. **Content decides, entry identity names it.** The open runs the same
   detection as a file on disk; the extension only offers the command. A
   child is the parent snapshot, its revision and the entry ID, never a
   name.
3. **Keep the private copy** of the entry as the general path. It works for
   every provider, is checked by CRC before use, shows progress and stops
   on Cancel. Add, later and only for a stored, unencrypted ZIP entry that
   holds a ZIP, a window on the parent's bytes: it needs no temporary disk
   and no copy.
4. **No new limits.** A nested open the user starts keeps the owner's rule
   of 2026-12-04: no depth, size, read or time limit; the spool's
   free-space reserve, the 64 MiB memory cap and cycle refusal stay.
5. The first desktop slice is **read-only**: browse, preview, test, hash and
   extract inside a child. Editing a child and saving it back stay in #54.

## What exists

`open_nested` (#53) decodes one entry into a private copy (a spool) under
the chain's `TraversalBudget`, detects the copy and opens it read-only. The
child's `SourceLocation` keeps one `SourceLayerInfo` per layer, with the
`LayerEntry` it came from (entry ID, display name, parent snapshot, parent
revision, provider). The CLI reaches it with `--inner ID`, one level per
option; that is the prototype measured below.

The desktop has no nested open. A double-click on a file entry hands a
temporary copy to the platform's default app for its name
([open a file in the default app](../zip-browser.md#open-a-file-in-the-default-app)),
so an inner ZIP leaves ArcForge or, when ArcForge is that app, comes back
as an unrelated document with no link to its parent. This was not
exercised here.

## Open and return gestures

### What other tools do

Evidence is marked **doc** (vendor documentation), **src** (read in the
source of the named release) or **user** (bug tracker or third-party
write-up). Nothing here was run on the desktop.

| Tool | Open | Where | Return | Copy | Evidence |
| --- | --- | --- | --- | --- | --- |
| Finder, Archive Utility (macOS) | Double-click expands the archive next to it | No browsing | – | The expanded files | doc: [Apple, zip and unzip](https://support.apple.com/guide/mac-help/zip-and-unzip-files-and-folders-on-mac-mchlp2528/mac) |
| BetterZip 6.1 (macOS) | Double-click, Command-Return or View open any entry | In "the application macOS associates with their file type", from a temporary folder | Not documented | Temporary folder | doc: [viewing files](https://macitbetter.com/library/betterzip/docs/view/), [Files settings](https://macitbetter.com/library/betterzip/docs/settings-files/). Nothing on nested archives in the docs or version histories; not exercised |
| Windows Explorer | Open the zipped folder | Not documented for a nested ZIP | Not documented | `%TEMP%\Temp1_<outer>.zip\`, removed when the location changes or Explorer exits | doc: [Microsoft, zip and unzip](https://support.microsoft.com/en-us/windows/zip-and-unzip-files-8d28fa72-f2f9-712f-67df-f80cf89fd4e5); user: [Temp1 folders](https://mattcasmith.net/2022/12/14/investigating-explorer-temporary-zip-folders) |
| 7-Zip File Manager 25.01 | Enter or double-click (tries the archive first), Open Inside Ctrl+PgDn; Open Outside Shift+Enter | Same panel; the path reads `C:\dir\outer.zip\sub\inner.zip\` | Backspace or Ctrl+PgUp at the child's root goes back to the same outer folder, focus on the inner archive; selection is not restored | Parent stream when the handler can seek (TAR, ISO, not ZIP or 7z); else memory up to RAM/256; else `%TEMP%\7zO*`; removed on leaving the level | doc: [menu](https://7-zip.opensource.jp/chm/fm/menu.htm); src: `PanelItemOpen.cpp` `OpenItemInArchive`, `OpenAsArc`; `PanelFolderChange.cpp` `OpenParentFolder` |
| GNOME File Roller 44.8 | Activate the row | Extracted to `.fr-XXXXXX`, then the default app: a new File Roller window | Close that window | Removed when the application exits | src: `fr-window.c` `fr_window_open_files`, `fr-init.c` |
| GNOME Files 51.2 | Activate an archive | Extracts it, or opens the default app | – | – | src: `nautilus-mime-actions.c` `get_activation_action` |
| KDE Ark 26.08.3 | Activate the row: Preview by default; Open | Preview: a new window holding Ark's part; Open: a new Ark instance | Esc closes the preview window | `QTemporaryDir`; preview copy removed with the window, Open copies when the outer archive closes; entries of 200 MB or more are refused by default | src: `part.cpp` `slotActivated`, `slotOpenEntry`; `arkviewer.cpp`; user: [KDE 301186](https://bugs.kde.org/show_bug.cgi?id=301186), [KDE 493590](https://bugs.kde.org/show_bug.cgi?id=493590) |
| KDE Dolphin 26.08.3 | Activate, with "Browse compressed files as folders" on (off by default) | Same view, as `zip:/` or `tar:/`; Ctrl a new tab | Up, Back, breadcrumb | KIO worker | src: `dolphinview.cpp` `openItemAsFolderUrl`: only a local file, so an archive inside one goes to the default app (Ark) |

Two models exist. 7-Zip and Dolphin browse the child in place, with a path
that names every level and Up to leave it; only 7-Zip goes deeper than one
level. Ark and File Roller hand the child to a new window. Every tool
except 7-Zip's stream case copies the entry first; the copy is removed
when the level is left (7-Zip) at the earliest and when the application
quits (File Roller) at the latest.

### The three options

| | Same window, path bar and Back | Child tab or window | Inline as a folder |
| --- | --- | --- | --- |
| Parent location and selection | Kept on a stack; Enclosing Folder restores both | Kept in the other window | Kept, but the child's rows mix with the parent's |
| Platform fit | ArcForge's Go menu already moves between levels with Finder's Command-Down and Command-Up and with Alt+Up on Windows and Linux | macOS window tabs make the child a peer document; Win32 and GTK windows get no relation either | Expanding a row would decode and copy a whole entry, possibly gigabytes, for a disclosure triangle |
| Clarity | One archive on screen, read-only state and the reason in the Info tab, the chain in the path | Clear per window, but a child can outlive its parent's window | Selection, Extract, Test and capabilities cover rows of two archives with different rules |
| #54 (save back) | The stack is the chain to propagate, in order | Windows must be linked and kept consistent | Staged edits of two archives in one list |
| Resources | The copies of the open levels, released when the level is left | One copy per window for as long as it stays open | Copies of every expanded child |

**Choice: the same window.** It keeps one archive on screen with one set
of capabilities, uses the Go menu's commands, and gives #54 the parent
chain as the window's own state. A new window can follow as a modifier
gesture (Command-double-click on macOS, as Finder opens a folder in a new
tab or window) once there is a reason; it is not part of the first slice.

### A nested archive in a Linux file manager

In a read-only Linux mount, the original entry must remain a file for
copy, drag and Open With. An explicit [address ending in `!`](../automation.md#read-an-archive-as-a-folder-on-linux)
opens its contents in the current window. The file manager owns history
and Back. A second visible folder for every archive would also let a
recursive copy traverse and unpack every child. We keep that alternate
address out of directory listings.

### Gestures

The Go menu already binds Back, Forward, Open Folder and Enclosing Folder
on every platform; a nested archive becomes one more thing they act on.

| Action | macOS | Windows | Linux (GNOME, KDE) |
| --- | --- | --- | --- |
| Open the selected archive entry | Double-click; Go > Open (Command-Down), the row menu's **Open Archive** | Double-click; Enter; Go > Open; **Open archive** | Double-click; Enter; Go > Open; **Open Archive** |
| Hand the entry to another app | Row menu **Open in Default App**, **Open With** (unchanged) | **Open in default app**, **Open with** | **Open in Default App**, **Open With** |
| Back to the parent | Go > Enclosing Folder (Command-Up) at the child's root; Back (Command-[); click a parent level in the path bar | Alt+Up; Alt+Left; the breadcrumb | Alt+Up; Alt+Left; the breadcrumb |
| Forward into the child again | Forward (Command-]) | Alt+Right | Alt+Right |

```mermaid
flowchart LR
  Parent["Parent level: folder, selection, inspector kept"]
  Copy["Copy the entry: progress, Cancel"]
  Child["Child level, read-only: path outer.zip › inner.zip"]
  Parent -- "Open: double-click, Command-Down, Enter" --> Copy
  Copy -- "detect and open the copy" --> Child
  Copy -- "Cancel or failure: alert, nothing kept" --> Parent
  Child -- "Enclosing Folder at its root, Back, path bar" --> Parent
  Child -- "Open an entry of the child" --> Copy
```

Go > **Open Folder** becomes **Open** and opens a folder or an archive
entry. A double-click on an entry that is not an archive keeps handing it
to the default app. On macOS the window title names the innermost archive
and the subtitle (`NSWindow.subtitle`) the chain, such as "in outer.zip ›
docs"; the proxy icon stays the file on disk. Windows and Linux put the
chain in the title, innermost first, with the separator each uses today:
"inner.zip - outer.zip - ArcForge" on Windows, "inner.zip — outer.zip —
ArcForge" on Linux.
The path bar's components are the selected file, the folders, the inner
archive and its folders. Returning selects the entry, scrolls it into view
and shows its folder, as 7-Zip does with focus; ArcForge also restores the
parent's selection and its inspector tab.

## Telling an archive from a name

The open itself runs `detect` on the copy, the same rules as for a file the
user selected: a signature at the start decides, a name counts only
without one, and an archive after other content needs a choice. The CLI
already behaves that way (see the edge cases below): `zip-named.txt`, a ZIP
under another name, opens; `fake.zip`, text with a ZIP name, is refused;
`cover.png`, a PNG with a ZIP appended, needs `--inner ID=zip`.

Offering the command before the open is the cheaper question. Three
sources, in order:

1. **The entry's name** maps to a format a provider reads. It costs
   nothing and covers the common case, but it is wrong for `fake.zip` and
   misses `zip-named.txt`.
2. **A peek at the entry's first bytes**, where the parent can reach them
   without decoding anything else: the data offset of a stored ZIP entry,
   the first Deflate block of a deflated one, a member of a plain TAR or a
   non-solid RAR. The peek is background work, so it keeps the short
   budget of automatic previews (`ArchiveLimits::default`), reads at most
   one 64 KiB chunk and is cancelled when the selection moves. A member of a
   solid RAR or 7z block or of a compressed TAR is reached only by decoding
   what comes before, so it is never peeked.
3. **Open As** in the row menu tries any entry, as File > Open As does for
   a file.

A name that the open finds not to be an archive gets the same alert as a
file that does not open, naming the entry and its parent ("“fake.zip” in
“outer.zip” is not an archive"), with Open in Default App. Today the CLI
reports such children with a provider message and exit code 4 instead of
the open-failure kinds of a file (empty, not an archive, incomplete,
damaged); the desktop should diagnose the copy with the same
`diagnose_open` it uses for a selected file.

Identity follows `LayerEntry`: the parent snapshot, its metadata revision,
the entry ID and the interpretation. Two entries named `inner.zip` open
their own children (measured below), and the history, the path bar and any
job keep the entry ID, never the name. Where the parent has duplicates, the
Info tab says which one ("the second of 2 entries named inner.zip"). A
reinterpretation of the parent's filenames keeps its snapshot and IDs, so
the child stays valid; a reopened or saved parent is a new snapshot, and
the child must be opened again from it.

## Source handling: measurements

`scripts/measure_nested_archives.py` builds the fixtures with independent
writers (CPython 3.15.2 `zipfile`, `tarfile` and `gzip`, Info-ZIP Zip 3.0,
RAR 7.23 as CI downloads it) and runs a release `afc list --json
--inner …` on each. With `--core` it also runs the ignored test
`measure_nested_chains` in `source/tests.rs`, which opens the same chains
through `open_nested` with the CLI's budget and reports the budget's
counters. Every leaf archive holds the same two files: 8 MiB of text
(`docs/text.txt`, about a third when compressed) and 8 MiB of random bytes
(`data/noise.bin`). Every enclosing archive puts 32 MiB of random bytes
(`filler.bin`) before the child. The middle ZIPs of the two- and
three-level chains add a small `notes.txt`.

Run on 2026-12-05 at `origin/main` 4a6142b5 with this change's script and
test, Rust 1.100.1, release build, on an Apple M3 Pro (11 cores, 36 GiB)
with macOS 27.2.1 and the internal SSD; the page cache was warm (one
untimed run before the timed ones). The machine was shared, with a load
average of 37 to 52 on its 11 cores, so the times are upper bounds; the
byte counts do not depend on it:

```sh
cargo build --locked --release -p arcforge-cli
python3 scripts/measure_nested_archives.py --cli target/release/afc \
    --rar /path/to/rar --runs 5 --core
```

**Read** counts every byte read from the selected file and the copies:
detection, each provider's open and each copy. **Decoded** counts the bytes
written to copies and the bytes decoded only to reach an entry and thrown
away. **Peak temporary disk** is the most the copies held at once. These
three come from the budget in `measure_nested_chains` and are the same in
every run. The CLI's smallest working `--max-read-bytes` matched Read
exactly in every case, and the CLI's temporary folder never held more than
Peak temporary disk plus 420 bytes of session records. **CLI time** is the
median wall time of five runs of the whole process, with the range. **CLI
peak resident** is the largest maximum resident set size that
`/usr/bin/time -l` reported in the five runs.

| Chain | Levels | Selected file | Read | Decoded | Peak temporary disk | CLI time | CLI peak resident |
| --- | --- | --- | --- | --- | --- | --- | --- |
| ZIP in ZIP, stored | 1 | 44,628,082 | 11,337,887 | 11,073,440 | 11,073,440 | 0.036 s (0.032 to 0.037) | 9.0 MiB |
| ZIP in ZIP, deflated | 1 | 44,641,702 | 11,341,267 | 11,073,440 | 11,073,440 | 0.038 s (0.035 to 0.042) | 9.0 MiB |
| TAR.gz in ZIP | 1 | 44,643,490 | 22,418,445 | 11,075,222 | 11,075,222 | 0.117 s (0.104 to 0.174) | 10.9 MiB |
| RAR in ZIP | 1 | 44,451,333 | 11,020,128 | 10,883,131 | 10,883,131 | 0.044 s (0.041 to 0.051) | 9.8 MiB |
| ZIP in RAR | 1 | 44,628,155 | 11,206,611 | 11,073,440 | 11,073,440 | 0.033 s (0.029 to 0.038) | 18.6 MiB |
| ZIP in solid RAR | 1 | 44,712,779 | 44,845,667 | 44,627,872 | 11,073,440 | 0.084 s (0.076 to 0.088) | 146.6 MiB |
| ZIP in ZIP in ZIP, stored | 2 | 44,630,208 | 22,545,915 | 22,149,008 | 22,149,008 | 0.057 s (0.054 to 0.058) | 9.0 MiB |
| ZIP in ZIP in ZIP, deflated | 2 | 44,645,268 | 22,554,115 | 22,150,517 | 22,150,517 | 0.063 s (0.058 to 0.068) | 9.0 MiB |
| TAR.gz in ZIP in RAR | 2 | 44,633,590 | 33,498,509 | 22,154,087 | 22,154,087 | 0.088 s (0.082 to 0.093) | 19.0 MiB |
| ZIP in ZIP in ZIP in ZIP, stored | 3 | 44,632,336 | 33,756,079 | 33,226,702 | 33,226,702 | 0.079 s (0.070 to 0.104) | 9.0 MiB |
| ZIP in ZIP in ZIP in ZIP, deflated | 3 | 44,648,805 | 33,770,508 | 33,231,160 | 33,231,160 | 0.083 s (0.070 to 0.092) | 9.1 MiB |
| 1 GiB child deflated to 1 MiB | 1 | 1,043,868 | 1,307,705 | 1,073,741,940 | 1,073,741,940 | 1.151 s (0.890 to 1.228) | 9.0 MiB |

RAR 7.23 stored both members of the non-solid `zip.rar` (`-m0` in `rar
lt`), since neither compresses; the solid one is `-m3` with a 32 MiB
dictionary. The read bisection was skipped for the 1 GiB child, which would
copy it about thirty times.

The second table compares the shipped copy with the window prototype in
`measure_nested_chains` (`open_chain_directly`), which opens a stored ZIP
entry through a `SourceSlice` of the selected file and the ZIP provider's
`open_window`, with no copy; it is test code and nothing else uses it.
"Window and CRC-32" first reads the window once and checks the entry's
CRC-32. Times are the core test's medians of five
in-process opens, without process start.

| Chain | Copy: read | Copy: temporary disk | Copy: time | Window: read | Window: time | Window and CRC-32: read | Window and CRC-32: time |
| --- | --- | --- | --- | --- | --- | --- | --- |
| ZIP in ZIP, stored | 11,337,887 | 11,073,440 | 17.5 ms | 263,913 | 0.2 ms | 11,337,353 | 1.0 ms |
| ZIP in ZIP in ZIP, stored | 22,545,915 | 22,149,008 | 30.4 ms | 395,850 | 0.4 ms | 22,544,858 | 4.6 ms |
| ZIP in ZIP in ZIP in ZIP, stored | 33,756,079 | 33,226,702 | 50.7 ms | 527,790 | 0.5 ms | 33,754,492 | 2.6 ms |

### What the numbers say

- **Only the chosen entry is read.** The ZIP directory costs 131,943
  bytes to open and the RAR headers 1,201; nothing reads the 32 MiB
  `filler.bin` except the solid RAR, which must decode it first: Decoded
  there is 33,554,432 bytes thrown away plus the 11,073,440-byte copy.
- **Every level is a full copy, the stored ones too.** Each level reads its
  entry once, writes it to a new file and reads that file's directory
  (about 132 KB for these ZIPs). A child's copy keeps its parent's copy as
  its backing source (`Spool::backing`), so temporary disk is the sum of the
  copies on the chain: three levels of nearly the same 11 MB ZIP hold
  33,226,702 bytes, and the leaf's bytes are on disk four times.
- **A compressed TAR is read twice.** Once to copy it, once by the listing,
  which decodes the whole gzip stream (about 16 MiB of TAR). The budget
  counts that second pass as reads, not as decoded bytes.
- **Memory stays flat.** The budget held 1 KiB at most. The process stayed
  at 9.0 to 10.9 MiB for chains of ZIP and TAR and a RAR inside a ZIP, and
  at 18.6 to 19.0 MiB with a RAR enclosing them. The solid RAR's 146.6 MiB
  is the rars decoder with a 32 MiB dictionary, not the nesting:
  writing the same entry from the RAR file with `export entry` peaks at
  141 to 142 MiB, testing it at 138 to 145 MiB and listing the RAR at
  8.8 MiB, in three runs each.
- **A bomb costs disk, not memory or reads.** 1 GiB came out of a 1 MiB file
  in 1.15 s with 9.0 MiB resident; the copy is all of it. With no limit, the
  free-space reserve of the temporary folder's volume is what stops a larger
  one. At about 1 GB/s, even on this loaded machine, a child of a few
  hundred megabytes opens before a progress display helps; the desktop can
  show it after the 300 ms the CLI waits.
- **A window removes the copy.** For stored ZIP chains it reads under 3 % of
  what the copy reads, holds no temporary disk and opens in under a
  millisecond with a warm cache. Checking the CRC-32 first reads as much as
  the copy but writes nothing, at 1.0 to 4.6 ms against 17.5 to 50.7 ms. The
  check matters: the edge case below changes one byte of a member's data in
  a stored inner ZIP. The enclosing entry's CRC-32 finds it at the open;
  the inner directory is intact, so a window without the check would list
  the child and fail only when that member is read.

For #53 this gives three changes, none needed for the first desktop slice:

1. A **window for a stored, unencrypted ZIP entry that holds a ZIP**: the
   local header agrees with the directory (the ZIP provider already checks
   that), the range lies inside the parent's window (`SourceWindow::narrow`
   checks it), and the CRC-32 is checked in the open with the open
   progress before the child is shown. Only the ZIP provider reads windows
   (`reads_windows`); a stored TAR could too, while RAR and 7z need a file.
   A compressed entry keeps the copy.
2. **Check the source during a copy**, with the free-space check every
   32 MiB, so a change to the selected file stops it early (see the edge
   cases).
3. **Diagnose a child that does not open** as a file is diagnosed, with the
   same open-failure kinds.

## Edge cases

The script's edge fixtures, run with `afc list --json --inner ID`
(and `info`, `extract` where named). "As a file" is the same bytes opened as
the selected file. Nothing was left in the run's temporary folder in any
case.

| Case | CLI today | Proposed for the desktop |
| --- | --- | --- |
| Empty entry, 0 bytes | Exit 4, `unsupported`: "no registered provider recognized this archive". As a file: 5, `empty` | Classify the copy as a file is classified: "“empty.zip” in “children.zip” is empty". Do not offer Open Archive for a recorded size of 0 |
| Empty archive, a 22-byte end record | Opens with 0 entries | Opens, empty |
| Text under an archive name (`fake.zip`) | Exit 4, `unsupported`, as above. As a file: 6, `not_archive` | The open-failure alert, not an archive, with Open in Default App |
| A local header signature and random bytes; the first half of a ZIP | Exit 4, `unsupported`: "no ZIP EOCD that fits the archive is at its end". As a file: 8, `incomplete` | The alert says incomplete, as for a file |
| A ZIP named `zip-named.txt` | Opens by its signature | Offered when the peek sees the signature; Open As otherwise |
| A PNG with a ZIP at byte 1,024 | Exit 16, `interpretation_required`, `zip@1024`; `--inner ID=zip` opens it | The Open As alert, as for a file |
| A folder entry | Exit 4: "entry 7 is not a file, so it cannot be opened as an archive" | Folders keep Open Folder |
| Two entries named `inner.zip` | IDs 0 and 1 open their own children (`deep.txt`, `other.txt`); `info` reports each `entry_id` | History and jobs keep the ID; the Info tab tells them apart |
| A stored inner ZIP with one byte changed, so the enclosing entry fails its CRC-32 | Exit 4, `invalid_archive`: "Invalid checksum", after the copy | The damaged alert naming the entry; the parent stays |
| The enclosing ZIP entry is encrypted (Info-ZIP, ZipCrypto) | Before #77: exit 4, `unsupported`: "encrypted entries cannot be streamed", with or without the password. Since #77 as for RAR below: 15 without the password, 14 with a wrong one, opens with it | Before #77 disabled with that reason. Since #77 the native prompt names the entry and its archive |
| The enclosing RAR entry is encrypted (`rar -p`) | 15, `password_required`, without the password; opens with it; 14, `wrong_password` (`check_value`), with a wrong one | The native prompt names the entry and its archive |
| The child's own entries are encrypted (ZipCrypto) | Lists; before #77 `extract` gave `unsupported` as above, since #77 it asks for the password | As for a file |
| The child's headers are encrypted (`rar -hp`) | 15 without the password; opens with it | The prompt names the child |
| 1 GiB of zeros in a ZIP, deflated to 1.0 MiB in the enclosing ZIP | No limit: the whole GiB is copied in 1.15 s (see above). `--max-spool-bytes 64 MiB` refuses it before writing, from the declared size | Progress against the declared size, and Cancel. The free-space reserve refuses up front when the declared size does not fit |
| SIGINT or SIGTERM during that copy | Ends by the signal 3 to 4 ms later | Cancel returns to the parent where it was |
| The enclosing file replaced, or appended to, during that copy | Exit 4, `source_changed`, 1.12 to 1.14 s later: only after the whole copy | Check the source with the free-space check, every 32 MiB of the copy, so a change stops it early |
| The enclosing file changed after the child opened | Every read of the child fails with `source_changed` (tests `changing_the_enclosing_file_invalidates_nested_snapshots`, `an_inner_revision_is_stale_once_the_enclosing_file_changes`) | The window says so and offers to open the chain again from the file |
| An entry that holds the archive it is in | The second level is refused as a cycle (test `an_entry_that_holds_its_own_archive_is_refused_as_a_cycle`, Russ Cox's ZIP quine) | The same |

Two findings for #53 follow. A child that does not open reports the
provider's message with exit code 4, where the same bytes as a file get the
open-failure kinds (5, 6, 8); the child's copy should be diagnosed as a file
is. A change to the enclosing file during a long copy is found only when the
copy ends.

## Limits and what closes with the child

The owner decided on 2026-12-04 that a nested open the user starts has no
decoded, read, time, metadata or temporary-disk limit and no depth limit;
it shows progress and stops on Cancel. This research proposes no new
default limit. What bounds the work today, and stays:

| Resource | Bound | Where |
| --- | --- | --- |
| Depth | None; a copy with the length and CRC-32 of a copy already in the chain is refused as a cycle | `open_nested`, `repeats_copy` |
| Decoded bytes and temporary disk | The free-space reserve of the spool's volume: 256 MiB, or a twentieth of a volume under 5 GiB, checked from the declared size before writing and every 32 MiB | `SpoolWriter` |
| Memory | 64 MiB held at once by detection and copying (`TraversalLimits::default`); a decoder's own state, such as the rars dictionary, comes on top | `TraversalBudget` |
| Background work | The short budget of automatic previews for previews inside a child and for the proposed signature peek | `ArchiveLimits::default` |
| Scripts | `--max-read-bytes`, `--time-limit-seconds` and `--max-spool-bytes` bound the whole chain | CLI |

The window owns one `TraversalBudget` per chain, as the CLI owns one per
invocation: a retry after a password or an Open As choice draws on it, as
the architecture requires, and Cancel stops every layer.

**Closes with the child**, when the user leaves its level (Enclosing
Folder or Back past its root, a click on a parent in the path bar, Close,
opening another file): the child snapshot and its provider session, the
spool and its private folder, the handles of both, its preview, search and
listing caches, its folder history, and jobs bound to it (their generation
no longer matches). A running extraction or test keeps its snapshot until
its terminal report, as for a top-level document, so leaving waits for it
or is refused with the reason. A password typed for the child is session
state of that layer and goes with it. The parent stays open with its
selection, folder, scroll position and inspector tab.

**Forward** opens the child again, with a new copy and progress, rather
than keeping the copies of levels the user left: temporary disk is then
held only for the levels on screen, as in 7-Zip. A child's copy keeps its
parent's copy alive (`Spool::backing`), so the levels on screen hold the
sum of their copies; leaving a level frees only its own.

A crash leaves the copies in the process's session folder, which the next
start offers to delete without naming them, as for every spool today.

## Acceptance criteria for the first read-only slice

These can be copied into #54. They cover reading only; saving through the
parent stays in #54's other criteria. A checked item is implemented and
covered by the tests named in the first slice's change; an open one says
what is left.

- [x] Double-click, Command-Down on macOS, Enter on Windows and Linux, or Go > Open on a file entry whose content is an archive ArcForge reads opens it in the same window; the row menu offers **Open Archive** and keeps **Open in Default App** and **Open With**. An entry that is not an archive keeps today's default-app behavior.
- [x] The open runs off the UI thread with the open progress (Copying, then the provider's phases) and Cancel. Cancel or a failure leaves the parent document, folder and selection as they were and no copy in the session folder.
- [x] The path bar (AppKit on macOS, the breadcrumb on Windows and Linux) shows the selected file, the folders, the inner archive and its folders; a click on an outer level returns there.
- [x] Enclosing Folder at the child's root and Back return to the parent's folder with the entry selected and in view, and the parent's selection and inspector tab restored; Forward opens the child again.
- [x] The window title (and on macOS the subtitle) names the innermost archive and the chain. The Info tab shows **Inside** with the nesting path and the read-only reason; every edit command is disabled with that reason.
- [x] Content decides: a ZIP under another name opens; a name that is not an archive gets the open-failure alert naming the entry and its parent, classified as for a file (empty, not an archive, incomplete, damaged); an archive after other content asks with the Open As alert.
- [x] Two entries with the same name open their own children; history, jobs and the Info tab keep the entry ID.
- [x] A password needed by the enclosing entry or by the child is asked with the native prompt that names the layer, wrong passwords are retried as for a file, and the password the parent took is tried first, as the CLI does. ZIP-encrypted entries kept the unsupported reason until #77, which added ZIP decryption; they now ask as RAR entries do.
- [x] Changing or replacing the selected file while a child is open makes every read of the child fail with source changed; the window says so and offers to open the chain again from the file. A change during the copy is reported once the copy is checked, without publishing a child.
- [ ] Preview, Test, hash and Extract work inside a child and name the chain in their reports; extraction keeps the download mark. They work, and Test names the chain; the extraction report names the destination only, as for a file, and the download mark comes from the core (#53) without a desktop test.
- [ ] Two and three levels, mixing ZIP, RAR, 7z, TAR and compressed TAR, open with no depth limit; a cycle is refused. The desktop tests cover three levels of ZIP and a RAR inside a ZIP; mixing the other formats and the cycle are covered by the core's `open_nested` tests only.
- [x] Leaving a level releases its copy, handles and caches; closing the window or opening another file releases every level.
- [x] Native captures on macOS, Windows and Linux show a child with its path, the return to the parent with the entry selected, and the open progress. See [the captures](../../screenshots/nested-archives/README.md).

## Decisions made for the first slice

Made on 2026-12-08 while implementing, where this record left the detail
open, after the platforms' guidelines and ArcForge's existing navigation.

- **Offer by name; no peek yet.** A file whose extension belongs to a
  format this build opens is offered as an archive: Open Archive first in
  its row menu, and its double-click and Go > Open open it. Every other
  file gets **Open as Archive** after Open With, which tries its content.
  The first-bytes peek of "Telling an archive from a name" is not in this
  slice: the name costs nothing, the open decides by content anyway, and
  Open as Archive reaches `zip-named.txt` and an archive after other
  content. A peek can still promote such a file to the double-click later.
  An entry named as an archive that cannot be read, such as an encrypted
  ZIP entry before #77 or one in a method ArcForge does not read, keeps
  Open Archive in its row menu, turned off,
  rather than losing it; an entry that needs the archive's password
  stays on, and the password is asked first.
  Since #1057 the contents decide for a double-click on a file of another
  app; see [Files of another app](#files-of-another-app-1057).
- **Open as Archive, not Open As.** File > Open As… already means another
  reading of the open file, so the row menu's command names what it does.
  In a child, File > Open As… and the menu of the Info card offer the
  child's own other readings (#980, 2026-12-23): the raw bytes or the APFS
  snapshots of a partition inside a DMG are one level down at least. The
  choice leaves the child and opens the same entry again, so the levels
  around it stay, and a reading that fails leaves the window at the parent.
  At first it was off in a child, whose reading came from its open alone.
- **A preferred editor keeps the double-click.** An editor chosen for an
  archive's extension is the user's own choice for that kind; Open Archive
  then moves below Open in Default App, and Windows' bold default item
  follows the double-click.
- **The parent must be saved.** The child is copied from the saved file,
  and a staged change may replace or move the very entry. With staged
  changes Open Archive is off, Go > Open is off, and a double-click says
  "Save or revert the staged changes first".
- **One budget per open.** The desktop sets no traversal limits, so a
  retry after a password or an Open As choice is a job of its own with
  its own budget and Stop, as the architecture already says for files.
  The CLI keeps one per invocation.
- **History.** Each level has its own folder history, kept with the level.
  Leaving restores the parent's position rather than adding a step. A
  click on a different folder of a parent in the path bar is a new step
  and drops what Forward would open; a click on the folder that holds the
  entry keeps it. Leaving several levels at once keeps the chain, so
  Forward goes back down it level by level, each where it was left.
- **The title.** The macOS subtitle is the chain with the folders, "in
  outer.zip › docs", and "Edited" still replaces it while edits are
  unsaved (a child has none). The status bar adds "Read-only" when a child
  opens.
- **Info names duplicates by position.** "Entry: 2 of 2 named
  “dup.zip”", counted in the parent's order, rather than an ordinal word.
- **Commands that act on the file are off in a child**: the archive's
  Move, Rename and Trash, Repair, Rebuild Volumes and Forget Password.
  Extraction proposes a folder named after the child, beside the file.
- **A child's password is never remembered**: the store names files, and
  the prompt offers no Remember choice for it.
- **Reopen inside a child** opens the file again, since the change is the
  file's, and leaves every level; Forward then opens the chain again while
  the file still holds each entry under the same ID and name. A change
  found in a child also marks the parent's file as changed when the child
  is left.
- **Forward finds the entry by identity.** The window keeps the entry ID
  with the parent's metadata revision. In the same revision the ID alone
  names the entry, so after a new reading of the parent's filenames
  Forward opens it under its new name; a parent read again with other
  metadata, as after Reopen, must also show the same name under that ID.
  For one of several entries with the name, it must also be the same one
  of as many, counted in the parent's order: a ZIP entry's ID is its
  record's index, so once an entry before two `inner.zip` is removed, the
  first one's ID names the second. Forward then says the entry is no
  longer in the archive, rather than open the other one and the chain
  below it. Refusing whenever a name repeats would also be safe, but it
  would end Forward after any Reopen of such a file, even one that only
  added an entry after them.
- **The parent holds still** while an entry copies, as for any file
  operation: Back, Forward, the path bar, search, the view, another open
  and a drop wait until the copy ends or Stop ends it, since a new job
  would silently stop the copy. The controls that are dimmed meanwhile
  stay silent; a drop, the Files sidebar and another open, which nothing
  dims, say "Wait for “inner.zip” to open, or request cancellation."
  Closing the window stops it.
- **Memory follows the decoder.** The copy reads the entry with the
  parent's decoders and takes the memory the user agreed to for the
  parent, as its extraction does. A copy that needs more than is
  available gets the memory alert with Open Anyway, which agrees to the
  amount for the parent; one the child's own open needs is agreed for the
  child. The parent's agreement covers only the copy: the child's open is
  a file's open and starts with no agreement, so a child that needs more
  than is available to open, such as a solid 7z header, asks however much
  was agreed for the parent. The child's agreement goes with its level,
  as a document's does, and Forward asks again.
- **An encrypted layer stays secret below.** An entry encrypted in its
  parent, or a parent whose list of files is encrypted, marks the child
  and every level inside it: a file opened from any of them in another app
  is a decrypted copy, with no name in its record, released when its
  level is left, and Quick Look gets no image of it. Its filename choices
  stay in the session, as an encrypted archive's do: Remember for this
  archive is off, since the record would keep the child's metadata
  revision and entry IDs on disk. On macOS, deselecting all rows in
  such a child exposes the read-only reason in the Inspector overview.
  Its Back link returns to the immediate enclosing archive and selects
  the original entry, even when the child has its own folder history.
  Forward reads a fresh copy. The link uses the same navigation and
  pending-operation checks as the path bar.
- **Test checks the file.** A test inside a child read its private copy,
  which stays intact when the file changes, and reported it intact; it
  now checks the backing source first, as streams and previews do.
- **Go > Open** replaces Open Folder on macOS, Windows and Linux, as
  recorded above.

## Files of another app (#1057)

Decided on 2026-12-24. A double-click on an Android app or a disk image
inside an archive either gave the file to its app or opened it in the
window, by its name alone. Both are right for some users, so ArcForge asks.

- **The contents decide.** The worker runs the detection of an open on the
  file. This replaces the first-bytes peek that the first slice left out: a
  peek at a ZIP does not tell a document from an archive.
- **A copy only when it is needed.** `ProviderRegistry::detect_entry` reads
  a file where it is when the archive has it in one piece: stored in a ZIP
  or a plain TAR, or in one extent of a file system. The copy is made after
  the answer, and only for the app; Open as Archive then does what the row
  menu's command does. The first version copied every file before it asked,
  which wrote a 256 MiB partition to the disk for nothing and refused a
  large one for lack of space. No checksum is compared during the look,
  because the open or the copy that follows compares it.
- **Otherwise the copy is looked at.** A compressed or encrypted file has to
  be decoded, so the worker makes the temporary copy that the app would get.
  An open as an archive reads that copy and does not decode the entry again.
  For a moment both copies are on the disk. The worker asks the system for
  the app first: a type of ours that no app opens goes to the window without
  a copy for nobody.
- **A partition is no file of another app.** The entries of a partition
  table, a virtual disk, a DMG and a disc image's track list describe parts
  of the disk. Nobody packed them, and an app would get a copy of a whole
  partition. They open in the window, in place, as they did before.
- **The copy takes the memory of the archive.** It is decoded with the
  memory that the user agreed to for the open archive. A copy that needs
  more stops before it writes anything, the memory alert asks, and the same
  open goes on after Continue. This holds for a file that only goes to its
  app as well.
- **The download mark matters for the app only.** A volume that keeps no
  marks makes a copy that no app may get. The refusal comes when an app
  would get the file. An archive in such a copy opens in the window without
  a question, since the app is no choice, and the archive keeps the mark of
  the file it came from or warns that it cannot.
- **A list of plain archives, not the list of formats.** The formats that
  ArcForge opens include disk images, packages and mail, which other apps
  own. The format records of `support` mark the types that are only
  archives, and the same records make the list of formats. These types open
  in the window at once.
- **Ask each time.** The alert has no check box and nothing is stored. The
  choice for a type already exists: **Not archives** in Settings and the
  preferred editor.
- **Parts are not an archive.** An old Word document, a library or one
  compressed file has parts that ArcForge can list. The question would come
  up for files that nobody calls an archive, so they go to their app, and
  open in the window only when no app takes them.
- **Name the app.** The button has the name of the system's default app for
  the file, or of the first app the system recommends when it marks none.
  When the system cannot list its apps, the button is Open in Default App.
  An empty list, or ArcForge as the default, leaves nothing to ask.
- **Return opens the archive.** That answer starts no other program. Escape
  is Cancel, which leaves no copy.
- **Nothing for files that run code.** ArcForge refuses to give them to
  another app, so there is no choice. A `.msi` or `.chm` file opens in the
  window as before, and an `.exe` file is refused as before.

## Saving verified child copies

The core ZIP and ZIP64 transaction can write an edited child to a new,
caller-owned file through the normal rewrite, verification, and review.
It returns a receipt identifying the child that was edited. This copy
can be staged into the exact enclosing entry after verifying its
snapshot, revision, entry ID, backing source, and the saved child's
file identity. Each enclosing level must be saved independently.
Duplicate names are resolved by entry ID within the original revision.

The desktop uses its system Save panel for a new recovery copy at each
edited level. A cancel before publication keeps the dirty child active.
After publication, a conflict identifies the standalone file the user
can reopen. A parent change need not prevent saving that independent copy.
The parent rewrite refuses a staged child whose bytes changed even when
the file kept its length and modification time. A metadata-only Save retry
cannot carry the replacement to another parent revision.

An in-place rewrite at each level would shorten the workflow but could
remove the only edited copy during a failure. The separate files keep
recovery under the user's control and make each parent Save deliberate.
A successful stage returns to the parent with an undoable replacement.
When saving was requested during Close, Open or Revert, the parent stays
on screen for the next decision.

The [native save-back captures](../../screenshots/nested-zip-save-back/README.md)
show the staged replacement and the separately published parent. An
independent ZIP reader verified the result on macOS, Windows, and Linux.

## Not checked

- BetterZip 6.1 was not exercised on a nested archive: the owner's
  installation is available, but the session had no accessibility
  permission to drive it, and its documentation says nothing about nested
  archives.
- Windows Explorer's handling of a ZIP inside a ZIP comes from third-party
  write-ups only; Microsoft documents none of it.
- File Roller, Nautilus, Ark and Dolphin come from their source code, not
  from running them.
- The measurements ran on macOS only. Linux and Windows have the same code
  path; their timings and resident sets were not measured.
