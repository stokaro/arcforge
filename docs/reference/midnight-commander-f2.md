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

## Prepared read-only archive views

On macOS and Linux, `arcforge-cli mc prepare-view PRIVATE-DIRECTORY ZIP`
writes a mode-`0400` `.afview` descriptor and prints its absolute path.
Use an existing private directory. The descriptor preserves the native
archive path, the identity and revision at preparation, and the selected
filename decisions. Its name is derived from these contents. Pass the
same filename options as `inventory` to prepare an explicitly decoded
view, including an optional filename profile. An unresolved legacy name
requires a separate decision before the view can be prepared.

The host must be tested for failure propagation, refusal of mutations, and
source revalidation on cached reads. The F2 installer leaves extfs
configuration and existing archive associations intact.
See [host qualification](https://github.com/stokaro/arcforge/issues/28),
[read-only panel state](https://github.com/stokaro/arcforge/issues/293),
and [cached reads](https://github.com/stokaro/arcforge/issues/295).

### Build a compatible host

Use the separate compatibility build on macOS or Linux. The build needs
Python 3, a C toolchain, GNU Make, tar with XZ support, patch, pkg-config,
development files for GLib and S-Lang, and an executable `/tmp`. On
macOS, use the Xcode Command Line Tools with GLib and S-Lang available
to pkg-config. On Debian, the verified build used
`build-essential`, `patch`, `xz-utils`,
`pkg-config`, `python3`, `libglib2.0-dev`, `libslang2-dev`, and
`libpcre2-dev`.

Download the [upstream 4.8.33 release archive](https://ftp.osuosl.org/pub/midnightcommander/mc-4.8.33.tar.xz).
Run from the ArcForge source checkout as a regular user. Choose a new
absolute prefix with an existing parent directory. Use the permanent
location because the host records its data and configuration paths at
build time. The prefix's filesystem must support exclusive rename. On
Linux, the build also needs a C library that exposes `renameat2`.

```sh
host_prefix="$HOME/.local/arcforge-mc-4.8.33"
mkdir -p "$(dirname "$host_prefix")"
python3 scripts/build_mc_compat_host.py --archive /path/to/mc-4.8.33.tar.xz \
  --prefix "$host_prefix"
```

The recipe checks the official source digest, applies the pinned
[GPL compatibility patch](../../integrations/midnight-commander/host/README.md),
and installs the result at the requested prefix. Build provenance and
the accompanying source patch and license are at
`share/arcforge-mc-compat/` under that prefix. Build tools and system
libraries determine the executable bytes on each platform.

### Qualify and open the view

Stock MC 4.8.33 fails compatibility checks for this archive-panel path.
Use the separately built host for prepared views. Stock MC can run the
F2 extraction workflow.

Qualify the exact host, CLI, and launcher with Python 3.10 or later on
macOS or Linux. Run the following from the source checkout as a regular
user. Use a fresh directory for each run and keep the artifacts local.

```sh
mkdir -p .research
evidence_dir=$(mktemp -d .research/mc-qualification.XXXXXX)
python3 scripts/qualify_mc_host.py --mc "$host_prefix/bin/mc" \
  --arcforge-cli /path/to/arcforge-cli \
  --terminal-logs "$evidence_dir/terminal" > "$evidence_dir/report.json"
```

The report records the platform, host version, component hashes, and
results from disposable profiles and synthetic fixtures. Once argument
validation succeeds, status 0 means the host passed the extfs failure
matrix and adapter checks for viewing, copying, rejected writes, and
cached reads. Status 1 means the harness could not validate the run.
Status 2 means the tested pair did not qualify. A report applies to the
recorded executable and launcher bytes on the tested platform.

The verified build pairs on macOS arm64 and Debian x86_64 passed 21
host scenarios and 11 adapter checks each. Use a fresh passing report
for the exact host and CLI installed on the current system.

Open the prepared descriptor with the same tested MC and CLI in a terminal.

```sh
arcforge-cli mc open-view /absolute/path/to/view.afview \
  --mc /absolute/path/to/mc --qualification "$evidence_dir/report.json"
```

Use a report you generated locally. ArcForge matches the report against
private copies of the MC and CLI executables and loads the
[uarcforge callback](../../integrations/midnight-commander/uarcforge)
in the session profile. This keeps both executables on the tested bytes
during upgrades. Qualification exercises the same launch path with F3
and F5, so the tested host must work from that profile.

The command requires the foreground terminal. Quit with F10 to close the
session and remove its temporary profile. MC displays any archive or
view errors in the terminal, and the launcher returns MC's process
status. Requalify after changing the host, CLI, or callback.

### Install the descriptor association

Use the tested ArcForge CLI from its intended permanent location. The
optional association opens ArcForge's content-addressed `.afview` files
with Enter in the current MC. The action starts the separate, qualified
session described above. Quit it with F10 to return to the original MC.

```sh
report="$(pwd)/$evidence_dir/report.json"
arcforge-cli mc plan-view --host /absolute/path/to/qualified/mc --qualification "$report"
arcforge-cli mc install-view --host /absolute/path/to/qualified/mc --qualification "$report"
arcforge-cli mc plan-view --remove
arcforge-cli mc uninstall-view
```

By default, the installer discovers the profile from `mc` on `PATH`.
Use `--mc PATH` if you open it with a different executable. `--host`
selects the qualified executable that opens the view. Keep the report
and both executables at the paths shown in the plan. To change one of
them, qualify the pair again and run `mc install-view` with the updated
paths. Restart the original Midnight Commander after each actual edit.

The installer copies the complete stock `mc.ext.ini` when the user has
no override. It adds the descriptor rule after the existing match groups,
preserving their order and actions, including ZIP, TAR, and text actions.
The plan reports a literal `.afview` rule as a conflict. An earlier
matching regex keeps precedence. Changes inside the owned block require
manual reconciliation. Each edit to a user file keeps
its previous bytes in a mode-`0600` `.mc.ext.ini.arcforge-backup-*`
file. Uninstall keeps later edits and restores the stock associations
when ArcForge's generated override is otherwise unchanged. To remove an
association after MC is unavailable, pass the recorded `--config-dir`.

The listing contains regular stored or deflated members and their explicit
or inferred directories. Modes, owner/group IDs, link counts and dates are
synthetic MC metadata. F3 and F5 use the exact member path and verified
temporary export. MC owns final F5 placement, metadata and conflict
handling. The adapter rejects edit, delete, and other write callbacks.
The host may still display commands for these actions. Use direct ArcForge
extraction if the view contains a colliding, unresolved, or unsupported name.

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

A decoder takes the memory the archive's data needs, as with the CLI. An
archive whose decoder needs more than the memory available, such as a file
made with `zstd --long=31`, is reported in the batch with the amount and
the way to decode it anyway, and nothing is written for it:

```text
long.txt.zst: decoding needs 2 GiB of memory, and 1 GiB is available now
  To decode it anyway, extract it with arcforge-cli extract and --max-memory-bytes 2149842945.
```

The amount is what the decoder takes: for this 2 GiB window, ruzstd's
buffer and tables come to 2,149,842,945 bytes.

`--max-memory-bytes N` in the menu command sets the most one decoder may
take, whatever is available, as the CLI option does.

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
