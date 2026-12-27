# TAR archives

ArcForge reads, creates and edits TAR archives in the three common variants,
raw or inside one of the [compressed streams](streams.md) (#79). The
[decision note](decisions/tar-provider.md) records why ArcForge has its own
reader and writer. The provider is `tar-rs` in `crates/core/src/archive/tar`.

## Variants and identities

USTAR (`tar-ustar`), PAX (`tar-pax`) and GNU (`tar-gnu`) are separate format
identities in the registry. An archive is GNU when any member uses a GNU
extension (long names, old sparse maps, multivolume or other GNU types), PAX
when any member has PAX records or the archive has a global header, and
USTAR otherwise, Seventh Edition headers included; Info says when every
header is a V7 header.

Each identity states what it holds. USTAR holds names up to 255 bytes split
at a folder (100 without one), link targets up to 100 bytes, files under
8 GiB and modification times in whole seconds from 1970 to 2242. GNU holds
any name, link target and size through long-name and long-link records and
base-256 numbers, and times in whole seconds. PAX holds any name, link
target, size and time, to the nanosecond. The create policies and
support records of the three say so, and New Archive shows the chosen
variant's.

A new PAX archive gives a member an extended header only for what the
USTAR header cannot hold: a name that does not split into USTAR's 155-byte
prefix and 100-byte name or is not ASCII, a link target over 100 bytes or
not ASCII, a size of 8 GiB or more, or a time before 1970 or after 2242.
The first member always gets one, so the archive reads back as PAX and a
later rename can use PAX records. Modification times are whole seconds,
as GNU tar's default format and bsdtar store them; a member that has an
extended header keeps its time to the nanosecond in it, as bsdtar does.
A fraction of a second alone is not worth an extended header: it adds
1,024 bytes to every member, a third more for a tree of small files such as
the Rust source ([measurements](verification/ouch-comparison.md#tar-create)),
while GNU tar's default format, bsdtar and ZIP's extended timestamp keep
whole seconds.

Raw and compressed TAR share these identities. `notes.tar` and
`notes.tar.gz` holding the same members list the same entries with the same
IDs, and every command means the same in both; the compression is a fact of
the document, shown in Info. Each entry's codec is the stream's (`deflate`
for gzip) or `stored` for a raw TAR.

## Opening

A file opens as a TAR when its first 512 bytes are a TAR header with a valid
checksum. A compressed file opens as a TAR in one step when the first 512
bytes its stream decodes to are such a header: `.tar.gz`/`.tgz`,
`.tar.bz2`/`.tbz2`, `.tar.xz`/`.txz`, `.tar.zst`/`.tzst`,
`.tar.lz4`/`.tlz4`, `.tar.lzo`/`.tzo`, `.tar.lz`, `.tar.lzma`, `.tlz` for the
last two, `.tar.br`, `.tar.zz` and `.tar.Z`. A `.gz` or other stream that
holds anything else keeps opening as a stream with one file.

Detection offers both readings of a compressed TAR
([interpretations](architecture.md#sources-detection-and-nesting)): the TAR
(`tar-pax@0`, for example, named after the variant its first header shows)
opens by default, and the stream (`gzip@0`) is the alternative in Open As
and for `--open-as gzip`; `--open-as tar` names the TAR whatever its
variant. When the first block is a TAR header but the open
finds no complete member, the file opens as the stream with a warning that
says why. A TAR inside another archive, compressed or not, opens the same
way with the CLI's `--inner`, from a private copy of that one entry. The
desktop does not open an archive inside another one yet; that is planned in
[#54](https://github.com/stokaro/arcforge/issues/54), and the
[nested archive decision](decisions/nested-archives.md) measures a TAR.gz
opened this way.

Opening is work the user started, so it has no entry, metadata, read or
time limit (`ArchiveLimits::user_started()`). It reports through the shared
open progress, as ZIP and RAR do: while the headers are read, the members
found and how far into the file the reading has come (compressed bytes for
a compressed TAR, and apart from them the TAR bytes decoded, which have no
total: “3.0 MiB of 10.0 MiB · 45.0 MiB decoded”,
[#564](https://github.com/stokaro/arcforge/issues/564)); then the names,
while the listing is built. The same
pass over the members computes the archive's revision, so no pass without
reports follows the names ([#563](https://github.com/stokaro/arcforge/issues/563)). A report
follows every 64 KiB of the file or 1,024 members, and the status shows at
most one every 100 ms. Stop cancels it between members. A compressed TAR is
decoded to pass a member's data, so a large member is passed in steps of
1 MiB, with a report and a check for Stop after each; while the decoder
waits for the file, the open checks Stop every 20 ms, so a canceled open
returns even when a read of the file is blocked, and the decoder ends after
that read ([decision](decisions/open-progress.md)). A raw TAR is listed from its headers, seeking past each
member's data, apart from `._` members that start like AppleDouble, which
are read to check that they hold only macOS metadata
([AppleDouble](#macos-metadata-appledouble)). A compressed TAR is decoded once, start to end, keeping only
the member index and nothing decoded on disk. Explicit limits, as the CLI's
limit flags or a test set them, still apply.

PAX extended headers are read as they stream in, so a header of any size,
and any number of headers before a member, opens. A member keeps the last
value of each record ArcForge interprets (the later record wins, within a
header and across headers, as in libarchive; an empty value removes the
record). Other records keep their names for Info, the first 64 and a count
of the rest, and a digest that a save compares. Global records are kept
once, for the archive, and each member notes the global header that
applies to it.

What stays bounded:

- one interpreted PAX value or GNU long name: 16 MiB;
- a sparse map of any length: past 4096 segments the map moves to a file in
  a private folder of its own, kept like the member index's below and
  checked against the free-space reserve as it grows;
- the stream decoder's window or dictionary: what the data needs, while it
  fits in the memory available, as for any stream
  ([decision](decisions/decoder-memory.md)); an extraction or a test reads
  the headers of every part of the outer stream and checks the largest
  need before it creates anything; an automatic preview takes at most
  256 MiB;
- the member index in memory: the first 64 MiB of member records stay in
  memory and every later record goes to a file in a private folder of the
  process's ArcForge session, the recovery root that also holds temporary
  copies ([temporary work](architecture.md#temporary-work-and-crash-recovery)).
  Moving the records already held to the file as well stopped the listing
  for about 200 ms with nothing to report, so they stay (#563).
  The file is unlinked as soon as it is created on Unix and deleted when it
  is closed on Windows; the folder goes with the document. It is listed
  with the private copies, so the CLI removes it when Ctrl-C or SIGTERM
  ends it, before it removes its session folder. After a crash
  only the folder can remain, and the next start's scan offers to delete
  it. Only the place of each later record stays in memory. Writing it stops
  before it would use the volume's free-space reserve (256 MiB, or a
  twentieth of a volume under 5 GiB).

The open reports the bytes of the file it read (`bytes_read_opening`), which
a command charges to its read budget: the headers of a raw TAR, and every
compressed byte of a compressed TAR, with the start of the stream read again
for its facts. Decoded bytes are not counted. A snapshot opened through
detection also counts detection, which decodes the stream's first block
once more, and one inside another archive adds the enclosing opens and the
copy of its entry.

Background work keeps short budgets: automatic previews read within the
preview's read and time limits, and detection reads at most 512 decoded
bytes. A raw TAR seeks to the member. A preview of a member in a compressed
TAR decodes from the nearest [place to start](#places-to-start) before it.
So, as for a file in a solid RAR, the desktop offers Load Preview instead of
an automatic preview when the decoded bytes from there to the member are
over the preview output limit, or the compressed bytes, estimated from the
stream's ratio, are over the read limit (`preview_within`).

## Reading members

Preview, Hash, Test and Extract read members through one session. In a raw
TAR each member is a seek away. In a compressed TAR the stream is decoded
from its start, or from a [place near the member](#places-to-start); members
asked for in archive order are read in
one pass, and extraction stops after the last selected member, before the
rest of the stream. The decoded bytes passed to reach a member are reported
in 1 MiB steps, before any byte of the member: as decoded bytes of the
member's offset in a preview, and as bytes decoded and discarded in an
extraction, a test or the copy of a member opened as an archive (#564).

### Places to start

While the listing decodes a compressed TAR, it notes places where a decoder
can start later ([#955](https://github.com/stokaro/arcforge/issues/955)). A
file at the end of a large archive then needs only the data near it.

| Outer format | Places |
| --- | --- |
| gzip | between Deflate blocks, with the 32 KiB before them; each member |
| bzip2 | each block, at most 900 KB of data |
| XZ | each block |
| lzip | each member |
| Zstandard | each frame |
| LZ4 | each block, with the 64 KiB before it if the blocks are linked; each frame |
| lzop | each block |

- Some files have no such place inside: XZ from `xz -T1`, which writes one
  block (`xz` 5.4 and older do that by default), Zstandard from `zstd`, which
  writes one frame, and gzip from programs that write one Deflate block, such
  as zlib-ng at level 1. The other outer formats have none either. These
  archives are decoded from the start, as before.
- Places are at least 4 MiB of decoded data apart. When there are too many,
  every second one goes and the distance doubles, so gzip keeps at most 256
  windows and LZ4 at most 128 (8 MiB) for an archive of any size. They stay in memory with the
  document and are not written to the disk.
- A read passes over at most 16 MiB before it looks for a place. Members in
  archive order are still read in one pass.
- The header of a member is compared with the listing, as after any decode.
  If it differs behind a place, the read starts again from the first byte.
- The checksum of the stream covers data from before the place, so the
  listing also takes a CRC-32 of each member's data. A read that starts in
  the middle compares it and fails if the archive changed.
- Test, and an extraction that has to verify the whole stream, decode it from
  its start. `afc test` opens the archive only to test it, and the list needs
  the whole stream already. So when that decode compared the check of the
  stream, the test counts it and does not decode again
  ([#1118](https://github.com/stokaro/arcforge/issues/1118)). Test in the app
  reads the file again, because the archive can have been open for hours.
- bzip2 blocks decode on several processors, for the listing too. A block of
  more than 4 MiB, which only repeated data makes, is checked for its end
  there and decodes in order. All decoders together use at most 16 threads.

A TAR records no checksum of a member's data, so a preview is not reported
as CRC-checked and extraction reports members unverified. Test reads every
member, checks headers, sizes and sparse maps, and reads a compressed
stream to its end so the stream's own check covers the members. Hash gives
the SHA-256 of every member; for a raw or Brotli TAR, which records no check
of its data, the digest is marked unconfirmed and the CLI lists it with a
note. Filling the holes of a sparse member reports progress and stops when
canceled.

## Labels, volumes and empty archives

`tar --label` puts a name in front of the archive, without the mark that the
other headers of GNU tar have
([#1113](https://github.com/stokaro/arcforge/issues/1113)). Info shows it as
**Volume label**. It is no member.

`tar --multi-volume` cuts an archive into files. They open as one archive from any of
them. Nothing in them says how the others are called, so they are looked for by the
last number in the file name, in the folder of the opened file and through the same
resolver as the volumes of other formats: `backup-1.tar`, `backup-2.tar` or
`backup.tar.001`. Before `backup-10.tar` comes `backup-9.tar` or `backup-09.tar`. The
first one can lack the number, as the script in the manual of GNU tar names it:
`backup.tar`, `backup.tar-2`.

A file belongs to the set only when it goes on where the volume before it ends:

- Inside the data of a file, the next volume has a header that names the file. Its
  name, how much of it was written and how much is left have to agree.
- Between two members, GNU tar can name the next file instead. Its own header then
  has to follow. In front of a folder or a link there is no such header.
- Inside the records of a long name there is none either. The next header has to be
  where the records end.
- With a label, each volume has the same label with the next number.

A volume that starts with a whole member and has no label does not say which archive it
belongs to. It is read as the next one because of its name, and a warning says so. GNU
tar cannot tell either. When no volume of a row has a mark, the files are read as one
archive only when they have the sizes that GNU tar writes, multiples of 10,240 bytes,
and none but the last one has an end marker.

A set that lacks a volume is refused. The missing volume is named with exit code 17, and
`--sidecar NAME=PATH` gives it. A file that is not the next volume is named too. The
first volume alone, with no other beside it, is listed as what it is: a cut archive, or
one without an end marker. Many healthy archives have no end marker, so that is no
damage. A list and an extraction say that files are missing if the archive was cut off
or is one volume of a set. They also say so when a label like `Photos Volume 2` is on an
archive that is whole by itself.

An archive that starts and ends by itself needs no other file, so ArcForge does not look
for one. The last volume can be such an archive when it starts with a whole member and
has no label. On Linux and Windows it is still found by the number in its name. On macOS
a look into a folder can ask the user for access, so there it opens alone.

The volumes are joined in a private copy, so the archive is saved only as a new file.
[`research/tar-volumes/compare_volumes.py`](../research/tar-volumes/compare_volumes.py)
writes random sets with GNU tar and compares what both programs extract.

`tar -cf x.tar -T /dev/null` writes nothing but zeros. A file of zeros whose name
ends with `.tar`, or `.tar.gz` and the like, opens as an archive without members.

## Holes

A sparse file has parts that are zeros and take no room on the disk. An extraction
makes these holes again where the volume can have them: on APFS, and on ext4, Btrfs,
XFS, F2FS, bcachefs, tmpfs, overlayfs and ZFS on Linux. There the holes also do not
count for the free space that the extraction needs. The rule that 256 MiB stay free
is the same. On other volumes, such as FAT, exFAT, HFS+ and network volumes, and on
Windows, the zeros are written. A hard link that has to be written as a copy, the
export of one file and the copies for other programs have no holes.

## Extract All into a new folder

`afc extract ARCHIVE --output NEW` writes a whole TAR, raw or compressed
with any compression ArcForge reads, as the stream is read, without opening
the archive first (#871). A compressed TAR is then decoded once instead of
twice, once to list and once to write. Memory grows with the table of
output paths that the collision, replacement and link rules need, about
390 bytes a path, instead of with the listing: on a Linux laptop a TAR of
39,522 entries peaked at 31 MiB instead of 96 MiB, and a TAR.GZ of 2,487
entries at 18 MiB, near the process's own floor, instead of 21 MiB
([measurements](verification/ouch-comparison.md#extract-all-as-the-archive-is-read)).
`--verbose` notes that the archive was extracted as it was read.

The CLI takes this path only when nothing needs the listing: no `--entry`,
filter, `--inner`, `--dry-run`, `--scan-entries`, `--into`, `--flat`,
`--skip-empty-folders`, `--choice`, `--names stop`, `--metadata-revision`,
filename choice or profile, password option, `--max-read-bytes`, `--time-limit-seconds` or
action after the extraction; a preset that sets none of these is fine.
Every other extraction opens the archive as before, and so does a file the
streamed path does not take: a TAR after other bytes, a numbered part, a
file damaged before its first member is complete, or one whose first member
is refused, so the open's own error or diagnosis is what the user sees. The
desktop, the Midnight Commander helper, previews and the library keep the
opened archive: the desktop already has the listing open when Extract All
starts, and shows what it extracts.

Each member goes through the rules of an extraction from the opened archive
when it arrives: the path and filename policies, the depth and length
limits, the names of ArcForge's stages, collisions inside the new folder
(two spellings of one path, a path below a link or a file), the file kinds
that are skipped, the download mark and `--preserve-metadata`, which sets
each folder's time after its contents. A later member with the same path
replaces the earlier one, as `tar` does: once the later member passed these
checks, the earlier output is removed and reported `superseded`, as the
opened archive reports the earlier copy, and its bytes, warnings and
metadata leave the report with it. A later member that is refused leaves
the earlier one as it was. A hard link to a member already written is made
at once; symbolic links, and hard links to a later member, are made after
every other member with the same [link rules](#links-and-collisions). An
AppleDouble member after its item is applied at once; one before its item
waits, up to 64 MiB of them, and is applied when the item is written; one
whose item never comes is written as a file at the end, as the opened
archive writes it.

A member with a name that the folder cannot hold gets a
[new name](zip-browser.md#names-the-destination-cannot-use) when it arrives.
What comes later is not known, so the first member that wants a name gets
it, and a later one gets a number, also when the name is its own:
`a?.txt` followed by `a_.txt` becomes `a_.txt` and `a_ (1).txt` on Windows.
A member that replaces an earlier one with its path takes the name of that
one. The names given are a part of the table of output paths and count
toward its memory limit. The opened archive uses the same rule when all of
it goes into a new folder, so `--dry-run` and the desktop show and write
the same names.

Where the two extractions differ:

- A refusal stops the extraction at the member it concerns, with the error
  the opened archive gives before writing anything. The members before it
  stay written and are reported, as after any failure on the way
  ([outcomes](zip-browser.md#outcomes-and-cancellation)); an earlier member
  that the refused one would replace stays as it was. A refusal before
  anything was written leaves no folder: the archive is then opened and
  refused as usual. For a name that needs an encoding choice, the CLI opens
  the archive to name every such entry and the metadata revision a choice
  needs, and names the folder that holds what was written
  (`retained_output` in JSON). The command with the choice creates a new
  folder, so remove that one or choose another `--output` first.
- Nothing estimates the space up front. The opened archive refuses before
  writing when the recorded sizes would not leave the free-space reserve; a
  streamed extraction learns each size when its member arrives, so only the
  reserve check while writing stops it, with `insufficient_space` and no
  needed size.
- Damage before the first member is complete, in its header or in its
  data, leaves the file to the open, with nothing written: it handles it
  as [a damaged archive](#damaged-archives). Damage after a complete
  member, such as a truncated download or a damaged gzip trailer, ends
  both extractions as `completed` with the members before it, and both
  reports carry the same warning, which names the place and the reason,
  also in `archive_damage`. `afc extract` then ends with exit code 11
  (#1066). The opened archive also warns when it extracts a folder or what
  a filter takes, and not for members chosen one by one.
- A wrong checksum at the end of the compressed stream puts all members in
  doubt. The opened archive says so for every selection, also for members
  chosen one by one.
- A later member with the same path as an earlier one replaces it when it
  starts. When the archive is damaged inside the later member's data,
  neither is left, where the opened archive writes the earlier one.
- Progress counts entries and bytes written with no total.
- The report's metadata revision is the one an open of the same file gives
  when the stream was read to its end, and empty after a stop.
- Two cases of `._` members in an unusual order end differently: when a
  second member for the same item arrives after the first was applied, the
  first stays applied and the second is written as a file, where the opened
  archive pairs neither; and metadata applied to an item that a later member
  replaces goes with it.

Three of these are the owner's defaults of 2026-12-19, which can change:
after a refusal the members written before it stay and are reported, as
`tar` leaves them; the damage warning is in the report of both
extractions; and the peak of 30 MiB for the TAR of 39,522 entries is
accepted, so the table of output paths is not made smaller (31 MiB after
the review's fixes, most of the difference being pages of the program
file).

## Damaged archives

A TAR damaged after its first member, such as a truncated download, opens
with the members before the damage, as GNU tar and bsdtar list them, and a
warning that names the place and the reason. Editing is turned off, because
a save would lose what follows. Test reports the damage for the whole
archive and fails it; the members before the damage are tested as usual.
Extraction writes them, and its report says that
[more can be missing](zip-browser.md#damaged-files): the alert in the app
is **Some files may be missing**, and `afc extract` ends with exit code 11,
as GNU tar and bsdtar end with an error. When the checksum of the compressed
stream is wrong, any member can have wrong bytes, and the report says so. A TAR
without its two empty blocks is complete, and so is one that ends with less than
a block of `00` or `1A` bytes ([#1071](https://github.com/stokaro/arcforge/issues/1071)).
Damage in the first header leaves nothing that
says the file is a TAR: a raw file does not open, and a compressed stream
opens as one compressed file, with a warning.

## Metadata by operation

| Field | Info | Extract | Extract with metadata | Create | Save (rewrite) |
| --- | --- | --- | --- | --- | --- |
| Name (PAX path, GNU long name, USTAR prefix) | shown, with where it is stored | used through the shared name policy | same | PAX path record, GNU long name or USTAR prefix; USTAR refuses names over 255 bytes | copied; a renamed member gets new name records in the archive's own style |
| Modification time | shown, with its fraction | filesystem time | applied | whole seconds; PAX to the nanosecond in a member's extended header, where it has one; USTAR refuses times before 1970 or after 2242 | copied |
| Access and change times | shown | not applied | not applied | not stored | copied |
| Mode | shown | default output permissions | safe permission bits applied; setuid, setgid and sticky never | permission bits, at most 0777 | copied |
| Owner and group, names and IDs | shown | not applied | never applied | written as 0 without names | copied |
| Extended attributes and ACLs in PAX records | shown | not applied | never applied | not stored | copied |
| AppleDouble members (`._name`) | listed as members, with what each describes and holds | as chosen: applied as the metadata of the item they describe (macOS only, the default there), kept as `._` files, or left out (the default on Windows and Linux) ([macOS metadata](apple-double.md)) | same | not written | copied |
| Other PAX records | listed by key | not applied | not applied | not written | copied as they are |
| Sparse maps | shown | holes kept where the volume has them, else zeros | same | not written | copied |
| Volume label (`V`, `GNU.volume.label`) | shown in Info | not applied | not applied | not written | copied |
| Symbolic and hard links | shown | through the shared link policy | same | a symbolic link is stored as a link, never followed, with its target in the header, a PAX `linkpath` record or a GNU long-link record ([links in created archives](zip-browser.md#links-in-created-archives)); a hard-linked file is stored as a file under each name | copied; a hard link follows its renamed file |
| Devices and FIFOs | shown as not created | skipped and reported | skipped and reported | skipped in the review | copied |

Nothing privileged is ever applied: owners, groups, ACLs, extended
attributes from PAX records, devices, FIFOs and setuid, setgid and sticky
bits stay in the archive. Devices and FIFOs are never created. The macOS
metadata in AppleDouble members is the one kind of extended attribute
ArcForge applies, on macOS only, when **Apply to Files** is chosen, and
without the quarantine attribute, ACLs or attributes the system manages.

## macOS metadata (AppleDouble)

`tar` on macOS (bsdtar) stores the extended attributes, Finder info and
resource fork of each file and folder as an AppleDouble member, `._name`,
just before the member `name` it describes, and `._.` for the folder the
archive was made from. A `tar -x` on macOS applies them, and Finder's
Archive Utility shows no `._` files. `COPYFILE_DISABLE=1` makes macOS tar
leave them out.

These members follow the [macOS metadata contract](apple-double.md) that
every format shares: the same recognition, association and choice, **Archive >
macOS Metadata in Archives…** in the desktop and
`extract --apple-double apply|keep|skip` in the CLI. Two things are
particular to TAR:

- The listing reads each `._` member that starts with the AppleDouble
  header as it passes, since it reads the whole archive anyway, so a TAR's
  members are known as soon as it opens, and an extraction reads them only
  once.
- When `tar -r` appended a path again, only its latest member counts, both
  as an item and as a member.

`extract --dry-run` prints `macOS metadata PATH: apply to ITEM`,
`keep as file OUTPUT` or `leave out (REASON)` for each member, and the
report prints what was applied to which item, which file was kept and what
was left out. With `--json`, the preview and the report carry
`apple_double`: each member's `path`, the output it `describes` (empty for
the destination folder), and `action` (`apply`, `keep` with the path it is
`written` to, or `skip` with a `reason`) or `result` (`applied` with the
names `applied` and `not_applied`, `kept` with the path `written`, or
`skipped` with a `reason`).

This is a product decision (#494). Apply to Files matches Finder's Archive
Utility and macOS tar; Keep as ._ Files matches GNU tar and other tools
that do not know AppleDouble, for users who move the files on to another
Mac or keep them for a later copy; Leave Out keeps a folder free of files
that only macOS reads. Each keeps the rule that extraction never silently
renames or discards entries, because the review and the report name every
member and what happened to it. With Apply to Files and Leave Out, the
trailing dot of `._.` is accepted only for such a member
([path policy](zip-browser.md#preflight-and-destination)); any other name
the path policy refuses still stops the extraction before anything is
written, and nothing is written under a changed name.

## Links and collisions

Symbolic links, hard links and names that collide by case or Unicode
normalization go through the shared extraction policy, the same as for ZIP
and RAR ([link rules](zip-browser.md#links)): a symbolic link is created
only when its target stays inside the destination, after the files; a hard
link links to its file from the same extraction or is written as a copy;
nothing is written below a link, and no outside file is touched.

A hard link names the latest earlier member with its name or, when there is
none, the latest later one: GNU tar and bsdtar fail on such a link, and
ArcForge writes it after its file. A hard link may name another hard link.
A hard link to a symbolic link, which GNU tar stores for `ln sym hard` on
Linux, is extracted as a symbolic link with the same target, which is what
such a link is. A hard link to a folder, a device, itself or nothing in the
archive is listed with a warning and skipped with `link_unresolved`. A
member of a type that has nothing to create, such as a Solaris ACL (`A`), an
old names member (`N`) or a vendor type, is skipped with `unknown_type`, as devices and FIFOs are skipped with
`special_file`. When several hard links name a file the extraction leaves
out, the first is read from the archive and the others are made from it.
That first link is read where its file is in the archive, among the other
selected members, whether the links are stored before or after the file,
so a compressed TAR is decoded once.

A path that `tar -r` or `tar -u` appended again is extracted from its latest
member, as `tar -x` leaves it, and the earlier members with that path are
skipped with `superseded`. A folder that comes again is one folder, and is not
reported. Selecting one copy extracts that copy. Names that
differ only in case or Unicode normalization are still refused.

Member paths and replacements follow the shared rules as well
([preflight](zip-browser.md#preflight-and-destination),
[staging](zip-browser.md#restoring-extraction-metadata)): a member named like
one of ArcForge's extraction stages is refused before anything is written,
and on macOS and Linux a replacement in a folder that other accounts can
change is staged in a protected folder on the same mount, or blocked with
`stage_unavailable` when there is none. On a volume that keeps no owners, such
as exFAT, it waits in a hidden file beside the old one.

## Creating

New Archive and `create --format tar|tar.gz|tar.xz|...` write files,
folders and symbolic links in PAX (the default), GNU or USTAR, raw or in gzip, zlib, bzip2, XZ,
Zstandard, Brotli or lzip at the stream's levels. A new TAR has no write
limits unless the CLI's `--max-*` or `--time-limit-seconds` options set some:
it shows progress and Stop cancels it. The writer reads each file
again against the plan, stops before it would use the destination's
free-space reserve, and reads the stage back before publishing it: names, kinds, sizes,
link targets and the CRC-32 of each file's data, the end marker, no trailing
data and the stream's own check to its end. A canceled, failed or out-of-space
creation leaves no file.

A symbolic link is stored as a link with its target and is never followed:
the planner reads it without following it, and the writer reads it again
the same way just before its header and stops when it is no longer the
link of the review. A target that is absolute or leads out of the archive
is stored as tar stores it, with a warning, though ArcForge's own extraction
will not create it. USTAR refuses a target over 100 bytes; PAX and GNU store
any. [Links in created archives](zip-browser.md#links-in-created-archives)
has the rules and the reasons.

## Editing

Delete and rename are saved as a new file (Save As) or in place (Save),
through the same verified publication as ZIP and RAR. Each kept member's
header records and data are copied byte for byte as they are read, so a
header of any size is copied without holding it; the save checks each
copied header against the listing and refuses a source that changed. A
renamed member keeps every field but its name: the new name goes in its
header fields, or in a `path` record of its last extended header, the only
one GNU tar reads, with the old `path` records removed from the others; an
extended header past 16 MiB is rewritten through a file in a private folder
of the session. A deleted member's global headers stay, as the members
after it need them. Deleting a member that a kept hard link names, a file
or a symbolic link, before or after the link, is refused; a hard link to a
renamed file follows it. A rename that the archive's headers cannot hold is
refused before anything is written: a USTAR name over 255 bytes, a star name
over 231, a renamed file whose hard links would need a target over 100
bytes in USTAR or V7, or a non-ASCII name in an archive whose names are in
a legacy encoding (PAX archives store any name).

A compressed TAR must pass its stream's own check while it is copied, and
it is compressed again in the same format, keeping what the stream's first
header records where the writer can write it: the gzip header (name, time,
comment, extra field, operating-system byte, and the level its extra flags
name; the name and comment are copied from the source file as they are, at
any length), the zlib and bzip2 level, the XZ check type, and the LZMA2 or lzip
dictionary up to 8 MiB, the largest the writer uses. Every other recorded
property the save changes is listed in the review before the save, in the
desktop's save alert and in the CLI's `--dry-run` (text and JSON
`stream.changes`), and the desktop asks before saving: a gzip text flag
(FTEXT), a gzip header CRC-16, several gzip members, bzip2 or XZ streams
or Zstandard frames written as one, XZ blocks written as one, Zstandard
skippable frames, XZ filters other than LZMA2, a larger dictionary, a zlib window under 32 KiB, a
Zstandard content size, and a Zstandard window other than the writer's
128 KiB. A header the open could not read is a change too: the save cannot
keep what it does not know. The open reads a gzip header whole, however
long its name and comment are, showing progress and stopping at Cancel. A
first XZ block header in a later stream (after
an empty one), an XZ index over 1 MiB, and a first Zstandard frame after a
skippable frame, as pzstd writes, are listed as unknown. XZ, lzip and
Zstandard do not record their level, so the save uses
the format's default (XZ and lzip 6 with the source's dictionary, Zstandard
1). The stage is read back before
it is published: every copied member's header must equal the source's, every
renamed member must have its new name, every member must have the source's
fields with the same global records applied, and every member's data must
have the CRC-32 recorded while it was copied.

Editing is turned off, with the reason in Info and a warning, when a save
could not keep everything: damage, data after the archive's end marker or
after the compressed stream (zeros after the end marker are padding, however
long: an open reads the whole tail to tell), a stream ArcForge does not write (Unix
compress, LZMA alone), or a stream that records no check of its data
(Brotli). Adding files
to a TAR is not offered yet.

A save reports the entries it has written and then those it has read
back, with the TAR bytes before compression, in the desktop status line and
the CLI progress line ("Saving the archive… writing 1200 of 5000 entries,
12.3 MiB"). The source is checked as it is copied, so a TAR save has no
separate check step. Cancellation, a full disk or a source replaced before
publication leave the source unchanged and no stage behind. A save has no
limits unless the CLI's `--max-*` or `--time-limit-seconds` options set
some; the bytes read from the source and from the stage read back count as
archive reads, compressed bytes for a compressed TAR.

## Desktop and CLI

The desktop opens, browses, previews, extracts and tests a TAR like a ZIP or
RAR, and Save and Save As write edits. Save As suggests the source's own
suffix (`.tar.gz`, `.tgz`) and filters the native save panel by its last
part. New Archive chooses a TAR with Zstandard or gzip for **For Linux and
servers**, and lists TAR and TAR with each compression under **I choose the
format myself**. The level is on its page Compression, and the TAR format
(PAX, GNU, USTAR) under **Advanced** there. The CLI's
`list`, `info`, `test`, `hash`, `extract`, `delete`, `rename` and `create --format tar...` (with `--tar-format` and `--level`)
use the same operations.

## Measurements

Release CLI built from commit `a53e73af`, in a Debian bookworm container
(Rust 1.100.1, limited to 6 CPUs) on a 6-core Intel Xeon E-2276G with
15 GiB of memory and a Linux 7.0 kernel, 2026-12-04. The archive came from
Python's `tarfile` through `gzip -6`: 300,000 small files, one 512 MiB file
of text, then 300,000 more small files. It is 232,627,521 bytes compressed
and 1,151,272,960 bytes decoded, with 600,001 members (a USTAR archive,
since no member needed PAX records). Each command opens the archive
itself, so both extractions include a full listing. Each command ran four
times; the table gives the median wall time and the range. Peak memory
varied by less than 2 MiB. Disk writes are the process's
`File system outputs` from `/usr/bin/time -v`, less its standard output.

| Command | Wall time | Peak memory | Bytes decoded | Temporary disk |
| --- | --- | --- | --- | --- |
| `list --csv` | 11.5 s (10.9 to 12.0) | 621 MiB | 1,151,272,960 (one pass) | 437 MB index file |
| `extract --entry` the first member after the 512 MiB file | 13.3 s (13.0 to 13.8) | 621 MiB | listing, then 844,072,448 to the end of the member | 437 MB index file |
| `extract --entry` the last member | 13.3 s (12.5 to 13.8) | 621 MiB | listing, then the whole stream | 437 MB index file |

The member index went past 64 MiB and was kept in its temporary file
(about 730 bytes a member). These numbers predate #563: the first 64 MiB of
records now stay in memory, so the peak can be up to 64 MiB higher, and
the open no longer copies those records to the file. Nothing decoded was written to disk; the only
other output was the extracted file. Most of the peak memory is the
document's entry list, which every format keeps in memory (about 1 KB an
entry for 600,001 entries), not the TAR index.
