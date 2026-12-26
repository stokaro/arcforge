# Decision: one command-line program, `afc`

Status: accepted. The design is the owner's, in
[#860](https://github.com/stokaro/arcforge/issues/860).

The command-line program is `afc` (`afc.exe` on Windows). `arcforge` stays the
desktop application. The Cargo package is still `arcforge-cli`, with one binary
target named `afc`.

This is a break. There is no `arcforge-cli` wrapper, no alias for an old
spelling, no second parser and no deprecation period. ArcForge's own callers
moved in the same change. [The tables below](#old-and-new-commands) give the new
spelling of every command and option that existed, or the reason it is gone.

## The name

Four names were considered, and all four are used by some other program. The
[issue](https://github.com/stokaro/arcforge/issues/860) lists the evidence.
`afc` reads as ArcForge CLI, is not tied to one format, and the programs that
already use it are small. `arc` is an archiver in MacPorts, Scoop and Debian, so
it would replace a program of the same kind.

Because a foreign `afc` can exist, nothing that installs ArcForge replaces one:

- The macOS app (Install Command-Line Tool…) writes nothing over a file or link
  in `~/.local/bin` or `/usr/local/bin` that it did not make. Its report names
  what is there and gives the absolute path of the program in the app, which
  works without a link. When another `afc` comes first on ArcForge's `PATH`,
  the report after an install names it and that path too.
- The Windows installer puts `afc.exe` in ArcForge's own folder. It changes
  `PATH` only with `ADD_CLI_TO_PATH=1`, and then adds the folder at the end, so
  another `afc` keeps its place. The installer has no pages, so it cannot name
  that program; `afc doctor` does.
- The DEB and the RPM own `/usr/bin/afc`. dpkg and rpm refuse a file that
  another package owns, and the packages' pre-install scripts stop when
  `/usr/bin/afc` is a file or link that no package owns, which dpkg would
  otherwise replace. The message names the path.
- `afc doctor` names the program a shell runs for `afc` when it is not this one,
  and gives this one's path, in text and in `data.program` of its JSON.

ArcForge removes only what it can prove it made, which includes an
`arcforge-cli` link from an earlier version: on macOS the receipt that the app
wrote on the link must match; a package upgrade removes the file that the
earlier package owned; `afc mc menu install` and `afc mc view install` replace
the Midnight Commander blocks that `arcforge-cli` wrote, whose checksums say
they are ArcForge's, and `uninstall` removes them.

## One tree

`apps/arcforge-cli/src/cli` has one typed tree of commands, built with
[clap](https://docs.rs/clap). Parsing, usage lines, help, suggestions, shell
completion and the `commands` list all come from it. What an archive operation
means stays in `crates/core`.

`clap` is 4.6.10 and `clap_complete` is 4.6.12, both under MIT or Apache-2.0.
They need Rust 1.85, and ArcForge is pinned to 1.100.1. `clap` is compiled
without its `color` and `help` features: the help pages of
[#860](https://github.com/stokaro/arcforge/issues/860) have their own layout,
which depends on the width of the terminal, the system and sometimes the
format, so ArcForge writes them itself from the same tree. `clap_complete` is
used for its static scripts only.

A hand-written parser for each command was the state before this change. Each
parser had its own rules for repeated options and for values that start with a
hyphen, the manual was a separate text, and they had drifted apart.

The private entry points are in a tree of their own. ArcForge's callers use
them: `editor-saved`, `__mc-extract` and `__mc-extfs`. They are not in help,
suggestions, completion or `afc commands`.

## Rules

- **The archive comes first.** `afc create photos.zip photos/` names the new
  archive, then its inputs.
- **One meaning for each option.** `-o/--output` is the result on disk. `--into`
  is an existing folder to extract into. `--to` is a folder inside the archive.
  `-f/--format` is a file format. `-n/--dry-run` shows what would happen and
  writes nothing.
- **`--name value` and `--name=value` both work.** The second form takes a value
  that starts with a hyphen. `--` ends the options.
- **A command accepts only options that do something there.** Everything else is
  a usage error, exit code 2, before anything is opened or written.
- **A noun and a verb** when several operations belong to one feature:
  `names convert`, `mc menu install`. The frequent verbs stay at the top.
- **Names are never guessed.** A prefix of a command or option is an error. A
  suggestion is printed and never run.
- **`--dry-run` is the same command.** Remove it to apply what it showed. A
  review ID the next step needs is printed.

`-q/--quiet` leaves out notices, progress and the confirmation of a save.
Errors, warnings and reports that were asked for stay. `-v/--verbose` adds
notes to standard error: how an archive was opened, the format that was chosen
and the time it took. They cannot be combined. `--color auto|always|never`
applies to text for people, never to JSON or CSV. `--no-progress` keeps the
progress line away. Progress is never written to a redirected stream.

## The format of a new archive

1. `--format`, when it is given.
2. The format of `--preset`.
3. The longest suffix of the file name that ArcForge can write: `src.tar.gz` is
   a TAR in gzip, `notes.txt.gz` is one file in gzip.

`create` needs at least one input, so an empty archive is not written by
mistake. A name whose suffix belongs to another format is an error, also when a preset
chose the format: ArcForge does not put ZIP data in a file called `.7z`. A name
without a known suffix needs `--format`. `.rar` is RAR 5; `--format rar4` writes
RAR 4. A format other than the one the suffix tells is not needed for reading:
an existing archive is read by its content.

Before this change a create without `--format` wrote a ZIP whatever the name
was, and a wrong suffix was a warning.

## Old and new commands

`ARCHIVE` is the first argument of every command below that takes one.

| Old | New |
| --- | --- |
| `arcforge-cli`, `help`, `-h`, `--help` | `afc` and `afc -h` for one screen, `afc --help` and `afc help` for the full index |
| `version`, `-V`, `--version` | the same |
| `commands`, `doctor`, `formats` | the same |
| `list`, `info`, `preview`, `test`, `hash` | the same |
| `inventory` | the same |
| `create INPUT... --output ARCHIVE` | `create ARCHIVE INPUT...` |
| `create INPUT... --separate-into DIR` | `create --each DIR --format FORMAT INPUT...` |
| `create INPUT... --preset NAME`, with the folder from the preset | `create --preset NAME --preset-destination INPUT...` |
| `extract` | the same |
| `convert ARCHIVE --to FORMAT --output FILE` | `convert ARCHIVE -o FILE`, with `--format` when the suffix does not say it |
| `update`, `delete`, `rename`, `move`, `copy`, `comment`, `password` | the same |
| `new-folder ARCHIVE --name NAME --parent FOLDER` | `mkdir ARCHIVE FOLDER/NAME` |
| `filename-preview ZIP` | `names preview ZIP` |
| `filename-profile ZIP --output FILE` | `names export-profile ZIP -o FILE` |
| `convert-filenames ZIP` | `names convert ZIP` |
| `portable-cleanup ZIP` | `cleanup ZIP` |
| `export-listing ARCHIVE` | `export listing ARCHIVE` |
| `export-entry ARCHIVE` | `export entry ARCHIVE` |
| `check-volumes VOLUME` | `volumes check VOLUME` |
| `rebuild-volumes VOLUME` | `volumes rebuild VOLUME` |
| `repair`, `split`, `join` | the same |
| `preset list`, `show`, `import`, `export`, `rename`, `duplicate`, `remove`, `default` | the same |
| `mc plan` | `mc menu install --dry-run` |
| `mc install` | `mc menu install` |
| `mc plan --remove` | `mc menu uninstall --dry-run` |
| `mc uninstall` | `mc menu uninstall` |
| `mc plan-view` | `mc view install --dry-run` |
| `mc install-view` | `mc view install` |
| `mc plan-view --remove` | `mc view uninstall --dry-run` |
| `mc uninstall-view` | `mc view uninstall` |
| `mc prepare-view DIR ZIP` | `mc view prepare ZIP DIR` |
| `mc open-view DESCRIPTOR` | `mc view open DESCRIPTOR` |
| `mc prune-views DIR` | `mc view prune DIR` |
| `quicklook status` | the same |
| `editor-saved`, `__mc-extract`, `__mc-extfs` | the same, for ArcForge only and not listed |

New: `help [COMMAND... | TOPIC]` and `completion bash|zsh|fish|powershell`.

## Old and new options

An option that is not in this section has the same name and meaning as before.

### Every command

| Old | New | Reason |
| --- | --- | --- |
| `--output PATH` | `-o, --output PATH` | Short form |
| `--format NAME` | `-f, --format NAME` | Short form |
| `--dry-run` | `-n, --dry-run` | Short form |
| `--help` only for the whole program | `-h`, `--help` at every level | |
| none | `-q/--quiet`, `-v/--verbose`, `--color WHEN`, `--no-progress` | New, at every level |
| `--json` | the same, only on commands that can write JSON | See [machine output](#machine-output) |
| `--max-entries`, `--max-entry-bytes`, `--max-total-bytes`, `--max-read-bytes`, `--time-limit-seconds`, `--max-memory-bytes` | the same, on the commands that apply them | |

### Opening an archive

`--filename-encoding`, `--filename-encoding-mode`, `--filename-profile`,
`--entry-encoding`, `--recover-entry`, `--entry-name`, `--metadata-revision`,
`--open-as`, `--inner`, `--max-spool-bytes`, `--max-inner-depth`,
`--max-inner-decoded-bytes`, `--max-inner-temp-bytes`, `--sidecar`,
`--ask-password`, `--password-stdin` and `--scan-entries` keep their names.

| Old | New | Reason |
| --- | --- | --- |
| `--inner` and its limits on commands that save an archive | dropped there | An archive inside another is read-only, so those commands always failed |
| `--scan-entries` on commands that save an archive | dropped there | It was always refused |

### Choosing entries and files

`--entry`, `--include`, `--exclude`, `--kind`, `--larger-than`,
`--smaller-than`, `--older-than`, `--newer-than`, `--match-case`, `--filter`,
`--list-affected` and `--gitignore` keep their names. `--list-affected` was never
possible with `create` and `update`, which use `--dry-run`.

### create

| Old | New | Reason |
| --- | --- | --- |
| `--output ARCHIVE` | the first argument | The archive comes first |
| `--separate-into DIR` | `--each DIR` | Says what it does: one archive for each input |
| `--format rar5` | `--format rar` | One name for one format |
| `--format tgz`, `tbz2`, `txz`, `tzst` | `--format tar.gz`, `tar.bz2`, `tar.xz`, `tar.zst` | One name for one format. A file called `src.tgz` is still a TAR in gzip |
| no `--format`: ZIP | from the suffix | See [the format of a new archive](#the-format-of-a-new-archive) |
| none | `--preset-destination` | Says that every argument is an input and the preset names the folder. Without it the first argument is the archive |

`--compression`, `--level`, `--size`, `--tar-format`, `--solid`,
`--self-extracting`, `--volume-size`, `--recovery-record`, `--recovery-volumes`,
`--encrypt-names`, `--skip-problems`, `--zip-write-limits`, `--preset`,
`--preset-file` and `--allow-programs` keep their names.

`--volume-size` is for every format. `--volume-kind` chooses between the two
kinds of a ZIP, `native` (`name.z01`, `name.zip`) and `numbered`
(`name.zip.001`). The words say what the files are, and the first is the one
that the format defines. A name such as `out.7z.001` stands for `out.7z`.

For 7z, `--dictionary-size` and `--threads` tune LZMA2.
`--solid-block-size` controls how `--solid` groups files. See the
[writer settings and dry run](../verification/creation-settings.md).

### extract

`--into`, `--if-exists`, `--folders`, `--choice`, `--flat`,
`--skip-empty-folders`, `--preserve-metadata`, `--leave-out-download-mark`,
`--apple-double`, `--preset`, `--preset-file` and `--allow-programs` keep their
names.

### convert

| Old | New | Reason |
| --- | --- | --- |
| `--to zip\|7z\|tar` | `--format zip\|7z\|tar`, or the suffix of `--output` | `--to` is a folder inside an archive |

`--allow-comment-loss` and `--allow-encryption-loss` keep their names.

### Editing

`--in-place`, `--overwrite`, `--expect-rewrite`, `--expect-plan`, `--folder`,
`--to`, `--mode`, `--text`, `--text-file`, `--clear`, `--ask-new-password`,
`--new-password-stdin`, `--remove-password`, `--encrypt-names`,
`--no-encrypt-names`, `--comment-encoding` and `--comment-recovery` keep their
names.

| Old | New | Reason |
| --- | --- | --- |
| `new-folder --name NAME --parent FOLDER` | the path after the archive | One path says both |

### Reading and exporting

`--container`, `--csv`, `--max-bytes`, `--expect`, `--check`, `--view-revision`
and `--markdown` keep their names.

| Old | New | Reason |
| --- | --- | --- |
| `inventory --json` | dropped | An inventory is always JSON |
| `export-entry --json` | `export entry --json` | The command now writes text for people by default, as the others do. It wrote JSON before, with or without the option |

### split, join, repair and volumes

`--part-size`, `--sidecar` and the password options keep their names.

### Presets

`--keep-names` and `--clear create|extract` keep their names.

### Actions after the work

`--after-plan`, `--after-run`, `--after-run-argument`, `--after-run-limit`,
`--after-trash-sources`, `--after-move-sources`, `--after-reveal` and
`--after-notify` keep their names.

### Midnight Commander

| Old | New | Reason |
| --- | --- | --- |
| `plan --remove`, `plan-view --remove` | `uninstall --dry-run` | The preview and the change are the same command |
| `open-view --mc HOST` | `view open --host HOST` | `--mc` is the program that owns the profile, `--host` is the viewer |

`--mc`, `--host`, `--qualification`, `--config-dir`, `--data-dir` and `--all`
keep their names. A dry run starts with "Preview. No changes made." and says
what the change would do in the conditional ("Would write …").

## Machine output

The JSON documents have `schema_version` 2. [The command-line
contract](../automation.md#command-line-contract) describes them. These are the
differences from version 1:

| Version 1 | Version 2 |
| --- | --- |
| `commands`: an array of names, summaries and availability | an object with every command's path, arguments and options |
| A usage error: `exit_code`, `error.kind` and `error.message` | the same, with `reason`, `command`, `argument`, `suggestion` and `next` |
| `kind` `filename_preview`, `filename_profile`, `convert_filenames`, `convert_filenames_preview` | `names-preview`, `names-export-profile`, `names-convert`, `names-convert-plan` |
| `kind` `portable-cleanup`, `portable-cleanup-plan` | `cleanup`, `cleanup-plan` |
| `kind` `export_listing`, `entry_export` | `export-listing`, `export-entry` |
| `kind` `check-volumes`, `rebuild-volumes` | `volumes-check`, `volumes-rebuild` |
| `kind` `new_folder` | `mkdir` |
| `filename_resolution.preview_command`: `filename-preview` | `names preview` |

`doctor` has a new member, `program`: the path of this program, the programs
called `afc` on `PATH` in the order a shell tries them, and whether a shell
runs this one.

The inventory, the support matrix, presets, filters and post-action plans have
versions of their own, which did not change.

Exit codes mean what they meant. Code 3, a planned command that does nothing
yet, is no longer used: a command that does not exist is unknown, code 2.

## What was not done

- The old spellings give no hint of the new ones. An unknown command names the
  closest one that exists, and this page has the rest.
- There is no manual page. The text of `afc help` is the manual, offline and for
  the installed version.

## How it is checked

- Every help page, at 60, 80 and 120 columns and for Linux, macOS and Windows,
  is compared with the accepted text in `apps/arcforge-cli/tests/help`. A page
  names only commands and options that exist and loses no word when it wraps.
- Every example in the help runs against temporary fixtures, and every `afc`
  command in a code block of the documentation is parsed by the same tree.
- The completion scripts are loaded into Bash, Zsh, Fish and PowerShell where
  the shell exists; CI names the shells that must exist on each system.
