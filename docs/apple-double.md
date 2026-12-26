# macOS metadata in archives (AppleDouble)

macOS keeps the extended attributes, Finder info and resource fork of a
file or folder outside its data. When a tool stores the item somewhere
that cannot hold them, it writes them to an AppleDouble file, `._name`,
next to the item. ArcForge reads, associates, inspects and extracts these
files the same way in every format it opens: ZIP and ZIP64, 7z, RAR, and
TAR raw or compressed (#494, #553).

| Who wrote the archive | Where the AppleDouble files are |
| --- | --- |
| macOS `tar` (bsdtar) | `folder/._name` just before `folder/name`, and `._.` for the folder the archive was made from ([TAR](tar.md#macos-metadata-appledouble)) |
| Finder's Compress, `ditto -c -k --sequesterRsrc` | `__MACOSX/folder/._name` for `folder/name`, after the items |
| `ditto -c -k` | `folder/._name` beside `folder/name`, after the item |
| Any tool, after a copy to a volume without extended attributes (FAT, exFAT, SMB) | `folder/._name` beside `folder/name`, in any order |

The layout is [RFC 1740](https://www.rfc-editor.org/rfc/rfc1740) version 2,
with the extended attributes after the Finder info under the `ATTR` header
that Apple's copyfile writes.

## Names propose, bytes decide

A member is an AppleDouble file only when all of these hold:

- It is a regular file, not a folder, link or special file, and its name
  passed the [filename policy](zip-browser.md#filename-policy-and-metadata-revisions) as resolved.
- Its last name is `._` and at least one more character. `folder/._name`
  describes `folder/name`; `folder/._.` describes `folder`, and `._.` at the
  top the folder the archive was made from.
- When its path starts with a top-level `__MACOSX/`, that folder is taken
  off first: `__MACOSX/Notes/._a.txt` describes `Notes/a.txt`. A folder
  named `__MACOSX` anywhere else is an ordinary folder.
- Its data, at most 32 MiB, is AppleDouble version 2 that holds only
  metadata, as [portable cleanup](zip-browser.md#portable-cleanup) tests it,
  and more: no data fork, no record of unknown kind, no records that
  overlap, nothing but zero padding between or after the records, and
  inside the Finder info record nothing its attributes do not account for.

Names match byte for byte after the provider decoded them, so case and
Unicode normalization must agree, as they do when one file system wrote
both. When a later entry replaces an earlier one with the same path (a TAR
that `tar -r` appended to), only the latest counts.

A member that passes is associated with what it describes only when that is
clear:

| The archive has | The member is | Extraction |
| --- | --- | --- |
| exactly one entry with the described path, and no other member for it | the metadata of that entry | applies, keeps or leaves it out as chosen |
| `._.` at the top, and no other such member | the metadata of the extraction's folder | the same; with **Directly in** the folder exists, so it keeps its own metadata |
| no entry for the path, but items inside it | the metadata of a folder without an entry of its own | an ordinary file |
| nothing at that path | an orphan: "No matching item" | an ordinary file |
| two entries with the path, or two members for it, such as `Notes/._a.txt` and `__MACOSX/Notes/._a.txt` | ambiguous | each is an ordinary file |

A name prefix, a `__MACOSX` folder or a size alone never makes metadata.
Every `._` file that fails a test, cannot be read or is not associated is an
ordinary file on every system and under every choice: it is extracted with
every byte, previewed and exported like any file, and never hidden or
dropped. `._.` cannot be written as a file, because the path policy refuses
a name that ends in a dot; it is then listed as not written
(`trailing_dot`).

## When members are read

A TAR is read start to end to list it, so it checks each `._` member that
starts with the AppleDouble header as it passes. ZIP, ZIP64, 7z and RAR
list their entries without reading data; their members are read when
something needs them:

- An extraction that applies or leaves out macOS metadata reads the members
  of its selection first, in one pass through the archive's normal stream:
  the same password, integrity checks, read and time limits, Cancel and
  source identity check as the extraction. In a solid 7z block or a solid
  RAR that pass is the start of the extraction, and the stream is decoded
  once; see [Solid archives](#solid-archives). The review and the
  extraction show the pass as **Reading macOS metadata**, with the `._`
  files read and the bytes decoded, in the desktop's sheet and on the CLI's
  progress line, and Cancel stops it before anything is written.
- [Ask](#ask) reads the members that the default of the system would read.
- Keep as ._ Files reads no member first: it writes each one with its exact
  bytes whatever they hold, so a member of an item is listed as kept by its
  name. Only `._.` is read, as no file may have that name: metadata there
  is left out (`trailing_dot`), and anything else is refused by the path
  policy like any other name that ends in a dot.
- The inspector reads the member it shows, and the member of the item it
  shows: a member of at most 1 MiB that an automatic preview could read
  within its budget at once, a larger one when Read Metadata is chosen,
  with progress and Cancel. See [the inspector](#the-inspector).
- `afc info --entry ID` reads the selected members and those that
  describe the selected entries.

What a read finds stays with the open document, so a later extraction, the
Kind column and `info` do not read the member again. The document keeps
what the member holds, not its bytes: the inspector reads the bytes to
show them, once for each member while the document is open, and so does
an extraction that applies them. Only a result a later read would repeat
is kept:

- An encrypted member waits for the password and is listed as locked; a
  missing or wrong password never makes it metadata.
- A member whose checksum or decoding fails is unreadable and an ordinary
  file. So is one the archive's format provider cannot read at all, such as
  a member stored with a compression method ArcForge does not decode or one
  that continues in a volume the archive was not opened with; it is not
  part of the pass.
- With Apply, a selected item whose member is unreadable is extracted
  without that metadata, as with Leave Out, and the review and the report
  warn: "The macOS metadata of … in … is not applied", with the reason. A
  member that was itself selected, or every member under Extract All, is
  extracted as an ordinary file and fails like any other file that cannot
  be read.
- A canceled pass, an archive that changed on disk or any failure keeps
  nothing, and the extraction stops before it writes anything.

### Solid archives

In a solid 7z block or a solid RAR, a member stored after a large file is
reached only by decoding that file, and an extraction that read its
members in a pass of its own decoded the stream up to the last member
twice. The owner decided on 2026-12-06 (#578) that the read keeps its
decoder open instead:

- The read keeps its decoder when the extraction would decode again
  something the read decodes: a solid block holds a member and, stored
  before it, other data, selected or not, and the extraction reads
  something else of that block (under Apply, the member itself too). A
  selected file after the members is then read from where the read
  stopped. When the members cost only their own bytes, they are read in
  a pass of their own as before.
- The read goes through the extraction's own stream and stops after the
  last member it needs. Each selected file decoded on the way is written
  to a stage, `.arcforge-spool-…`, on the destination's volume. A RAR
  hard link or file copy is not staged: the extraction makes it from the
  file it names, as it always does. On macOS
  and Linux the stage is in a protected folder on that volume, as the
  extraction's other stages are, and never in the destination itself. On
  Windows it is a hidden folder in the folder a new destination is made
  in, or in the existing folder the extraction writes into, and its files
  are open for exclusive writing and renaming, as a replacement's copy is;
  no other program can rename or delete the folder while it is in use.
  The read starts only when the files it stages fit on the volume above
  the 256 MiB free-space reserve, and keeps the reserve while it writes.
  It has the extraction's password, checks, progress, Cancel and decoder
  memory bound, with no size or time limit.
- The plan is made after the read, from what the members hold, and checked
  before anything visible is written, as before. The review, the report
  and the files written, with their metadata, are the same as with a pass
  of its own.
- When the extraction goes on, the source is checked again, and each
  staged file is moved into place by rename with the plan's conflict
  choice: Replace, Keep Both or Skip. A renamed file keeps the
  permissions it got in the stage, so it is renamed only where that
  gives it what a file created in its folder gets: on Linux the same
  group, default ACL, fscrypt policy and project quota inheritance, on
  macOS the same group (the folder's inherited ACL is applied before the
  rename), and on Windows the same access entries and integrity label
  passed to files and the same encryption and compression. On Windows a
  staged file gets the download mark through its path in the stage
  before it is renamed. The extraction then continues from the same
  point of the stream.
- A staged file is never copied into place by design. A copy needs room
  for the file twice, as the staged file stays until the copy is
  written, so the free-space check before anything is written would have
  to count every staged file again. Before the extraction goes on, each
  staged file's folder, or the nearest of its folders that exists, is
  checked as above. If any would not take a rename, as a folder in `/tmp`
  on macOS, whose group (wheel) a stage cannot take, or on Windows a
  folder with access entries of its own, the read lets go of its stage
  and the extraction decodes from the start, as before #578. On macOS
  and Linux no stage is made at all for a destination whose group or
  default ACL a stage cannot take. A copy is left only for a folder that
  changes after that check, or a rename the system refuses although the
  check passed (Linux refuses one into a folder with another fscrypt
  policy or project quota ID, which a folder's flags do not show); the
  copy is checked against what was decoded, and the extraction keeps the
  free-space reserve while it writes it, as it does for every file.
- The free-space check before anything is written counts a staged file
  as written only when it is moved into place, and a staged file that the
  extraction does not read, such as one the conflict choices skip, is
  deleted at once.
- Cancel at the review, a failure before the review, or an archive that
  changed on disk removes the stage and leaves the destination as it
  was. So does a decoder that needs more memory than the extraction may
  give it, which ends the read before the plan is made; the desktop then
  asks for the memory, as for any extraction, and starts the extraction
  again. A failure after the review, while files are written, ends the
  extraction as any failure does: the files written before it stay, and
  the stage is removed with what it still holds. Quitting while the list
  of items that already exist waits ends the job as Cancel there does,
  and the window closes once the job has removed its stage. A stage
  that a run left when it ended is removed with its files by the next run
  that stages in the same folder: on Unix when its lock is free, on
  Windows when no program holds it or its files open.
- The desktop asks the review in the job that holds the decoder. The list
  of items that already exist and the metadata review answer that job,
  and Extract goes on from the held stream; Back, Cancel and Escape end it
  with nothing written. The workspace starts nothing else while the job
  waits. The question of [Ask](#ask) waits in the same way, and every
  answer goes on from the held stream. Later options that change the
  destination, the placement or the macOS metadata choice let the held read
  go, and the extraction starts over.
  The CLI does not wait for a review, so `extract` without `--dry-run`
  decodes once too; `--dry-run` reads the members in a pass of its own.
- When no stage can be made (on Unix it needs a protected folder on the
  destination's volume, and a volume that keeps no owners and permissions,
  such as exFAT, has none), when the staged files would not fit, or when
  the read meets an error that the extraction reports for one entry, such
  as a damaged file, the members are read in a pass of their own as
  before, and the extraction reports that entry as it always did.

The costs are the decoder's dictionary, held in memory while the review is
open, and the staged files' space on the destination's volume until they
are moved into place. The memory a decoder takes is checked before it
starts, during the read, so a review never holds a decoder past the bound;
the desktop's memory question comes only after a job has ended, and no
job waits on a review then.

Measured on macOS 27.2.1 (Apple M3 Pro) with release builds of
`afc extract` into a new folder, for a 256 MiB text file followed
by one `._` member: a solid 7z made by 7-Zip (LZMA2, level 5) and a solid
RAR 5 made by ArcForge. Each case ran 10 times, interleaved with the
others and with a build of the commit before this change. Other builds
kept the machine's load average between 28 and 46, so single runs were
up to several times slower; the table gives the median and, in
parentheses, the range in seconds.

| Archive, build | Leave Out | Apply to Files | Keep as ._ Files |
| --- | --- | --- | --- |
| solid 7z, before | 5.45 (5.16 to 6.83) | 5.76 (5.18 to 17.34) | 2.92 (2.64 to 6.54) |
| solid 7z, now | 2.95 (2.68 to 12.96) | 2.83 (2.72 to 6.26) | 2.86 (2.67 to 3.72) |
| solid RAR 5, before | 0.64 (0.57 to 2.44) | 0.65 (0.59 to 2.16) | 0.34 (0.30 to 1.70) |
| solid RAR 5, now | 0.38 (0.33 to 0.63) | 0.35 (0.32 to 0.65) | 0.33 (0.30 to 0.53) |

The destination folder had the user's group, so the staged file was moved
into place. An earlier build copied the staged file into a folder under
`/tmp` instead (5 runs): the solid 7z took 3.32 (3.12 to 4.10) with Leave
Out and 3.18 (3.08 to 4.28) with Apply, against 2.92 (2.80 to 3.04) with
Keep, and the solid RAR 5 took 0.75 (0.66 to 0.88) and 0.73 (0.65 to
0.90) against 0.41 (0.32 to 0.43). A copy saved little over the second
decode for 7z and cost more for this RAR, and it needed room for the file
twice, which a 10 GB file on a volume with 15 GB free does not have. Such
a destination is now decoded twice, as before. Windows renames the staged
files as macOS and Linux do; it was not measured.

A TAR has no second pass, as its listing read the members.

## Extraction choice

What extraction does with associated members is one setting for every
format, **Archive > macOS Metadata in Archives…** in the desktop (Windows:
"macOS metadata in archives…") and `extract --apple-double apply|keep|skip`
in the CLI. It was **macOS Metadata in TAR…** while it covered only TAR;
the choice saved then carries over unchanged. Settings > Extracting has the
same setting, and so does a [preset](presets.md) for extraction.

| Choice | CLI | Systems | Default | What happens to each member |
| --- | --- | --- | --- | --- |
| Ask | none | every system | none | you choose for each extraction, see [Ask](#ask) |
| Apply to Files | `apply` | macOS | macOS | set as the metadata of the file or folder it describes; no `._` file is written |
| Keep as ._ Files | `keep` | every system | none | written as an ordinary file with its exact bytes |
| Leave Out | `skip` | every system | Windows and Linux | neither applied nor written |

Windows and Linux store no macOS metadata, so they do not offer Apply to
Files: the desktop alert has three choices there, and the CLI refuses
`--apple-double apply` with a usage error (exit status 2). A choice saved on
a Mac that the system does not offer falls back to the system's default.
The desktop alert states the current choice and makes it the default
button; Cancel keeps it. The choice is saved with the other settings, and
Reset Settings returns it to the system's default.

With **Apply to Files** or **Leave Out**, a member is not an output: it
takes no part in the placement, the name collision checks or the list of
existing items. A `__MACOSX` folder that held only members, and so has
nothing to write, is not created and is reported as skipped
(`mac_metadata_folder`). With **Keep as ._ Files**, each member is an output
like any other file: it goes through the same path policy, collision
checks, placement, conflict choices and **Keep both** names, and its bytes
are written unchanged, `__MACOSX` folders included.

### Ask

With **Ask** (#1108), an extraction reads the members of its selection, and
then a system dialog says how many of the selected files are macOS
metadata and offers the choices of the system and Cancel:

> This archive has 12 files with macOS metadata.
>
> These ._ files hold Finder tags, icons and other attributes of the files
> and folders they belong to.

- The default button is the default of the system. The answer is for this
  extraction and is not saved.
- The question comes once, before anything is written and before the list of
  items that already exist and the metadata review. Cancel writes nothing
  and shows the options again.
- It counts the members that the choice decides about. A `._` file that is
  an ordinary file under every choice is not one of them.
- An extraction whose selection has no such member starts at once. That is
  also so for a file or folder whose member is not selected with it, such as
  one under `__MACOSX`: the default of the system applies.
- The members are read by the job of the extraction, with its progress and
  Cancel, and the window stays free. The job waits for the answer with its
  decoder open and goes on from there with any choice, so a
  [solid archive](#solid-archives) is decoded once.
- An extraction in the background keeps its question in Activity, as it
  keeps its other questions.
- An extraction takes one archive, so there is one question for it. File
  managers start it for one archive as well.

Where nobody can be asked, the default of the system is used, and the
report says so: "ArcForge could not ask what to do with the macOS metadata.
It was left out, the default on this system." This holds for

- a drag out of the window, and items copied for another app. Both always
  use the default of the system, whatever the setting is;
- the Extract Archive action of Shortcuts, and `afc extract` with a preset.
  Without a preset `afc` reads no settings;
- a system that cannot show the dialog.

A version of ArcForge without Ask reads the setting as the default of its
system and leaves it in the file. It lists a preset with Ask as one from a
newer version, and does not use or change it.

### Partial selection

| Selected | Apply to Files | Keep as ._ Files | Leave Out |
| --- | --- | --- | --- |
| Everything | every associated member applied | every member written | every associated member left out |
| A file | its member applied too, wherever it is | the file alone | the file alone |
| A folder | the members of the folder and of everything in it applied, a folder's own `._Folder` or `__MACOSX/._Folder` outside the folder included | the folder's contents as selected, members inside it written | members inside it left out |
| A member alone | nothing written; the member is `not_extracted` | the member written as a file | nothing written |

Selecting a member never extracts its item. Only everything brings the
member of the extraction's folder (`._.` at the top).

### Review and report

What happens to each member is listed in the review and in the report:

- With Apply to Files, the extended attributes, the Finder info
  (`com.apple.FinderInfo`) and the resource fork (`com.apple.ResourceFork`,
  files only) are set on the file or folder the extraction writes, after
  placement and the conflict choices: a **Keep both** copy gets them under
  its new name. They are set through the open file before its mode is
  restored and before a replacement takes the old name. A member stored
  after its item is applied to the item written earlier, reopened without
  following links and checked to be the same file or folder. With **Extract
  with Metadata** (`--preserve-metadata`), that file's time and mode are
  restored by then (#591). Setting a resource fork moves the modification
  time to now, so the restored time is set again through the reopened file.
  It counts as restored only when the filesystem reads it back; otherwise
  the report warns and does not count it. macOS refuses metadata on a file
  whose mode is read-only, so its owner may write it while the member is
  set, and the mode is put back and checked the same way. The creation time
  is not restored: on APFS it follows the earlier modification time when the
  file's time is first restored, and a resource fork does not move it.
  Folders keep their owner's write access, and their metadata does not move
  their time. A solid 7z or RAR that moves files staged while its members
  were read applies late members the same way. Only macOS applies members,
  so on Windows and Linux nothing changes an item after its time is
  restored. The quarantine attribute is never applied: the download mark
  comes only from the archive file. ACLs (`com.apple.acl.text`) and
  attributes the system manages (`com.apple.provenance`,
  `com.apple.rootless`, `com.apple.macl`) are listed as not applied.
- An item the extraction does not write keeps its own metadata: a skipped
  file, a folder merged with one that exists, and the folder chosen for
  **Directly in** (`existed`, `not_written`). A member whose item is not
  extracted, or a folder's member in a flat extraction, is `not_extracted`.
  Records macOS keeps no attribute for, such as a comment or file dates, are
  listed as not applied. A member that would make the members waiting for
  their items exceed 64 MiB is left out as `too_large`.
- With Keep as ._ Files, each member is `kept` with the path it was written
  to, a **Keep both** name included. A member whose file is not written is
  `file_not_written`; `._.` is `trailing_dot`.
- With Leave Out, every associated member is `left_out`.

`extract --dry-run` prints `macOS metadata PATH: apply to ITEM`,
`keep as file OUTPUT` or `leave out (REASON)` for each member, and the
report prints what was applied to which item, which file was kept and what
was left out. With `--json`, the preview and the report carry
`apple_double`: each member's `path`, the output it `describes` (empty for
the destination folder), and `action` or `result`, as for a
[TAR](tar.md#macos-metadata-appledouble). In the desktop, the metadata
review and the finished extraction sheet say how many members were
applied, kept or left out and why, and the review of an archive with
members names the choice that applies and the menu item that changes it.

## Entry properties

Entry properties carry the association for the desktop and
`afc info --json` alike:

- `apple_double`, for an entry named like an AppleDouble file: its `path`,
  its `layout` (`beside` or `sequestered`), the path it `describes`, its
  `target` (`entry` with an `entry_id`, `root`, `implicit_folder`,
  `missing`, or `ambiguous` with the `items` and `members`), and its
  `content`: `not_read`, `locked`, `too_large`, `metadata` with a `summary`
  (`finder_info`, `resource_fork_bytes`, each attribute's `name` and
  `bytes`, and `other_records`), `not_apple_double`, `not_metadata` or
  `unreadable` with a `reason`.
- `apple_double_members`, for an entry that members describe: their IDs,
  more than one when the association is ambiguous.

Without `--entry`, `info` reads nothing, so a ZIP, 7z or RAR member's
content is `not_read` until something reads it. The text output of
`info --entry ID` adds a line for each selected member or described entry.

## The inspector

The inspector shows what a member holds, decoded, in two places
([decision](decisions/apple-double-viewer.md)):

- On a file or folder that a member describes, a **macOS Metadata** section
  under the property card names the member, with **Show AppleDouble File**,
  and lists its metadata. An item with two members lists both and says
  that extraction applies neither.
- On the member, the Kind is **AppleDouble file** whether or not its bytes
  have been read, so selecting it does not change its Kind; the File tab
  says what the bytes hold. A member whose bytes are not AppleDouble keeps
  the kind of its extension and its preview. Its File tab
  shows **Metadata for “name”** with **Show “name”**, or **No matching
  item**, or the members that compete with it, then the metadata. The Hex
  tab and the detached preview show its raw bytes, and Open and Open With
  give another app a temporary copy of its exact bytes, whatever the
  extraction choice.

The metadata is listed in groups: Finder info, field by field with each
field's bytes; each extended attribute with its exact name, its form (text,
property list, binary) and size, and, for names macOS gives a meaning, that
meaning in words (Finder tags with their colors, where a download came
from, the quarantine record, the last-opened date); the resource fork; other
records; and what could not be read. A value opens as text, as a tree of
its property list (at most 2,000 values shown, all of them copied, and the
first 32 bytes of a data value in its row), or as hex rows, 64 KiB of text
or 4 KiB of hex to a page with Previous and Next.
An attribute that extraction never sets says why. A damaged member shows
everything it holds up to the damage and why it is an ordinary file.

Each value's context menu has **Copy Name**, **Copy Value** (the text, the
tree as indented text with every data value whole, or hex rows, made on a
thread of its own) and **Export Value…**, which writes the
value's exact bytes to the file the platform's save panel confirms, staged
beside it and renamed into place, with the free-space reserve extraction
keeps on its volume. The
section is the same under every extraction choice and never says or implies
that the metadata is set on a file on disk.

An encrypted member says **Encrypted.** and offers **Enter Password…**. A
member larger than 32 MiB is not metadata and is not read here: macOS
metadata takes less, as a resource fork holds at most 16 MiB, so the
inspector says so and calls it an ordinary file. A record table longer
than 4,096 records shows the first 4,096 and says how many it has. A read runs
on its own thread and is canceled when the selection changes or a file
operation starts; a canceled read keeps nothing and can be started again.

## Limits

- A folder that has no entry of its own in the archive gets no metadata
  from its member; the member is an ordinary file.
- What the inspector holds for a member stays proportional to its size:
  text and data are shown from the member's bytes, not copied; bytes that
  two attribute entries share, which no tool writes, are shown once, with
  the first; and decoding a member's property lists and meanings produces
  at most 16 MiB, counting a shared object each time it is shown. A value
  past that is shown as bytes with the reason, and Copy Value and Export
  Value… still give it whole. At most 100 problems are listed, then
  counted.
- Until its members are read, the desktop counts a ZIP, 7z or RAR member as
  an item when it decides whether **Automatic** placement needs a new folder.
  Once they are read, a `__MACOSX` folder that holds only metadata is not an
  item, as it writes nothing, unless Keep as ._ Files is chosen.
- Creating an archive writes no AppleDouble files, and extraction never
  changes the archive. Removing the files from a ZIP is
  [portable cleanup](zip-browser.md#portable-cleanup), a separate edit.

## Fixtures

The tests build ZIP, 7z, RAR (solid, not solid and encrypted) and TAR
archives from the same folder of items and members at run time. Two ZIPs
that `ditto` wrote on macOS 27.2.1 (build 26B131) are committed as hex:
`tests/fixtures/ditto-macos-appledouble-beside.zip.hex` from
`ditto -c -k root ditto-beside.zip` and
`tests/fixtures/ditto-macos-appledouble-sequestered.zip.hex` from
`ditto -c -k --sequesterRsrc root ditto-sequestered.zip`. The folder
`root` held `Notes/a.txt` with Finder info `TEXTttxt` and
`com.example.note`, `Notes/b.txt` with an 8-byte resource fork,
`Notes/Sub/d.txt` with `_kMDItemUserTags` and `kMDItemWhereFroms` binary
property lists, `Notes/Sub` with `com.example.sub` and `Notes` with
`com.example.folder` and Finder info whose last byte is `0x0c`; macOS
added `com.apple.provenance`.
