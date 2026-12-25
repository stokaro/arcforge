# LHA archives

LHA was the usual archive program in Japan and on the Amiga. Its `.lzh` and
`.lha` files, and the `.lzs` and `.pma` files of LArc and PMarc, have the same
headers. ArcForge opens them read-only
([#76](https://github.com/stokaro/arcforge/issues/76),
[#998](https://github.com/stokaro/arcforge/issues/998)). The desktop, the CLI
and the system previews use the same `lha-rs` provider. It needs no other
program, makes no temporary copy, and works the same on macOS, Windows and
Linux.

An archive is recognized by its first header: a method such as `-lh5-` at byte
2, and in header levels 0 to 2 the checksum of the header. The name does not
matter. The format ID is `lha`.

## Compression

| Method | Written by | Checked with |
| --- | --- | --- |
| `-lh0-`, `-lz4-`, `-pm0-` | stored | archives of LHA, LArc and PMarc |
| `-lh1-` | LHarc | one archive |
| `-lh4-` | LHA for Amiga | one archive |
| `-lh5-`, `-lh6-`, `-lh7-` | LHA | archives of LHA for UNIX |
| `-lhx-` | UNLHA32.DLL | one archive |
| `-lh7-` of LHARK | LHARK | one archive |
| `-lzs-` | early LArc | one archive that a script made and LHA for DOS reads |
| `-lz5-` | LArc | one archive |
| `-pm1-`, `-pm2-` | PMarc | one archive each |
| `-lh2-`, `-lh3-` | UNLHA32.DLL, on request | not read |

A file in a method that ArcForge does not read stays in the list. Opening it
names the method. The other files stay usable. The same is true for a method
that ArcForge does not know.

**LHARK** has its own method and calls it `-lh7-`, the name of another method
of LHA. Nothing in the header tells them apart for sure. The list takes a file
for one of LHARK when the header has level 1 and a space for the system, as
LHARK writes it, and Info shows `-lh7- (LHARK)` then. When the file is read,
its data decides: ArcForge decodes the start in both ways, and all of it when
both work, and compares the CRC-16.

## What is listed

- **Files, folders and links** under their stored names. Names of DOS and
  Windows programs are read as Japanese (code page 932). Names of other systems
  outside ASCII are read as UTF-8, or else as code page 437 until you choose
  another encoding.
- **Comments** of a file, in the same encoding as its name. Info also shows the
  header level, the mode and the owner numbers.

## Mac files

MacLHA packs each file as MacBinary, with both forks in it. ArcForge lists the
file with its data fork, and beside it `._` and the name for a resource fork or
Finder information, the same as for
[classic Mac files](mac-files.md#what-is-listed). Info shows the type, the
creator and the date of creation.

A file counts as one of MacLHA when all of this is true. Otherwise it is
listed as it is stored.

- The header says that a Mac program wrote it, or has level 0, where it cannot
  say so.
- The data starts with a MacBinary header, and that has the same name as the
  file has in the archive.
- The file has the two forks of that header and nothing else.

The names are read as Japanese when they have a character of two bytes in code
page 932, and as Mac OS Roman otherwise. This can be wrong for a name that has
two such bytes by chance; choose the encoding then. A `/` in a name is shown
as `:`, as macOS does.

The CRC-16 in the archive covers the header and both forks, not one of them.
So ArcForge decodes and checks the whole file whichever fork is read, and
shows the CRC-16 under **Packed as** and not as the checksum of a fork.

## Entries without a name

- A file without a name is listed as **Unnamed file**, the next one as
  **Unnamed file 2**, with a warning. It can be read and extracted like any
  other. lhasa leaves such a file out when it extracts.
- A folder without a name stands for the place the archive is extracted to. It
  is not listed, and a warning on the archive says how many there were. LHa for
  UNIX 1.14i writes such entries at header level 0.
- A path that starts with a separator loses it, with a warning. LHMelt and
  Tascal LHa write such paths.

## Self-extracting archives

A program with an LHA archive after it opens as the archive. Nothing in the
program is run. ArcForge reads the programs of DOS, Windows, CP/M, the Amiga,
the Atari ST and the X68000. Info shows **Self-extracting** and **Archive
starts at**. How the archive is found is in
[archives after a program](zip-browser.md#archives-after-a-program).

The 15 self-extracting files among lhasa's tests open, and so do those of LHA
2.13, LArc 3.33 and ZOO 2.10. lhasa 0.4.0 unpacks the same files, except for
two that Explzh wrote and that it cannot open. The file in those two has the
SHA-256 that it has in the others. The programs have no clear license, so they
are not in the repository, and the tests put the archives of the fixtures
after programs that are built there.

## Damage

- Opening an archive reads the headers only, so a large one opens fast
  ([#1061](https://github.com/stokaro/arcforge/issues/1061)). The checksums
  that the headers have are compared. Of a file that MacLHA may have packed,
  the first 128 bytes are decoded, which tell whether it has two forks.
- A file is decoded when it is read, tested or extracted, and its length and
  its CRC-16 are compared then. A damaged file does not stop the others: an
  extraction [leaves it out](zip-browser.md#damaged-files).
- A header that is damaged, or data that goes on past the end of the archive,
  ends the list there. A warning gives the place and the reason. What comes
  before it can be read. The archive does not open when its first header is
  damaged.
- A zero byte in place of a header ends an archive. When whole headers follow it,
  within 1 MiB, a warning gives the place of the first one, and the archive counts
  as not read to its end ([#1071](https://github.com/stokaro/arcforge/issues/1071)).
  Padding of `00` or `1A` bytes after the last file is no damage.
- An entry whose header contradicts itself is listed as damaged, such as a
  folder with data, or a link without a target. A link that is packed as a file
  is shown as that file, with a warning.
- A file that is not read is listed without a check, and **Test** says so.

## Limits

- ArcForge does not create LHA archives.
- Reading a file takes as much memory as the window of its method, at most
  512 KiB for `-lhx-`, and less than 100 KiB more.
- LHA has no encryption and no volumes.

## Tests

`tests/fixtures/libarchive-lha` has seven archives of libarchive's tests, and
`tests/fixtures/lhasa-lha` has 20 of lhasa's. The manifest of the second folder
has the checksums of what lhasa and unar extract, and the tests hold ArcForge
to them. Archives for damage, limits, Cancel and names, and Mac files with a
resource fork, are built by the tests in `crates/core/src/archive/lha/tests`.
No archive of MacLHA with a resource fork had a license that allows passing it
on. Three such archives were read for comparison and are not in the
repository.

On 2026-12-24 the 217 archives of lhasa's tests, without one of 4.7 GB, were
extracted with ArcForge and with lhasa 0.6.0. 198 gave the same. Of the other
19, seven had absolute paths, `..` or control characters in names, four have
two entries for one path, three had entries without a name, two are damaged,
and from three of MacLHA lhasa keeps the MacBinary header. ArcForge refused all
but the last three. It has since learned to read entries without a name and
paths that start with a separator, and lhasa's files are the same for those of
them that lhasa extracts.

The decoders come from the `delharc` crate and, for LHARK, from
[lhasa](reference/lhasa.md). The reasons for this reader are in
[its decision record](decisions/archive-helpers.md).
