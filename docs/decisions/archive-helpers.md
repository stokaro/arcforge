# Reading archives through another program

**Closed on 2026-12-24.** ArcForge reads and writes every format by itself. No
format depends on a program that the user installs, and none runs one. The code
that did this for LHA is gone
([#1056](https://github.com/stokaro/arcforge/issues/1056)): the
`archive::helper` module of `arcforge-core`, the `ARCFORGE_BSDTAR` variable,
providers that may be missing, and the "Needs a helper" filter in Settings.

| Date | Decision |
| --- | --- |
| 2026-12-17 | LHA is read through the system's `bsdtar` ([#76](https://github.com/stokaro/arcforge/issues/76)) |
| 2026-12-22 | The bundled `lha-rs` provider reads LHA. The helper stays for library callers only |
| 2026-12-24 | The helper is removed, and no other format gets one |

A format without a reader is named as not supported. A later proposal to run
another program for a format needs a new decision. [Plugins](../research/plugins.md)
are such a proposal, and nothing of them ships.

This page keeps the reasons for the present LHA reader and, at the end, the
first decision with its evidence.

Contracts: [format support](../formats.md),
[snapshots and background results](../architecture.md#document-generations-and-background-results),
[large files](../architecture.md#large-files-and-checked-offsets).

## The present LHA reader

The old path converted the whole archive to a temporary TAR. On Windows,
`tar.exe` could also lose filenames outside the system code page. A preview
host may have only a stream and no permission to create a copy or run a tool.

- The desktop, CLI and system preview hosts read the supplied file, a bounded
  window into its parent, or a lent stream. The reader retains the member
  offsets and headers. It never writes a TAR. The outer archive's usual
  rules still apply if a compressed parent must first supply a seekable entry.
- The parser accepts levels 0 through 3. It reads the methods of LHA, LArc and
  PMarc with delharc 0.8.0 and handles the LHD marker for directories and
  symbolic links. LHARK's own method has a decoder ported from
  [lhasa](../reference/lhasa.md). A file in LH2, LH3 or an unknown method is
  listed, and reading it names the method. A file of MacLHA is shown as its
  data fork with a `._` item for the rest
  ([#998](https://github.com/stokaro/arcforge/issues/998)). Self-extracting
  programs and writing LHA are outside this scope. [LHA archives](../lha.md)
  has the details.
- Decode DOS and Windows names as CP932 by default. Resolve backslashes after
  decoding so the second byte of 表 stays in the character. Preserve the name
  bytes for inspection and apply the shared extraction checks to the path.
- Opening checks every member's size and CRC-16. Test decodes the chosen
  members again. Each operation has its own read budget and cancellation
  token. A failed operation cannot finish as a verified stream.
- Finder can offer ArcForge in Open With for `.lzh`, `.lha`, `.lzs` and `.pma`. The
  app imports the existing type as an alternate viewer. The Quick Look
  extension and Explorer preview handler use the same reader and
  [preview cases](../../tests/fixtures/native-preview-corpus.json).
  ArcForge Unpacker Free leaves this dependency out.

[Reader tests](../../crates/core/src/archive/lha/tests.rs) use the
[libarchive fixtures](../../tests/fixtures/libarchive-lha/README.md) and the
[lhasa fixtures](../../tests/fixtures/lhasa-lha/README.md). Some of them
[compare ArcForge with libarchive](../../crates/core/src/archive/lha/tests/libarchive.rs)
where the system has `bsdtar`: names, sizes, link targets, data and damage.
The [native previews](../../screenshots/lha-preview/README.md) show how the
same names and damaged member appear in Quick Look and Explorer.
The separate sandboxed Mac App Store installation check remains in
[#6](https://github.com/stokaro/arcforge/issues/6).

<details>
<summary>The first decision and its evidence, December 17, 2026. None of it is in ArcForge now.</summary>

## What a helper is for

ArcForge reads its formats with its own Rust providers. A helper program
covers a format that has no native provider yet and that a common tool
already reads well. The first one is LHA (`.lzh`, `.lha`): old, still met in
Japanese and Amiga software, and read by libarchive on every system
ArcForge supports. ARJ has [a reader of its own](../arj.md).

A helper never becomes a dependency of anything else. ZIP and every native
format open without it. Where the program is missing, LHA is "unavailable
here" with the reason and what to install (exit code 13 in the CLI), and
the file itself is not judged.

## Backends compared

| | libarchive `bsdtar` | 7-Zip `7zz`/`7z` (full) | 7-Zip `7za`/`7zr` (reduced) |
| --- | --- | --- | --- |
| LHA | Reads `-lh0-`, `-lh5-`, `-lh6-`, `-lh7-`, header levels 0 to 3 | Reads LZH | Not included: `7zr` reads 7z and LZMA only, `7za` the common formats without LZH |
| Where it is | Part of macOS (`/usr/bin/bsdtar`) and Windows 10 1803 and later (`System32\tar.exe`); `libarchive-tools` (Debian, Ubuntu), `bsdtar` (Fedora), `libarchive` (Arch) | Installed by the user, under several names and versions | Installed by the user |
| Listing | Converts to a PAX TAR: entry boundaries, raw name bytes (`hdrcharset=BINARY`), link targets, modes, owners and times | `l -slt` text; 26.06 writes a newline in a name as `_`, so names are lossy | Same as the full build |
| Selecting one entry | Not needed: one pass gives every member | By name or wildcard only, no index | Same |
| License | BSD-2-Clause, not linked or shipped | LGPL with unRAR and BSD parts, not shipped | Same |

libarchive was chosen: it is already on the two desktop systems most users
have, its TAR output is a structured format ArcForge reads with its own
tested TAR provider, and it keeps every name exactly. 7-Zip's text listing
loses names and cannot address an entry by its index, so a name that
looks like an option or a wildcard could not be selected safely.
Neither program is linked into ArcForge or shipped with it.

## How an archive is read

1. **Find the program.** A fixed place for each system, never `PATH`:
   `/usr/bin/bsdtar` on macOS, `%SystemRoot%\System32\tar.exe` on Windows,
   `/usr/bin`, `/usr/local/bin` or `/bin` on Linux and the BSDs.
   `ARCFORGE_BSDTAR` may name another one by its full path.
2. **Check it once** while its path, size and modification time stay the
   same: `--version` must name libarchive 3.5.2 or later. Then a level-0
   LHA archive that ArcForge builds itself must come back as the expected
   PAX TAR, and extracting the same archive to standard output must give
   its bytes unchanged. That last check catches a program that writes its
   output in text mode.
3. **Convert.** `bsdtar -c -P -f - --format pax @-` reads the archive on
   standard input and writes a PAX TAR to standard output. The archive's
   bytes reach the program only through its standard input: no file name,
   and no option from the archive, is ever on its command line. ArcForge reads
   the stream as it passes to a private copy. It checks every header
   checksum, the size each member takes and the end marker, and computes
   the SHA-256 of the regular files' data in member order.
4. **Check.** Creating a TAR does not test the data: a member whose data
   fails its CRC-16 converts with exit status 0 and other bytes. So
   `bsdtar -x -O -P -f -` extracts every file of the same archive to
   standard output. libarchive checks each CRC-16 there, and the bytes
   must equal the converted files' data, by length and SHA-256.
5. **Open the copy** with the TAR reader. The listing, preview, hash and
   extraction use the shared TAR and placement code. The snapshot is
   read-only and shows LHA facts that ArcForge reads from the member
   headers itself: method, compressed size and header level. It also shows
   which program read the archive. It leaves out the copy's own TAR facts.

Either run fails the open when its exit status is not 0 or it reports
anything on standard error other than a name it could not convert, which
it keeps as raw bytes. A method libarchive does not decode, such as
`-lh1-`, is `Unsupported`. Damage is `InvalidArchive`.

## Limits and process control

- Each run is a new process group on Unix and a job object with
  kill-on-close and no window on Windows. Cancellation, the traversal's
  deadline, an output limit or an output pipe still open, with nothing on
  it, 500 ms after the program ends kill the whole tree, children
  included. A run that succeeds ends what the program left in its group,
  too. On Unix the program is reaped only after that, so its ID, which is
  also its group's, cannot pass to another process that a signal would
  then reach.
- On Unix the program's standard input is a stream socket, not a pipe. A
  write to a pipe whose reader ended raises SIGPIPE; Rust programs ignore
  it, but a C program that loads libarcforge keeps its default action,
  which would end that program when a cancel or a limit ends `bsdtar`
  while a write waits. A socket fails that write with `EPIPE`: std writes
  with `MSG_NOSIGNAL` on Linux, and the socket has `SO_NOSIGPIPE` on
  macOS.
- On Windows the program's standard input is a file: a second private copy,
  of the archive itself, under the same temporary-disk limit and free-space
  reserve, removed when the open ends. libarchive's ZIP reader seeks to the
  end of the input while libarchive tells formats apart. On a Windows pipe
  that seek does not fail, and what was already read is lost: `tar.exe`
  3.8.4 on Windows Server 2022 listed an LHA archive from `type x.lzh |
  tar -tf -` as empty with exit status 0, and the same file through
  `< x.lzh` correctly. TAR input is not affected, because libarchive skips
  the ZIP reader once it has recognized a TAR.
- The first check of a program runs without holding the cache's lock, so
  the list of files, which asks only what is known, never waits for it,
  and the Formats pane builds its full report on another thread.
- The environment is empty apart from `LC_ALL`, and `SystemRoot` and
  `windir` on Windows; the working folder is the program's own. `LC_ALL`
  is `C.UTF-8` on Linux, where libarchive converts names in a legacy code
  page to the PAX copy's UTF-8 only under a UTF-8 locale, and `C`
  elsewhere.
- The copy is written under the open's temporary-disk limit and its free
  space reserve. The extraction pass may write at most the copy's data
  plus one byte. The last 16 KiB of standard error are kept, and the
  check runs are bounded to 64 KiB.
- The threads that write and read own only their own ends. The run waits in
  20 ms steps that check cancellation and the deadline.
- LHA has no encryption, so no password ever reaches the program.

## Editions

The Mac App Store edition reads LHA too. It runs only macOS's own
`/usr/bin/bsdtar` and ignores `ARCFORGE_BSDTAR`, so it runs no program the
user installed and nothing it downloaded. Unpacker Free, which reads only
ZIP and `.tar.gz`, does not include the helper.

The App Sandbox allows this. A child process inherits the parent's
sandbox, and the helper gives `bsdtar` nothing but its standard input and
output: it opens no file, and the archive reaches it through its standard
input, a socket pair on macOS.
Evidence, macOS 27.2.1 arm64 with bsdtar 3.5.3 (libarchive 3.7.4): a probe
signed ad hoc with `com.apple.security.app-sandbox` and
`com.apple.security.files.user-selected.read-only`, whose `HOME` was its
container, started `/usr/bin/bsdtar` with `posix_spawn` and the two
argument lists the helper uses, its input a socket pair with
`SO_NOSIGPIPE` as the helper makes it (and, in a first run, a pipe). Both
runs exited with status 0 and nothing on standard error; the PAX TAR had
10,240 bytes and the extracted data the 138 bytes of
`test_read_format_lha_lh6.lzh`.

App Review guideline 2.5.2 says an app may not "download, install, or
execute code which introduces or changes features or functionality of the
app". It is aimed at code an app fetches or installs; `/usr/bin/bsdtar`
is part of macOS, signed by Apple and the same on every Mac. A reviewer
may still read the rule more widely, so this is a review risk, not a
settled answer. If review objects, the fallback is to leave LHA out of
that edition with an `is_sandboxed()` check in `helper/program.rs`, as an
earlier version of this change did. The App Store build has not run LHA in a
real sandboxed bundle yet; that is a task in #6 for the next App Store
acceptance run.

## Known limits

- Names follow libarchive's conversion: from code page 932 for an archive
  made on MS-DOS or Windows. On macOS and Linux other names stay as their
  bytes. ArcForge cannot read a name again in another encoding.
- On Windows, `tar.exe` gives names only in the system code page. An archive
  with other names, such as Japanese ones on an English system, does not
  open: libarchive 3.8.9 (Windows Server 2022 and 2025, Windows 11 on Arm)
  crashes while it copies such an entry. `LC_ALL`, `hdrcharset` and the
  reader's `lha:` options made no difference on these systems. ArcForge
  says that the file name is the likely cause. Reading LHA in ArcForge's own
  process removes this limit; that is a task in #6.
- libarchive refuses the older methods `-lh1-`, `-lh4-`, `-lzs-` and
  `-lz5-` and does not recognize PMarc archives.
- A file packed by MacLHA is stored as a MacBinary file. It is shown as that
  file, with the resource fork and the header still around the data, and
  without a notice.
- Test is not offered: opening already extracts every member and checks
  its CRC-16. A second libarchive pass for Test is a task in #6.
- A self-extracting LHA program is not recognized.
- Quick Look and File Explorer's preview pane do not show LHA: a preview
  writes no private copy and runs no other program. The Windows package
  leaves `.lzh` and `.lha` out of the preview handler and offers ArcForge
  in Open with for them. On macOS, `.lzh` has no system type, and the app
  declares the same types for Open With as Quick Look previews, so Finder
  does not list ArcForge in Open With for it yet; File > Open and dragging
  the file onto the window open it. Both are tasks in #6.
- Two members with one name collide on extraction, as in other formats
  with no rule for replacement.

## Evidence

- `crates/core/src/archive/helper/tests.rs` opens the libarchive LHA
  fixtures (levels 0 to 3, `-lh5-` to `-lh7-`, code page 932 names; see
  `tests/fixtures/libarchive-lha/README.md`) and compares names, sizes and
  data. It also covers damaged data, headers and truncation, the TAR
  reading, the program checks with stand-in programs, and runs that flood
  their output, hang, are canceled or leave a child holding the output.
- The conformance manifest runs `lha/header0.lzh` through detection,
  listing, metadata, reading and extraction. Its negative cases cover
  truncation, a damaged header, `../` and duplicate names with valid
  header checksums, an entry limit and `-lh1-`.
- CI sets `ARCFORGE_REQUIRE_BSDTAR=1` and runs the helper tests on all six
  release targets with the system's program.

</details>
