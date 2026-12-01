# Extract with ArcForge in Midnight Commander

The F2 menu action runs ArcForge's ZIP extraction in the foreground. With
marks, it extracts the marked batch. With no marks, it extracts the current
archive. Each archive gets a new directory named after its filename stem.
Completed and partial output stays in place. Existing destinations cause
an error, and the action preserves the archive bytes and the marks.

## Install for one user

Run the CLI from its intended permanent location. Plan and installation
support native macOS and Linux builds of Midnight Commander 4.8.33.

```sh
arcforge-cli mc plan
arcforge-cli mc install
arcforge-cli mc plan --remove
arcforge-cli mc uninstall
```

The plan reports the effective menu and association sources, the CLI
that the action will run, and the backup needed for an edit. It queries
the installed MC in a disposable profile so a plan leaves the target
profile untouched. Use `--mc PATH` if MC is outside `PATH`. Use the same
`HOME`, `MC_PROFILE_ROOT`, and absolute XDG settings as MC, or specify the
absolute `--config-dir` and `--data-dir` overrides for an intentional
target. The configured MC supplies system paths. [MC path discovery](https://github.com/MidnightCommander/mc/blob/4.8.33/lib/mcconfig/paths.c#L105-L172)

Installation adds one marked action to the user menu. When a system or
legacy menu supplies the defaults, the installer copies it into the new
user menu and appends the action. Existing menu actions remain usable.
An unchanged installation is a no-op. Run `mc install` from the updated
CLI if it moves or a matching helper is unavailable. Reopen F2 to load
the change. A trusted `.mc.menu` in the open directory takes precedence
over the user menu. Change directories or add the action to that menu
if the project needs it.

Before each actual edit to an existing menu, the installer retains its
previous bytes in a mode-`0600` `.menu.arcforge-backup-*` file in the same
config directory. Removal keeps unrelated edits and lets MC read its
fallback again when ArcForge's copy is unchanged. For removal after MC
has been uninstalled, pass the recorded `--config-dir`. For an edited
ArcForge block, review the backup and remove the marked block manually
or repair it before retrying. Menus with symlinks or extended ACLs require
manual setup to preserve the original file and its access rules.

For manual setup, review the [menu fragment](../../integrations/midnight-commander/extract.menu)
and use the matching `arcforge-cli` on `PATH`. The installer leaves
`mc.ext.ini` and the existing ZIP, TAR, and other file associations in
place. Descriptor and extfs associations require compatible host and
adapter behavior. WSL, FreeBSD, and Windows MC ports remain unverified.

## Menu and terminal choices

Press F2 and choose **Extract with ArcForge**. The output prompt offers
the opposite panel as the Enter default when it resolves to an openable
local OS directory. A VFS panel requires an explicit local folder path.
Enter a codec such as `cp850` for the names inside the archives, or accept
the automatic policy. The working directory and both sides of the
selection are checked before extraction.

For automation using the same menu input, `--other-panel` and
`--destination DIR` select the destination without a prompt. The filename
policy uses the regular `--filename-encoding` and
`--filename-encoding-mode` options. The `--interactive` action requires the
foreground terminal before reading a reply.

For direct extraction without the menu, use the normal CLI.

```sh
arcforge-cli extract --output extracted --filename-encoding cp850 -- archive.zip
```

## Reports and cancellation

The action prints its report path and persists the item-by-item results
under `$XDG_STATE_HOME/arcforge/mc-reports` when `XDG_STATE_HOME` is an
absolute path. The default on Linux is
`~/.local/state/arcforge/mc-reports`. On macOS it is
`~/Library/Application Support/arcforge/mc-reports`. Reports contain
filename and destination information for the local account. The dedicated
report directory is private, and new report files use mode 0600.

Ctrl+C during extraction requests cooperative cancellation between
bounded reads and writes. The report records canceled work, preserved
output, and each remaining archive skipped. The action returns 130 when
it stops for cancellation, 4 for failed or skipped work, 2 for invalid
input, and 1 for a report or integration setup failure. Success returns 0.
Forced process termination can leave an unfinished report. A filesystem
call blocked by the OS can delay cooperative cancellation.

## Filename transport decision

For this action, the tested host is Midnight Commander 4.8.33 on macOS
arm64 and Debian 13 amd64. Support depends on the menu's quoted macro
grammar and a POSIX `/bin/sh` with quoted here-documents.

A real F2 comparison with two distinct names, `a<LF>b.zip` and `ab.zip`,
showed that passing the macro as shell arguments can select the wrong
archive. The MC-quoted macro prefixes LF and every literal pipe with a
backslash. The menu takes that quoted data through a quoted here-document
with a pipe terminator. The shell preserves the body, and ArcForge decodes
the byte escapes and unescaped separators directly. The terminator and
section markers cannot occur as bare lines in MC's quoted data. The
reader caps input at 1 MiB and 4,096 selected names. This route was tested
with a 600-name batch, line feeds, carriage returns, embedded pipes,
quotes, Unicode, and non-UTF-8 Linux filenames.
[MC macro dispatch](https://github.com/MidnightCommander/mc/blob/4.8.33/src/usermenu.c#L501-L545)
[MC quoting](https://github.com/MidnightCommander/mc/blob/4.8.33/lib/util.c#L230-L289)
