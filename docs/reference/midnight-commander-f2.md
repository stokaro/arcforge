# Extract with ArcForge in Midnight Commander

The F2 menu action runs ArcForge's ZIP extraction in the foreground. With
marks, it extracts the marked batch. With no marks, it extracts the current
archive. Each archive gets a new directory named after its filename stem.
Completed and partial output stays in place. Existing destinations cause
an error, and the action preserves the archive bytes and the marks.

## Menu and terminal choices

Use the [menu fragment](../../integrations/midnight-commander/extract.menu)
with the `arcforge-cli` executable from the same build on `PATH`. It can
be exercised in an isolated Midnight Commander profile. The regular
installer and uninstaller are tracked in [#30](https://github.com/stokaro/arcforge/issues/30).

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
