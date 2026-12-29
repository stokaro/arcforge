# Archive automation

Use the headless CLI for unattended archive work. It exposes the same archive
services as the desktop and runs without a display server or an embedded
language. Use [the CLI contract](zip-browser.md#cli-use) to discover supported
operations, pass native paths as individual arguments, and interpret results.
The typed job protocol below is a research specification for future
implementation.

```sh
afc commands --json
afc doctor --json
afc list --json --filename-encoding utf-8 -- cards.zip
afc extract --json --filename-encoding utf-8 \
  --metadata-revision "$revision" --entry "$entry" --output cards-out -- cards.zip
```

Take `revision` from `data.metadata_revision` and `entry` from the selected
record's `id` in the listing. Pass the same source and filename policy to both
commands. Never reconstruct a native path from the display path returned by
`list`. See [the executable example](../scripts/probe_automation.py) for a
caller that checks exit codes, parses the response envelopes, and verifies
output bytes.

## Command-line contract

This is what `afc` promises a script. It covers every command,
and changes only as the versioning rules below allow.

### Output

With `--json`, a command writes its result as one JSON document on standard
output and a failure as one JSON document on a line of standard error. Every
document has the same envelope:

```json
{"data": {}, "kind": "list", "schema_version": 2}
```

`kind` names the document: the command's result (`list`, `extract`,
`create-batch`, `hash_check`, `names-convert` and so on), or `error`. An error's `data` holds `exit_code`, the status the
process ends with, and `error`, whose `kind` says what went wrong
(`usage`, `not_implemented`, `cancelled`, `unsupported`,
`create_batch_incomplete` and the other archive errors). Some failures add
what a script needs next:

| Member of an error's `data` | When |
| --- | --- |
| `outcome` | A save: `unchanged` (the source and any destination are as they were) or `recoverable` (the verified copy is kept at the `recovery_path` the error names) |
| `extraction` | An extraction that started: what was written and kept, and the entry it did not finish |
| `open_failure` | The archive, or one that `--inner` names, did not open: why, with what to choose next ([CLI use](zip-browser.md#cli-use)) |
| `inner` | An `--inner` archive did not open: which entry, inside what |
| `warnings`, `plan`, `summary` | What the command found before it stopped |

An error of `kind` `create_batch_incomplete` names in `detail.published` the
archives the batch made before it stopped; they stay. Invalid usage is an
error document as well, of `kind` `usage`, from whichever part of the program
finds it. Besides the `message` it has `reason` (such as `unknown_command`,
`unknown_option`, `missing_argument`, `invalid_value` or `conflict`),
`command`, the path of the command that was read, `argument`, the word that
is wrong, `suggestion`, a command line to try or null, and `next`, the one
step to take:

```json
{"data": {"error": {"argument": "lst", "command": "", "kind": "usage",
  "message": "unknown command 'lst'.", "next": "Run 'afc --help' for the list of commands.",
  "reason": "unknown_command", "suggestion": "afc list"}, "exit_code": 2},
 "kind": "error", "schema_version": 2}
```

With `--json`, standard error has documents only, one per line: the error,
the `post-actions` plan an `--after-*` option shows before the work, and
`note`, a sentence for a person while the command goes on. A progress line is
drawn only when standard error is a terminal. Without `--json` the result is
text for people, which may change between versions; use `--json` or `--csv`
in a script. The text and CSV output of `info`, `list` and `test` is followed
by the warnings about the archive, such as a missing volume, on standard
error: each one once, on a line that starts with `Warning: `, and after ten of
them a count of the others. They do not change the exit status, and `--quiet`
keeps them. With `--json` standard error has no such lines: `info` and `list`
give the warnings in `data.warnings`. `inventory` writes its own versioned document (see
[the inventory](zip-browser.md#inventory-for-external-adapters)), `hash`
without `--json` a `sha256sum` list, and `list --csv` CSV.

A document on standard output is complete when the exit status says so: 0,
or 10, 11, 12 and 19, which come with a result. A listing or a checksum
check is written while it is read, so after another status ignore what
standard output holds.

### Versions

`schema_version` is the version of the envelope and of every document and
exit code in this contract. Within a version, members, document kinds, error
kinds and values are only added; a reader ignores what it does not know. A
member that is removed, renamed or changes its type or meaning, a document
that changes its kind, and an exit code that changes its meaning take a new
version. `afc version --json` shows the version without touching
an archive.

Version 2 came with the program's new name, `afc`, and its command tree
([#860](https://github.com/stokaro/arcforge/issues/860)). It changed the
`commands` document, added members to a usage error, and renamed the kinds of
the commands that were renamed; [the decision](decisions/cli.md#machine-output)
lists each change. A script written for version 1 checks `schema_version` and
uses the new command names from the same table. Exit codes kept their meaning.

### Exit codes

| Status | Meaning |
| --- | --- |
| 0 | Success |
| 1 | Standard output could not be written |
| 2 | Invalid usage, before anything was read or written |
| 3 | Not used since version 2. It was a planned command, which is now an unknown command, 2 |
| 4 | The archive work failed |
| 5 to 9, 13 to 18 | The archive did not open, each status for its own reason ([CLI use](zip-browser.md#cli-use)) |
| 10, 11, 12 | `test`, `hash` and `volumes check` found damage, could not check everything, or met a limit; the report is on standard output. 11 also comes from `extract`: it finished, but left out entries that are damaged or that ArcForge cannot read, or could not read the archive to its end. And it comes from `create`: the archive is there, `report.left_out` names what is [not in it](zip-browser.md#what-a-new-archive-leaves-out), and `report.notes` with the kind `changed` what [changed while it was packed](zip-browser.md#files-that-change-while-they-are-packed). `update --skip-problems` and `convert` give it in the same cases. For an extraction `report.skipped` names the entries with the reason `damaged` or `not_read`, `report.completed_entries` has every planned entry that is done, also one that was left out, `report.archive_damage` says where the archive ends too early, `report.contents_in_doubt` that the checksum of the whole is wrong, so any extracted file can have wrong bytes, and `report.warnings` has all reasons. `test` has `warnings` for what it found and does not count as damage, such as other data behind a compressed stream |
| 19 | The archive work succeeded and an `--after-*` action was not done ([post-actions](post-actions.md)), or a new archive in several files is there and could not be [opened again](zip-browser.md#archives-in-volumes) |
| 130, 143, 129 | Ctrl+C, SIGTERM or SIGHUP stopped the command; on Windows Ctrl+C, Ctrl+Break and closing the console give 130 |

ArcForge reads and writes archives as files, not through pipes. `-` as an archive,
an input or a target ends with exit code 2 and says so. A file with that name is
`./-`.

A reader that closes standard output early, as `head` does, does not change
the status: the command finishes its work, and the status is that work's.

### Read an archive as a folder on Windows

1. Open a saved ZIP, 7z or TAR in ArcForge and choose **File › Open as
   folder**. With the MSI installed, you can also right-click one archive
   in File Explorer and choose **Open as folder with ArcForge**. On Windows
   11 look under **Show more options**. Double-clicking an archive still
   uses your default program.
   A first folder with many files takes a while to appear. ArcForge shows
   how many are ready, and **Stop** cancels. Other folders fill when
   you open them.
2. Browse the folder in Explorer or select a member in another app's Open
   dialog. Opening a file can use local disk space and take time while
   ArcForge verifies it. A file late in a solid archive takes longest.
   Explorer shows the progress of the whole decode, and you can keep using
   other files or cancel. The folder is read-only. To change a file, extract
   it, edit it and choose **Archive › Update from disk › Update files…**, or
   use **Open in default app** in ArcForge.
3. Switch back to ArcForge. Under **File › Archive folders**, select the
   archive and choose **Open folder** to return to it or **Close folder**
   to release it. Closing an Explorer window leaves the folder available.
   A large folder can stay visible for some minutes while Windows removes
   its entries.
   Close apps reading the files, then close the folders and quit ArcForge
   before uninstalling it.

Use a local NTFS volume for your Windows profile's local app data. This
feature requires Windows Cloud Files. There is no cloud account or upload.
If the feature is unavailable, choose **Extract**. Portable mode still
needs the per-user Windows folder while a view is open.

Save pending changes first. Open an inner archive separately and use the
default filename interpretation. A damaged or changed document cannot
open a folder. If the original is moved, replaced, deleted or modified,
ArcForge retires that view. Open the saved file again for a new view.
A reader that already has data may keep it.

**Limits.** Windows can retain files it has read. This view excludes
encrypted files and requires visible names. Use **Extract** for protected
files or items the folder left out. A status
message counts omissions. Apps can keep thumbnails, local copies and
history after you close a folder. A crash can also leave local data until
the next time you open a folder. See [storage and cleanup](architecture.md#read-only-archive-folders-on-windows).

### Read an archive as a folder on macOS

1. Open a saved archive in ArcForge and choose **File › Open as Folder in
   Finder**. ArcForge shows it as a read-only volume and opens its window.
   A large compressed archive takes a while to open, and **Stop** cancels.
2. Browse, copy or open the files as on any disk. To change one, extract it.
   A file that comes late in a solid or compressed archive has to be decoded
   first, and Finder shows nothing meanwhile. ArcForge then says which file a
   program waits for and how far it is. **Stop** gives that program an error.
   **Extract…** takes the file out with ArcForge, while the program goes on
   waiting. macOS itself gives up after about ten minutes, but the next
   attempt finds the data.
3. Eject the volume in Finder, or choose **File › Archive Folders**, the
   archive and **Eject**. **Show in Finder** opens its window again.

If a program still uses the volume, ArcForge names it and asks. **Try Again**
is for after you have closed the file. **Eject Anyway** takes the volume away
from the program, which can then lose what it was reading. Quitting ArcForge
ejects all its volumes. It asks first if a program uses one, or if it cannot
find that out. Closing a window leaves the volume open as long as ArcForge has
another window.

To get the volume whenever you open an archive from Finder with ArcForge,
turn on **Settings › General › Show archives from Finder as folders**. The
ArcForge window opens too. An archive in which every file needs a password
opens only in that window. The setting does not change which application
opens your archives.

If the archive is replaced or changed, reads of the volume fail, so no program
mixes two versions. The volume goes away as soon as no program uses it, and
ArcForge offers **Open New Version**. You can rename or move the archive.

**Requirements.** The direct download and the free edition can do this on
macOS 13 and later. The App Sandbox does not let the App Store edition attach
a volume. In this edition, **Open as Folder in Finder** is disabled. Its
tooltip explains how to browse and extract files instead. The **Archive
Folders** submenu is hidden. ArcForge Unpacker omits both commands.

**Limits.** Encrypted files are left out, because every program on the Mac
could read them. An archive with hidden names, with changes that are not saved
or inside another archive cannot open as a folder. ArcForge says how many
entries are missing. Use **Extract** for them. See [how it
works](architecture.md#read-only-archive-folders-on-macos).

### Read an archive as a folder on Linux

Choose **File › Open as Folder** to browse the saved archive in your file
manager. Changes you have staged are not on disk yet. Save or discard
them first. The command needs a top-level archive that the installed
helper can read with the default filename policy. You can close ArcForge
and keep using the folder.

To look inside an archive in that folder, press **Ctrl+L** in Files or
Dolphin. Enter the full path of the archive and append `!`, for example
`/run/user/1000/arcforge/archive-aB12cd/Library/Atlas.zip!`. Press
**Enter**. Use **Alt+Left** to return to the parent. Copy `Atlas.zip`
to get the original ZIP. Copying a folder that contains it also keeps
the ZIP intact. The extra address never appears in the listing.

A real name ending in `!` takes precedence. Ambiguous names, entries
that need a password and links cannot open as nested folders. A mount
keeps up to eight nested folders, up to four levels deep. If an archive
needs a password or exceeds a [lookup limit](architecture.md#nested-folders-in-a-linux-mount),
open it in ArcForge. Unmounting releases the nested folders together.

For scripts, run `afc mount photos.zip` in one terminal. When the folder is ready,
`afc` prints its absolute path and stays in the foreground. In a second
terminal, use that path with `ls` or `cp`. No file manager starts.
You need a working `/dev/fuse`, FUSE 3 tools and an absolute
`XDG_RUNTIME_DIR` owned by your account with mode 0700. Run as your
ordinary user. Each new mount creates a separate read-only folder
under `$XDG_RUNTIME_DIR/arcforge`.

In Flatpak, **Open as Folder** stays visible but disabled. The menu
explains that the package lacks mount access. To mount archives, install
the AppImage, DEB or RPM. You can still browse archives, edit supported
formats and extract files in Flatpak. Snap omits the folder commands.
In both environments, `afc mount`, `--list` and `--unmount` report the
[package restriction](../research/linux-archive-folder/flatpak.md).

With `--json`, read one line from stdout without waiting for the
process to exit. For example,

```json
{"data":{"interpretation":"zip@0","metadata_revision":"example","omitted":0,"path":"/run/user/1000/arcforge/archive-aB12cd","read_only":true},"kind":"mount","schema_version":2}
```

Use the returned path. The path and revision above are examples.
`metadata_revision` identifies the listing. Treat it as opaque.
`interpretation` identifies the selected format and offset when available
and is `null` otherwise. Neither field verifies member contents. `omitted`
counts entries left out of the [folder index](architecture.md#read-only-archive-folders-on-linux),
such as a link pointing outside the archive. Without `--json`, a nonzero
count goes to stderr. An entry can appear but still be unreadable. For
example, opening a locked file fails with `EACCES`. The command never
writes changes back.

#### Choose whether to share protected files

Opening an archive in ArcForge grants no other app access. When you
choose **Open as Folder** for a protected archive, **Keep Files Locked**
lists public names, lets you read ordinary files and refuses protected
content. If the names themselves are encrypted, the default is to cancel.

Choose **Unlock for This Folder…** and enter the password to share the
contents with other programs running under your account. This is a new
choice for each folder, even if ArcForge already knows the password.
Background reads never ask for one. Unmounting ends access through this
folder. It cannot remove a thumbnail or copy another program already made.
[See what Files kept after unmounting](../screenshots/protected-folders/README.md).

For the same choice at a terminal, run
`afc mount notes.7z --include-protected --ask-password`. For automation,
replace `--ask-password` with `--password-stdin` and supply one password
line on standard input. Neither flag works without `--include-protected`.
The ordinary `afc mount` shows only the locked view and refuses an archive
with hidden names. A wrong password stops startup or allows another
terminal attempt. A file with a different password stays unreadable.

Unlocked reads use a separate memory window of up to 16 MiB. A miss can
require decoding the entire member and checking the rest of a solid block.
The helper refuses a protected file over the default 1 GiB member limit.
Moving an archive with an unlocked mount ends that session. Open it again
to authorize the new location.

#### Read ordinary files

Opening the folder does not unpack the archive. A program that reads a
large file from start to end, such as `cp`, gets the data as `afc` decodes it.
If the checksum is wrong, the last read fails, so check for errors before you
use what you copied. A program that jumps in a compressed file, or reads one
of up to 8 MiB, causes `afc` to decode that file to private temporary storage. For solid
7z and compressed TAR, `afc` can keep earlier files in the same
directory and stream, even across a large file. It can also read
ahead through adjacent files of at most 512 KiB each. A [batch](architecture.md#read-only-archive-folders-on-linux)
holds up to 16 files and 4 MiB in total, including the requested file.

Up to three files decode at the same time. The copies of one mounted
archive that no program is using take at most 1 GiB together, and those of
each nested folder at most 64 MiB. The oldest copies go first. A larger file
gets a copy too, and keeps it for up to five minutes after the last read. The
copies are below `/var/tmp`,
because `/tmp` is in memory on many systems. Set `TMPDIR` to use another
folder. ArcForge leaves 256 MiB of that disk free, and a read that needs more
fails with `ENOSPC`. A file late in a solid
archive can take long. The read has no time limit, and other files stay
readable meanwhile. Interrupt the program to stop it. Stored ZIP and
ordinary uncompressed TAR files can be read in ranges. Use `afc test` for
an integrity check.

#### Open from a file manager

With the DEB or RPM installed, select one local archive. In GNOME Files,
Thunar or Nemo, choose **Open With › ArcForge (as Folder)**. If you want
the folder view on every double-click for this type, choose that handler
as your default. In Dolphin, use **Open as Folder with ArcForge** in
the actions menu. A normal double-click keeps using the default application.
[See the four file managers](../screenshots/linux-archive-folder/README.md#from-the-file-manager).

These entry points open the document in ArcForge first. If it is already
open, the command goes to its window. Save or discard staged changes
before mounting. The ordinary **ArcForge** entry still opens archives
for browsing and editing.

#### Find and close an archive folder

**File › Mounted Archives** shows mounts from ArcForge and the CLI in
this Linux session. Choose **Open Folder** to visit an existing mount
without creating another. Close open files, leave the folder and choose
**Unmount**. If the folder is busy, the operation fails and existing
readers keep their files.

In the terminal, `afc mount --list` prints one row per mount, with its path,
a tab and the archive name. Names can repeat. Pass the exact path to
`afc mount --unmount "$path"`. Both commands exit after the request.
With `--json`, they return the same `kind` and schema as mount startup,
with the following example data.

```json
{"data":{"folders":[{"archive":"photos.zip","path":"/run/user/1000/arcforge/archive-aB12cd","read_only":true}]},"kind":"mount","schema_version":2}
```

```json
{"data":{"unmounted":"/run/user/1000/arcforge/archive-aB12cd"},"kind":"mount","schema_version":2}
```

An empty list is `"folders":[]`. If the archive name is unavailable,
the label falls back to the mount directory name. Listing does not
read archive contents or reset the idle timer.

You can also run `fusermount3 -u "$path"` or press Ctrl+C in the original
terminal. Idle
folders close after 900 seconds by default. `--idle-seconds` accepts
1 through 86400. An open file or directory keeps the folder alive.
Without `--include-protected`, a single local file can move on
the same file system while the folder stays open. The folder path stays
the same. The label in `--list` follows a verified move. The first read
may wait for ArcForge to check the listing again. Keep the original name
free while the archive is mounted.

A write, deletion, replacement or a move ArcForge cannot verify stops
the session with `source_changed`. This includes moves without access
to inotify or `/proc/self/fd` and moves of volume sets. Start a new
mount to read the new version. A successful ready line guarantees neither a
successful read nor a clean exit. Keep checking stderr and the process
status. The signal exit rules below apply after startup as well.

### Stopping a command

Ctrl+C or SIGTERM (on Windows Ctrl+C or Ctrl+Break) stops a command at the
operation's next check. The command waits for the operation's own end,
however long that takes, so its report is true: the error document of
`kind` `cancelled` (or a failure that names what was kept, as above) with
the signal's status. It removes its private copies and stages, and the
shell sees status 130 or 143. On Unix this usually means the process
ended by the signal. As PID 1 on Linux, the CLI exits with the matching
numeric code because the kernel treats default signal actions differently
for that process. After a second, the terminal tells the user that another
Ctrl+C ends the command at once. That second signal ends the programs an
`--after-run` option started, removes the private copies and the session
folder, and ends the command without a report; a save's `.arcforge-save-*`
stage beside the destination, and on Windows an export's listing stage, can
then remain. After SIGHUP, or when the console closes, the user signs out or
the system shuts down, nobody is left to send a second signal, so a command
that has not stopped within two seconds is ended the same way. At an
`--ask-password` prompt no work has started, so a signal ends the command at
once, with the terminal's settings put back; Ctrl+C typed there cancels the
prompt.

A signal that comes after the work finished still determines the exit
status, with the complete result on standard output. A signal that was
ignored when the command started stays ignored, as for a command a shell
without job control starts in the background with `&`, or under `nohup`.

### Arguments

`--` ends the options: every argument after it is a path, also one named
`--json` or starting with a dash. Paths are passed on as the system's own
strings, never decoded and encoded again, so a Linux name that is not UTF-8
works. ArcForge builds no shell command: `--after-run` starts the program
it names with an argument array. Entries are chosen by their ID, never by
their name; two entries with the same name keep IDs of their own, and the
same ID given twice is invalid usage. Nothing is asked at the terminal
except the password `--ask-password` asks for, and no setting is read
unless `--preset` names one.

### Discovery

`commands --json` lists every command of this program on this system: its
`path` (such as `names convert`), group, summary, usage lines, arguments and
options with their values, and the global options and help topics. It is
built from the same tree as the parser and the help, so what it lists is
accepted. Commands that ArcForge itself calls, such as `editor-saved`, are
left out, as they are from help and completion. `formats --json` and `doctor --json` say which format each operation
supports and which provider does the work. A format ArcForge recognizes and
has no provider for in this build fails with exit code 7 and
`unsupported_format`; 13 is kept for a provider that is missing from this
computer. The program has no dependency on a graphical interface library,
which `cargo xtask layers` checks, needs no display for archive work and
makes no network connection of its own.

An option with `value_optional: true` accepts its bare spelling. When
`requires_equals: true` is present, attach the value with `=`. For example,
on Windows `afc create Photos.exe Photos --format 7z --self-extracting=x64`
chooses the x64 program. Omitting `=x64` chooses the native program. A
separate word after this flag is a file name.

### Packaged CLI verification

The six release targets run the workspace command contract and exercise the
CLI from their unpacked bundles. For `61d49c72`, the CI merge tree of PR
[#839](https://github.com/stokaro/arcforge/pull/839), all six targets passed.
The packaged write reports record 17 cases per target run with an empty
`PATH`, including listing, testing, and extracting the created archives.
The native source checks exercise the versioned JSON envelope, stdout and
stderr, `--` path handling, unsupported providers, and help and capability
discovery. [Six-target release verification](https://github.com/stokaro/arcforge/actions/runs/49122798113/job/151135842835).

The [Windows console replay](../scripts/verify_windows_cli_interruption.py)
used both Windows packages from that same tree with closed stdin and an
empty `PATH`. Ctrl+Break canceled a conversion after decoding began,
preserved the source, and removed the private session without publishing
an output. Ctrl+C interrupted an extraction after the first entry was
complete. The first file stayed intact, and the cancellation report named
the incomplete second file with exactly the byte count on disk. Both
signals returned exit 130 and a version 1 `cancelled` document on stderr
with no stdout. When the stdout reader was already closed, `commands` and
`list` kept exit 0 and `test` kept its damage status of 10.
[Windows x64 replay](https://github.com/stokaro/arcforge/actions/runs/49133710759/job/151142527091) ·
[Windows ARM64 replay](https://github.com/stokaro/arcforge/actions/runs/49133710759/job/151142526827).

### Archive format conversion

`convert ARCHIVE --output FILE --dry-run` reports the source
and destination providers, the resolved input names and IDs, feature
changes, and which explicit approvals are required. The JSON result kind
is `conversion_review`. Re-run with the same filename policy and optional
`--metadata-revision` to require the same source header revision. The
output must be a new file under an existing parent directory.

Without `--dry-run`, the shared conversion writes a new ZIP, 7z, or raw
PAX TAR. It requires `--allow-comment-loss` to omit recorded comments
and `--allow-encryption-loss` to write plaintext from encrypted input.
An encrypted source still requires its original password. Unresolved
names, paths that lead out of the archive, and sources with a known unlisted
portion are refused.

Symbolic links stay links in a ZIP and a TAR, with the targets that they have
and the [warnings of a new archive](zip-browser.md#links-in-created-archives), and
hard links stay links in a TAR
([#1158](https://github.com/stokaro/arcforge/issues/1158)). In a ZIP and a 7z a
file is stored under each of its names. A 7z has no symbolic links, so they are
left out. `--follow-links` stores the file that a link leads to instead of the link,
in every format, if the file is in the archive; it does not follow a link to a
folder. Devices, pipes and entries that a later one with the same name replaces
are left out. `left_out` in the review and in the result names each of them with
the reason, and the command ends with exit code 11, as `create` does.

The preview describes the
metadata that the target can retain and how its representation changes.
`changed_names` lists the entries that get another name because theirs is
taken. `relative_paths` counts those whose path starts at the root of a disk or
has empty, `.` or `..` parts, which the new archive does not have.

ArcForge decodes the files in the source provider's stream order into
private temporary storage bounded by the disk's free-space reserve and
the requested stream limits. If that volume runs low on space, the error
names the temporary folder. ArcForge checks the source again after reading
back the completed destination archive and then publishes the new file
exclusively. Decoder memory probes, source streaming, writer readback, and
the final source check share the requested archive read budget.
In JSON, `conversion` includes the review, source streaming totals, and the
new archive's creation report. The conversion does not delete or relocate
the source, and it does not take `--in-place`, `--overwrite`, or `--after`
options.

In the desktop app, **Archive > Convert Archive…** offers the same three
formats when the open archive has no staged changes. Choose a new
filename in the system save panel, review the effects and resolved entry
paths, then confirm. Cancel is the default when comments or encryption
would be removed. The conversion runs as a cancellable background job
and leaves the source open. ZIP output uses Deflate.

On macOS, the review asks separately about comments, unencrypted output,
omitted entries and metadata the conversion cannot preserve. Convert
stays disabled until all the applicable boxes are checked. Returning
from an entry list starts with unchecked boxes. Review Omissions lists
long sets in pages. If decoding a link changes the list of omissions,
the worker discards its temporary files before asking again. The new
confirmation covers the entire plan and reuses the original destination
directory identity. Cancel leaves the source and destination unchanged.

The desktop worker retains the identity of the chosen directory
through confirmation, password retries, and memory approval. If that
pathname points to another directory before decoding starts, the
operation stops. A process reserves a single writer per conversion
destination. Exclusive publication also protects the destination from a
writer in another process.

## Work after an archive operation

A script that only waits for an archive to be finished can let the CLI do the
next step: `--after-run` starts a program with an argument array and gives it a
JSON document with the native paths of the archives and their sources.
`--after-trash-sources` and `--after-move-sources` move the sources once the
result is verified. Exit code 19 says that the archive is finished and something
after it was not done, so a caller does not repeat the archive work.
[Post-actions](post-actions.md) describes the options, the plan file and both JSON
documents.

## Proposed operation contract

The facade owns request validation, view and job identity, and terminal
records. Providers own archive interpretation, archive limits, CRC and
authentication checks, and safe placement through existing core services.
GUI and headless clients use the same outcomes.

| Request | Shared service or availability |
| --- | --- |
| Discover protocol, command and format capabilities | `COMMANDS`, `diagnostics`, `ArchiveSnapshot::capabilities` |
| Open, list, inspect, reinterpret | `open_archive`, snapshot metadata, `reinterpret` and the explicit profile model |
| Preview one entry | `preview_entry`, with the selected view and preview limits |
| Plan or run selected or whole-archive extraction | `preview_extraction`, `extract_archive_with`; explicit selection scope and options |
| Test or hash content | `test_archive`, `test_opened_archive` right after the open, `checksum_list` and `verify_checksums`; use the actual provider capability and structured integrity result |
| Publish an archive edit or filename conversion | Current staged edits, verified save transaction and UTF-8-copy APIs; publish only a supported variant |
| Create a new archive | `plan_new_archive_inputs` and `create_archive` stream confirmed disk inputs and publish a verified ZIP |
| Preset management | Implemented as the `preset` command, with `--preset` and `--preset-file` for `create` and `extract`. See [presets](presets.md) |
| Format conversion | `review_conversion` and `convert_archive` review and publish a new ZIP, 7z, or PAX TAR. See [Archive format conversion](#archive-format-conversion). |
| Poll, cancel or subscribe | Proposed terminal/job facade with the current `CancellationToken`, report and progress types; the experiment exercises the shared core |

### Paths, selections and options

Native arguments use `OsString`/`PathBuf`. A structured boundary represents a
path as a tagged sequence of Unix bytes or Windows UTF-16 code units. For
example, `{"encoding":"unix_bytes","units":[97,255]}` represents the two bytes
of a Unix path component. A decoder checks the tag, length and unit range,
rejects NUL and a foreign platform encoding, and creates the native path
without Unicode normalization. The display label is separate and safe to
escape. The experiment round-trips the lossless representation and opens
the reconstructed path. It accepts only its own generated fixture paths
through the runner and does not expose a general decoder to external input.

An exact entry reference contains a live view ID, metadata revision and entry
ID. The provider revalidates the source at execution. Two equal decoded names
can refer to different entries. A directory selection explicitly chooses
whether to include descendants. Reopening or reinterpreting yields a new
view. A stateless caller can use the CLI's reproducible metadata revision and
a frozen filename policy to remap an ordinal. That revision binds metadata.
It does not authenticate payloads or promise the same physical file across
processes. Use the live session for file-identity continuity and a separately
expected content digest when the batch requires content identity.

Resolve options once at submission. Explicit request values override an
explicitly selected, compatible preset revision, which overrides the schema's
documented defaults. Reject incompatible schema versions, unknown values and
contradictory choices before writing. Record the resolved options, provider
and schema versions, selection kind, filename policy, layout, conflict policy,
destination, and resource limits. Reloading a named preset or GUI history
mid-batch would change the request and is prohibited. The automation schema
must preserve the existing placement contract for failures and cancellation.

### Jobs and results

The first transport runs one foreground job per request process. It needs
one active request, zero queued requests and no service to start on login.
A future multi-job host assigns session-scoped IDs that it never reuses within
a session. Admit a bounded number of requests and bytes, reject overflow
with `busy`, and run disjoint work in submission order subject to worker
availability. Serialize conflicting writes or reject them with a typed
conflict. Only native interactive clients can suspend a job for input.
Headless requests fail with `input_required` when an explicit decision is
missing.

A job moves from queued to running, optionally through waiting for input or
cancellation requested, then records one terminal result. Coalesce progress
to the latest sample per live job, with a monotonic sequence and explicit
unknown totals. A slow or disconnected observer cannot block the worker.
Keep the terminal record separately from progress, including after a client
disconnect. Use a bounded, stated retention policy in hosts with job history.
Framed output contains request identity and sequence, and a final result
contains the operation status, typed cause, and details of created, skipped,
replaced and incomplete outputs. If the process disappears before delivery,
the client records an interrupted request with unknown outcome. It can
inspect the destination before deciding whether a retry is safe.

| Outcome | Meaning |
| --- | --- |
| Rejected | Request never wrote output. Example causes are `not_implemented`, `invalid_input`, `source_changed`, `destination_exists`, or `limit_exceeded` |
| Completed | Shared operation reached its completion boundary. A late cancel leaves this record intact |
| Canceled | The worker acknowledged cancellation and reports any retained output |
| Failed | Work stopped with a typed cause such as corruption or a deadline. Retained output is reported alongside that cause |

The existing serialized core status uses `cancelled`. A production protocol
must freeze its wire values, including that spelling if reusing the status.
A failed or canceled job with retained bytes has a partial-output result
whether or not its cause is recoverable. The report identifies which entry
was incomplete and which bytes were written. A byte count alone never
authenticates the result. Cancellation and deadlines are cooperative at
shared-operation boundaries and cannot interrupt an OS-blocked read. The
initial foreground transport has no job restart or automatic retry.

Resolve credentials only when a provider advertises the capability. An
explicit credential callback or a short-lived handle scoped to the provider,
source and job supplies it at use time. Return a typed missing/denied/expired
outcome, with no prompt in a headless process. Do not serialize secrets in
script literals, argv, profiles, presets, generic diagnostics or transcripts.
An explicitly run script has the client's authority over the operations it
invokes. Its archive inputs never authorize executable code, arbitrary
network access, processes or module imports.

## Decision

Use the existing CLI and evolve a versioned, bounded structured transport over
the shared operation facade. Keep stdout machine-framed and stderr available
for diagnostics and immediate command errors. The CLI's documents carry
`schema_version` 2 and Ctrl+C cancels cooperatively
([#57](https://github.com/stokaro/arcforge/issues/57), the
[command-line contract](#command-line-contract)); live progress for a script
stays with the job transport. Discover protocol versions before submitting
requests, use additive fields within a major version, and require a new
major version for changes to named fields, operation semantics or terminal
guarantees.

The archive inventory and single-entry export contract belongs to
[#27](https://github.com/stokaro/arcforge/issues/27). Reuse it for typed entry
references and a lossless path wire format. Use
[#46](https://github.com/stokaro/arcforge/issues/46) for shared job identity,
scheduler limits and cancellation, and
[#147](https://github.com/stokaro/arcforge/issues/147) for bounded native
activity history when the jobs exist. These implementation stories have
separate acceptance criteria and need no general scripting API for their
first delivery.

## Shortcuts on the Mac

The native Shortcuts actions of [#73](https://github.com/stokaro/arcforge/issues/73),
Create Archive, Extract Archive and Test Archive, follow this contract without
the CLI: an App Intents extension calls the shared core in its own process
([decision](decisions/shortcuts.md), [how to use them](install-macos.md#shortcuts)).
Options resolve once, from explicit values over a named preset of the shared
settings file, and contradictory or unsupported values are rejected before
anything is written. A completed action returns the files it made; a
rejected, failed or canceled one stops the shortcut with its typed cause, and
an extraction keeps partial output only when the shortcut asks for it, with
the missing items named. No action takes a password; one that needs a
credential fails with `password_unavailable` instead of prompting.

Defer an embedded interpreter, an IPC daemon and the AppleScript adapter.
Reconsider embedding only when a representative measured workload needs
in-process repeated host calls or a distribution requires a bundled script
language. Reconsider local IPC when a workflow must submit jobs to an already
running desktop and observe that process's job ownership. Reconsider AppleScript
when there is a concrete Script Editor workflow requiring incoming application
commands that the headless CLI and native Shortcuts cannot cover. Each route
would use the same typed operation and terminal records.

The [engine comparison](reference/automation-engines.md),
[AppleScript evaluation](reference/automation-applescript.md), and
[prototype and measurements](reference/automation-probe.md) support this
decision. They cover the research in
[#15](https://github.com/stokaro/arcforge/issues/15) and #68–#72. The example
and research job protocol have no installed command or compatibility promise.
