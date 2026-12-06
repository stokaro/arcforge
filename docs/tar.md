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
at a folder (100 without one), files under 8 GiB and modification times in
whole seconds from 1970 to 2242. GNU holds any name and size through
long-name records and base-256 numbers, and times in whole seconds. PAX
holds any name, size and time, to the nanosecond. The create policies and
support records of the three say so, and New Archive shows the chosen
variant's.

Raw and compressed TAR share these identities. `notes.tar` and
`notes.tar.gz` holding the same members list the same entries with the same
IDs, and every command means the same in both; the compression is a fact of
the document, shown in Info. Each entry's codec is the stream's (`deflate`
for gzip) or `stored` for a raw TAR.

## Opening

A file opens as a TAR when its first 512 bytes are a TAR header with a valid
checksum. A compressed file opens as a TAR in one step when the first 512
bytes its stream decodes to are such a header: `.tar.gz`/`.tgz`,
`.tar.bz2`/`.tbz2`, `.tar.xz`/`.txz`, `.tar.zst`/`.tzst`, `.tar.lz`,
`.tar.lzma`, `.tar.br`, `.tar.zz` and `.tar.Z`. A `.gz` or other stream that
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
a compressed TAR); then the names, while the listing is built. The same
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
- the stream decoder's window or dictionary: 256 MiB, as for any stream;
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
TAR decodes everything before it, so, as for a file in a solid RAR, the
desktop offers Load Preview instead of an automatic preview when the
decoded bytes before the member are over the preview output limit, or the
compressed bytes to its end, estimated from the stream's ratio, are over the
read limit (`preview_within`).

## Reading members

Preview, Hash, Test and Extract read members through one session. In a raw
TAR each member is a seek away. In a compressed TAR the stream is decoded
from its start to the member; members asked for in archive order are read in
one pass, and extraction stops after the last selected member, before the
rest of the stream.

A TAR records no checksum of a member's data, so a preview is not reported
as CRC-checked and extraction reports members unverified. Test reads every
member, checks headers, sizes and sparse maps, and reads a compressed
stream to its end so the stream's own check covers the members. Hash gives
the SHA-256 of every member; for a raw or Brotli TAR, which records no check
of its data, the digest is marked unconfirmed and the CLI lists it with a
note. Filling the holes of a sparse member reports progress and stops when
canceled.

## Damaged archives

A TAR damaged after its first member, such as a truncated download, opens
with the members before the damage, as GNU tar and bsdtar list them, and a
warning that names the place and the reason. Editing is turned off, because
a save would lose what follows. Test reports the damage for the whole
archive and fails it; the members before the damage are tested as usual,
and extraction writes them. Damage in the first header leaves nothing that
says the file is a TAR: a raw file does not open, and a compressed stream
opens as one compressed file, with a warning.

## Metadata by operation

| Field | Info | Extract | Extract with metadata | Create | Save (rewrite) |
| --- | --- | --- | --- | --- | --- |
| Name (PAX path, GNU long name, USTAR prefix) | shown, with where it is stored | used through the shared name policy | same | PAX path record, GNU long name or USTAR prefix; USTAR refuses names over 255 bytes | copied; a renamed member gets new name records in the archive's own style |
| Modification time | shown, with its fraction | filesystem time | applied | PAX to the nanosecond; USTAR and GNU whole seconds; USTAR refuses times before 1970 or after 2242 | copied |
| Access and change times | shown | not applied | not applied | not stored | copied |
| Mode | shown | default output permissions | safe permission bits applied; setuid, setgid and sticky never | permission bits, at most 0777 | copied |
| Owner and group, names and IDs | shown | not applied | never applied | written as 0 without names | copied |
| Extended attributes and ACLs in PAX records | shown | not applied | never applied | not stored | copied |
| AppleDouble members (`._name`) | listed as members | as chosen: applied as the metadata of the item they describe (macOS only, the default there), kept as `._` files, or left out (the default on Windows and Linux) ([macOS metadata](#macos-metadata-appledouble)) | same | not written | copied |
| Other PAX records | listed by key | not applied | not applied | not written | copied as they are |
| Sparse maps | shown | holes written as zeros | same | not written | copied |
| Symbolic and hard links | shown | through the shared link policy | same | skipped in the review | copied; a hard link follows its renamed file |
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

A member is AppleDouble when it is a regular file whose name is `._` and
the name of another member in the same folder, or `._.` (`folder/._.` for
`folder`), and whose data, at most 32 MiB, is AppleDouble version 2 that
holds only metadata. The listing reads each `._` member that starts with
the AppleDouble header to check this, with the test that
[portable cleanup](zip-browser.md#portable-cleanup) uses and one more: no
data fork and no record of unknown kind, no records that overlap, nothing
but zero padding between or after the records, and inside the Finder info
record nothing that its attributes do not account for. Anything else named
`._…` may be a user's file that starts like AppleDouble: it is an ordinary
file on every system and is extracted with every byte, or, as `._.`, is
refused by the path policy like any name that ends in a dot. A member is
never applied in part and its other bytes dropped.

What extraction does with these members is a setting, **File > macOS
Metadata in TAR…** in the desktop (Windows: "macOS metadata in TAR…") and
`extract --apple-double apply|keep|skip` in the CLI. It applies to every
recognized member of the extraction; a `._` file that is not recognized is
an ordinary file whatever the setting.

| Choice | CLI | Systems | Default | What happens to each member |
| --- | --- | --- | --- | --- |
| Apply to Files | `apply` | macOS | macOS | set as the metadata of the file or folder it describes; no `._` file is written |
| Keep as ._ Files | `keep` | every system | none | written as an ordinary file with its exact bytes |
| Leave Out | `skip` | every system | Windows and Linux | neither applied nor written |

Windows and Linux store no macOS metadata, so they do not offer Apply to
Files: the desktop alert has two choices there, and the CLI refuses
`--apple-double apply` with a usage error (exit status 2). A choice saved on
a Mac that the system does not offer falls back to the system's default.
The desktop alert states the current choice and makes it the default
button; Cancel keeps it. The choice is saved with the other settings, like
the ZIP write limits profile, and Reset Settings returns it to the
system's default.

With **Apply to Files** or **Leave Out**, a member is not written as a file,
and it is not an output: it takes no part in the placement, the name
collision checks or the list of existing items, and selecting only a member
writes nothing. With **Keep as ._ Files**, each member is an output like
any other file: it goes through the same path policy, name collision
checks, placement (so `._name` beside the archive's one folder means the
archive has more than one item at the top), conflict choices and **Keep
both** names, and its bytes are written unchanged. `._.` cannot be written,
because the path policy refuses a name that ends in a dot, so it is listed as
left out (`trailing_dot`) and the rest of the extraction goes on.

What happens to each member is listed in the review and in the report:

- With Apply to Files, the extended attributes, the Finder info
  (`com.apple.FinderInfo`) and the resource fork (`com.apple.ResourceFork`,
  files only) are set on the file or folder the extraction writes, through
  the open file before its mode is restored and before a replacement takes
  the old name. A member stored after its item is applied to the item
  written earlier, reopened without following links and checked to be the
  same file or folder. The quarantine attribute is never applied: the
  download mark comes only from the archive file. ACLs
  (`com.apple.acl.text`) and attributes the system manages
  (`com.apple.provenance`, `com.apple.rootless`, `com.apple.macl`) are
  listed as not applied.
- With Apply to Files, an item the extraction does not write keeps its own
  metadata: a skipped file, a folder merged with one that exists, and the
  folder chosen for **Directly in** (`existed`, `not_written`). A **Keep
  both** copy gets the archive's metadata. A member whose item is not
  selected, or a folder's member when the archive's folders are left out,
  is `not_extracted`; a member of a link or special file is
  `not_a_file_or_folder`. Records macOS keeps no attribute for, such as a
  comment or file dates, are listed as not applied. A member that would
  make the members waiting for their items exceed 64 MiB is left out as
  `too_large`. A member that no longer reads as metadata when it is
  extracted, because the archive changed after it was opened, is left out as
  `malformed` with a warning, and the extraction goes on.
- With Keep as ._ Files, each member is `kept` with the path it was written
  to, a **Keep both** name included. A member whose file is not written,
  because it was skipped for what exists, not selected or the extraction
  stopped first, is `file_not_written`; `._.` is `trailing_dot`.
- With Leave Out, every member is `left_out`, unread.

`extract --dry-run` prints `macOS metadata PATH: apply to ITEM`,
`keep as file OUTPUT` or `leave out (REASON)` for each member, and the
report prints what was applied to which item, which file was kept and what
was left out. With `--json`, the preview and the report carry
`apple_double`: each member's `path`, the output it `describes` (empty for
the destination folder), and `action` (`apply`, `keep` with the path it is
`written` to, or `skip` with a `reason`) or `result` (`applied` with the
names `applied` and `not_applied`, `kept` with the path `written`, or
`skipped` with a `reason`). In the desktop, the metadata review and the
finished extraction sheet say how many members were applied, kept or left
out and why, and the review of a TAR with such members names the choice
that applies and the menu item that changes it.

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
member of a type that has nothing to create, such as a Solaris ACL (`A`), a
GNU multi-volume continuation (`M`) or old names member (`N`), or a vendor
type, is skipped with `unknown_type`, as devices and FIFOs are skipped with
`special_file`. When several hard links name a file the extraction leaves
out, the first is read from the archive and the others are made from it.
That first link is read where its file is in the archive, among the other
selected members, whether the links are stored before or after the file,
so a compressed TAR is decoded once.

A path that `tar -r` or `tar -u` appended again is extracted from its latest
member, as `tar -x` leaves it, and the earlier members with that path are
skipped with `superseded`. Selecting one copy extracts that copy. Names that
differ only in case or Unicode normalization are still refused.

Member paths and replacements follow the shared rules as well
([preflight](zip-browser.md#preflight-and-destination),
[staging](zip-browser.md#restoring-extraction-metadata)): a member named like
one of ArcForge's extraction stages is refused before anything is written,
and on macOS and Linux a replacement in a folder that other accounts can
change is staged in a protected folder on the same mount, or blocked with
`stage_unavailable` when there is none.

## Creating

New Archive and `create --format tar|tar.gz|tar.xz|...` write files and
folders in PAX (the default), GNU or USTAR, raw or in gzip, zlib, bzip2, XZ,
Zstandard, Brotli or lzip at the stream's levels. A new TAR has no write
limits unless the CLI's `--max-*` or `--time-limit-seconds` options set some:
it shows progress and Stop cancels it. The writer reads each file
again against the plan, stops before it would use the destination's
free-space reserve, and reads the stage back before publishing it: names, kinds, sizes
and the CRC-32 of each file's data, the end marker, no trailing data and the
stream's own check to its end. A canceled, failed or out-of-space creation
leaves no file.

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
name), the zlib and bzip2 level, the XZ check type, and the LZMA2 or lzip
dictionary up to 8 MiB, the largest the writer uses. Every other recorded
property the save changes is listed in the review before the save, in the
desktop's save alert and in the CLI's `--dry-run` (text and JSON
`stream.changes`), and the desktop asks before saving: a gzip text flag
(FTEXT), a gzip header CRC-16 or a header text over 1024 bytes, several gzip members, bzip2 or XZ streams
or Zstandard frames written as one, XZ blocks written as one, Zstandard
skippable frames, XZ filters other than LZMA2, a larger dictionary, a zlib window under 32 KiB, a
Zstandard content size, and a Zstandard window other than the writer's
128 KiB. A header the open could not read is a change too: the save cannot
keep what it does not know. A gzip header whose name or comment runs past
the first 70 KB the open reads is read whole once the open has decoded the
stream, so the save keeps its extra field and time. A first XZ block header in a later stream (after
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
after the compressed stream, a stream ArcForge does not write (Unix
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
part. New Archive lists TAR archive and TAR archive with each compression in
the save panel's file types (#502), then asks for the TAR Format (PAX, GNU,
USTAR) and, for a compressed TAR, the level in native alerts; **Options…**
in the review asks for them again. The CLI's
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
