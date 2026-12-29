# Actions after compression and extraction

ArcForge can do something after an archive was written or extracted: run a
program, move the sources to the Trash or into a folder, show the result in
the file manager, and show a notification. This page is the contract of
[#64](https://github.com/stokaro/arcforge/issues/64). The core holds the rules
(`archive::post_action`), so the command line and a window behave the same.

Nothing is on by default. No source is ever deleted for good, and none moves
unless the user asked for it in that operation.

The command line has these actions now, as options and in the
[presets](presets.md#programs-and-sources) of `create` and `extract`, where a
program needs an approval first. The desktop app [runs them](#in-the-window)
after an archive was created or extracted there.

## Order

The actions always run in this order, whatever the order in a command or a
file:

1. the programs, one after another
2. the sources
3. show the result
4. the notification

The archive work has succeeded before the first one starts. A program finds the
sources where they were. After a program fails, the next programs do not run and
the sources stay. The result is still shown, and the notification says what was
not done. After an archive operation that failed, was stopped or had nothing to
change, no action runs.

A stop that comes when the result is complete already cannot take the result back,
but it does stop the actions: no program starts, and every source is kept.

## When a source may move

What the sources are depends on the operation:

| Operation | Sources |
| --- | --- |
| `create`, `update` | The selected files and folders |
| `extract` | The archive, with every volume of its set |
| Any other saved change (delete, rename, comment, …) | None. A plan that moves sources is refused |

### Files that were put into an archive

Saving an archive already verifies it. Before a source moves, ArcForge reads the
published archive again and compares it with the disk:

- every entry that came from the source is read with its checksum
- every source file is opened again, without following a link, and must be the
  file the archive was planned from: the same file, size, time and permissions
  before and after the read
- its SHA-256 must be the one of the entry
- a folder must hold what went into the archive and nothing else

A link, a file that a filter left out or a file that appeared in the meantime
keeps the whole folder it is in. Each selected item is judged alone, so one that
changed does not keep the others. With `--each`, an input is compared
with its own archive.

An archive in several files gets its names first and is opened again for the
comparison. When that does not work, the archive is there all the same: the
sources stay with the reason, and the programs, Show in the file manager and
the notification run as they do otherwise. After Cancel nothing runs.

### An archive that was extracted

The archive moves only when **every required entry** was extracted. Required are
all files, folders and links in the archive. The reason one is missing does not
matter. Each of these keeps the archive:

- a selection of entries, or an entry that was left out
- a file that was skipped because one exists, or because the existing one is newer
- a link that was not created
- an older version of an entry that the archive holds twice
- macOS metadata that was left out or applied only in part

Not required are folders that a flat extraction or Skip Empty Folders leaves out.
They hold nothing of their own. Not required is also a `._` file with nothing but
attributes that macOS gives each file itself (`com.apple.provenance`,
`com.apple.rootless`, `com.apple.macl`). The `tar` of macOS stores one for every
file, folder and link. A warning alone, for example about a time that could not be
set, does not keep the archive either.

Right before the archive moves, ArcForge looks at everything that came out of it
again. Each file must still be there with the size and time it had after the
extraction, and each folder and link too. A program of the plan ran in between,
and Try Again can come much later. When something is gone or has changed, the
archive stays, because it may be the only whole copy.

Some archives never move, and the command is refused before it starts: one inside
another archive, a list recovered by a scan, an archive after a program or other
data in its file, a TAR without its end marker, an archive with data after its
end, and one opened through a link.

The volumes of a set move together or not at all. No volume is removed before
every one is in its new place. Recovery volumes (`.rev`) are not read for an
extraction, so they stay.

### Right before the move

A path can name another file by then. So the check is repeated for each source
right before it moves: the same file, with the same content stamp. One that was
replaced or changed stays, and the report says so.

On one volume a source is renamed, and nothing in the folder is replaced. To
another volume it is copied under a hidden name, the copy is compared with the
SHA-256 from the check, put in place, and only then is the source removed. Each
file is looked at once more right before it is removed, and one that has changed
stays.

Times, permissions, the owner and extended attributes go with the copy. A source
whose attributes or owner cannot be carried stays. Three things do not keep it:

- attributes that the system gives each file itself: the three of macOS above,
  and the labels and checksums of Linux (`security.selinux`,
  `security.SMACK64`, `security.apparmor`, `security.ima`, `security.evm`)
- the address a download came from on Linux (`user.xdg.origin.url`,
  `user.xdg.referrer.url`), which is carried where the volume can hold it
- the creation time, which macOS and Windows set on the copy where the volume has
  one. Linux has no way to set it, so there the copy has a new one

A file or folder that is locked on macOS (Locked in Finder, or `chflags uchg`)
stays, and is not copied first. When the copy is complete but the source cannot be
removed, the report names both. It also names a copy that did not get complete and
could not be removed.

The Trash is the system's: `NSFileManager` on macOS, the Recycle Bin on Windows,
and `gio trash` on Linux. Where a volume has no Trash, the move fails and the
source stays. ArcForge does not fall back to deleting.

## Programs

The Mac App Store edition does not run programs, because the App Sandbox refuses
the ones a user installed ([reason](mac-app-store-capabilities.md#what-is-left-out)).
A command with a program step is refused there before the archive work starts, and
the other actions work as here.

A program is started directly from a full path, with an array of arguments.
There is no shell, so nothing is expanded or split, and the path is not looked up
in `PATH`. Three arguments stand for a value when they are the whole argument:

| Argument | Value |
| --- | --- |
| `{archive}` | The archive that was written or extracted. Of an archive in several files, the one that opens it: `.001`, the `.zip` of a split ZIP, or the first RAR volume. Refused when a command writes several |
| `{result}` | The archive that was written, as `{archive}` has it, or the folder of an extraction |
| `{operation}` | `create`, `update`, `edit` or `extract` |

The paths are full paths, so a name that starts with `-` is never read as an
option. Another word in braces is an error. Write `{{archive}` for the text
`{archive}`.

The program gets one JSON document on its standard input:

```json
{
  "kind": "arcforge.post_action_context",
  "version": 1,
  "operation": "create",
  "archives": [
    {
      "path": {"display_path": "/out/a.zip", "native_path": {"encoding": "unix-bytes", "hex": "2f6f75742f612e7a6970"}},
      "files": [{"display_path": "/out/a.zip", "native_path": {"encoding": "unix-bytes", "hex": "2f6f75742f612e7a6970"}}],
      "encrypted": false
    }
  ],
  "result": {"display_path": "/out/a.zip", "native_path": {"encoding": "unix-bytes", "hex": "2f6f75742f612e7a6970"}},
  "sources": [{"display_path": "/in/a", "native_path": {"encoding": "unix-bytes", "hex": "2f696e2f61"}}]
}
```

`display_path` is for people and has its control characters escaped. A script
uses `native_path`, which holds every name exactly, also one with a newline. The
document never has a password or a name from inside an archive. A program need
not read it.

ArcForge never takes the program, its script or the place of either from the
archive. What the user's program does with the files it is given is up to that
program: one that runs what it finds in the folder runs what the archive brought.

- nothing in an archive is read as a plan, an option or an argument
- a program inside the folder of the extraction is refused
- the program's file must be the same after the archive work as before it
- an argument that names something inside the folder of the extraction is refused
  for every program, also as a part of it (`--require=FILE`, `-IFOLDER`, a class
  path). It is checked before the work and again right before the program starts.
  `{archive}` and `{result}` are the way to pass these paths
- an interpreter that is given a placeholder needs a script of the user before it:
  an existing file, which is not an option or the value of one
- the program starts in the home folder, not where the files were extracted

The last rule but one is for the shells, Python, Perl, Ruby, Node.js, Deno, Bun,
PHP, Lua, Tcl, Java, `osascript`, the script hosts of Windows and PowerShell, also
through `env`, `nohup`, `nice`, `time`, `timeout`, `sudo`, `busybox` and `toybox`.
Program text in an argument (`-c`, `-e`, `-Command`) and a module name (`-m`) are
refused together with a placeholder, and so is an option ArcForge does not know,
since it cannot tell then which argument is the script. `cmd`, `wsl`, `ssh`,
`xargs`, `rundll32`, `regsvr32` and `msiexec` take no placeholder at all. An
interpreter that would read its program from the standard input is always refused,
because the document above is there.

```sh
--after-run /usr/bin/python3 --after-run-argument /Users/me/bin/upload.py \
  --after-run-argument '{archive}'
```

The limits of a program:

| Limit | Value |
| --- | --- |
| Time | 10 minutes, or what the plan says, up to 7 days |
| Output kept in the report | The last 64 KiB of each stream. The rest is read and dropped |
| Programs in a plan | 16, with at most 256 arguments each |

When the time is over or the user stops the command, the program ends with
everything it started: on macOS and Linux with `SIGTERM` and, a second later,
`SIGKILL`; on Windows at once, through a job object. The same happens when the
terminal closes. A second Ctrl+C ends the command at once, and the program with
it. On macOS and Linux, a
process that detached itself completely (a new session and another parent) is not
found. What a program leaves running after it ended by itself goes on.

Do not put a password into an argument or a plan. Other programs of the computer
can read the arguments of a running one, and ArcForge shows them before the work.

## Command line

| Option | Action |
| --- | --- |
| `--after-trash-sources` | Move the sources to the Trash |
| `--after-move-sources DIR` | Move the sources into an existing folder |
| `--after-run PROGRAM` | Run a program. A relative path starts at the current folder |
| `--after-run-argument TEXT` | One argument of it; repeat in order |
| `--after-run-limit SECONDS` | Its time limit |
| `--after-reveal` | Show the result in the file manager |
| `--after-notify` | Show a notification. Not on Windows, where only the desktop app can show one |
| `--after-plan FILE` | Read a plan instead. The other options cannot be combined with it |

`create`, `extract` and the commands that save an archive take them. Others refuse
them as invalid usage. `update --mode sync` refuses to move the sources, since its
archive follows the folder.

```sh
afc create Reports.zip Reports --after-move-sources Archived
afc extract Photos.part1.rar --output Photos --after-trash-sources --dry-run
afc create site.7z Site \
  --after-run ./upload.sh --after-run-argument --quiet --after-run-argument '{archive}'
```

A plan that cannot be carried out is refused before any work, with exit code 2:
a missing program or folder, an archive that would be saved into a source, no
Trash, or no desktop session for a notification.

Before the work the command says on standard error what will follow. With `--json`
that is one line, `{"kind":"post-actions","data":{"plan":…,"actions":[…]}}`. With
`--dry-run` it is part of the result instead, and nothing runs.

### Plan files

```json
{
  "version": 1,
  "programs": [
    {"program": "/usr/local/bin/upload", "arguments": ["--quiet", "{archive}"], "time_limit_seconds": 900}
  ],
  "sources": {"action": "move", "folder": "/Users/me/Archived"},
  "reveal": true,
  "notify": false
}
```

Only `version` is required. `action` is `keep`, `trash` or `move`. Paths are full
paths. One that is not valid Unicode is written as
`{"encoding": "unix-bytes", "hex": "…"}`, or with `windows-utf16le`. A plan of a
newer version, with an unknown field or over 256 KiB is refused, never read in
part.

### Results

The result of the archive work does not change when an action fails. The JSON
document of the command has both, the actions in `data.post_actions`:

```json
{
  "plan": {"version": 1, "programs": [], "sources": {"action": "trash"}, "reveal": false, "notify": false},
  "succeeded": false,
  "steps": [
    {
      "step": "sources",
      "status": "failed",
      "reason": "…",
      "attempts": 1,
      "sources": [{"path": {"display_path": "/in/a", "native_path": {"encoding": "unix-bytes", "hex": "2f696e2f61"}}, "result": "kept", "reason": "changed", "detail": "…"}]
    }
  ]
}
```

| Field | Values |
| --- | --- |
| `status` | `succeeded`, `failed`, `cancelled`, `not_run` |
| `result` of a source | `trashed`, `moved` (with `destination`, and `copied` for another volume), `kept` |
| `reason` of a kept source | `incomplete`, `not_verified`, `changed`, `refused`, `cancelled` |
| `copy` of a kept source | Where a complete copy of it is. Only when there is one |
| `unfinished_copy` of a kept source | Where a copy that did not get complete is, when it could not be removed |
| `program` of a step | `exit_code`, `stdout`, `stderr`, `output_truncated` |

Exit codes:

| Situation | Exit code | Document |
| --- | --- | --- |
| Everything was done | 0 | stdout |
| The archive work succeeded, an action was not done | 19 | stdout |
| An extraction left out entries that ArcForge cannot read, or could not read the archive to its end, so the source stays | 11 | stdout |
| The archive work failed | The command's own code | stderr |
| A signal stopped the actions | 130, 143 or 129 (the terminal closed) | stdout, with the finished archive |

A command does not try again by itself. The core's `PostActions::retry` repeats
one failed or stopped action and nothing else: the archive is not written again,
a program that succeeded does not run again, and sources that moved are left
alone. It is there for the [window](#in-the-window), which keeps the state.

## In the window

On macOS, editions with Automation offer **More Options > After Extraction…**.
Choose Finder or a notification for this extraction. A direct build also
lets you review and turn off programs already approved for this preset.
Review the command, arguments and time limit before applying the choices.
The App Store build omits programs. Cancel restores the previous choices.
The destination picker keeps them, and closing the sheet discards them.

Extract Selected and filtered extractions keep the original archive even
when the chosen entries happen to cover the whole archive. Only Extract
All without a filter can apply a preset's source action. The checks for
a complete result still apply.

Finder selects the files recorded by the Mac desktop extractor. Before
each reveal, including a retry, the worker verifies their identities.
Finder shows the destination folder when a file has changed identity,
the archive hides its names, or the complete set could not be recorded.

The archive operation ends as it always does, and its result stays as it is. The
actions follow on a thread of their own, not on the window's worker. The worker
does one thing at a time and a new task replaces the old one, but a program can
run for an hour. So the new archive can be opened, searched and edited meanwhile.
Actions after several operations can run at once.

| Situation | What the window does |
| --- | --- |
| Actions run longer than 400 ms | The status bar names the action, with Stop |
| Every action succeeded | One sentence in the status bar, one entry in Activity |
| An action failed | An alert says what failed, which sources stay and why. Try Again repeats the failed actions only |
| Stop | The actions end, and the sources that have not moved stay. An alert comes only when a source could not move for another reason, or a copy of one is left |
| Stop during the archive work, but the archive was complete already | No action runs and nothing moves. The status bar and Activity say so |
| The window closes or ArcForge quits | The actions are stopped as with Stop. The window waits until they have ended |
| The archive in the window moved into a folder | The window shows it at its new place |
| The archive in the window went to the Trash | The document closes. One with unsaved changes stays open and says so |

Each run has an entry of its own in Activity, named Afterward. It has the programs
with their exit codes and the sources that stay. It has no argument and no output
of a program, and no file name when the archive hides its names.

### Notifications

| System | Way | Not available |
| --- | --- | --- |
| macOS | Notification Center (`UNUserNotificationCenter`) | Outside of `ArcForge.app`, or when they are off in System Settings > Notifications |
| Windows | An icon in the notification area with its notification | Without a taskbar |
| Linux | `org.freedesktop.Notifications` | Without a desktop session or a notification service |

macOS asks the user before the first notification of ArcForge, at the time when
it is to be shown. Without an answer after 30 seconds the action has failed and
can be tried again. Stop and quitting end the wait at once. Until the user allows
them, in the question or in System Settings, macOS counts them as off.

On Windows the notification area works even for a portable copy without a
Start menu shortcut. The sender appears as **ArcForge** in notifications and
in Settings > System > Notifications. Windows cuts a title after 63 characters
and the message after 255.

Click the notification to restore the window where you started the operation.
If that window has closed, ArcForge looks for another visible archive window.
The icon goes away when you click it or quit. If the original window is in
front, the icon goes away about 10 seconds after the notification appeared.
Another archive window in front leaves the notification available.

The notification, Activity entry and updates to the list of recent archives
work even while the window is minimized.

## Known limits

- Copying one file to another volume is a single system call on macOS and
  Windows, which a stop cannot interrupt. The command line then ends after two
  seconds, as for any other work. The source is still there, and an unfinished
  copy with a hidden name (`.arcforge-…`) can stay in the folder.
- After a move to another volume, the source gets a hidden name beside its old
  place (`.arcforge-removing-…`) and is removed under that name. When ArcForge is
  killed at that moment, or the computer loses power, what is left of the source
  is still there under the hidden name. The copy in the new folder is complete by
  then. To have the source back at its old place, rename the hidden item to its
  old name; if a part of it is missing, take that from the copy. Finder shows
  hidden items with Shift+Command+Period.
- Access control lists of macOS folders and alternate data streams of Windows
  folders are not carried to another volume. Those of files are. On Windows the
  copy gets the access rights of its new folder, as with File Explorer.
- The system decides whether a notification is seen. The action counts as done
  in every case below.
- With Do Not Disturb on, Windows suppressed the banner but kept the icon in
  the notification area. Only one of the four package tests left an entry in
  Notification Center, the MSI on Windows Server 2025
  ([results](../screenshots/completion-alerts/windows/README.md#packaged-replay-with-the-fixes)).
- On macOS the command line shows it through `osascript`, as Script Editor. On a
  fresh account, macOS 14 and 26 dropped the first one and then allowed Script
  Editor by themselves, so the next ones showed. macOS 15 showed none and did
  not list Script Editor in System Settings > Notifications. There, run
  `display notification "test"` once in Script Editor itself and answer Allow;
  afterward the command line's notifications show
  ([evidence](../screenshots/completion-alerts/macos/README.md)).
- Brotli stores no checksum. Its archive is compared through the SHA-256 of the
  data that was read from it.
- `--max-read-bytes` and `--time-limit-seconds` limit the archive work, not the
  actions after it.
