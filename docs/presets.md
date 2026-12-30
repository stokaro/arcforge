# Presets

A preset is a named set of choices for creating archives or for extracting them ([#48](https://github.com/stokaro/arcforge/issues/48)). The desktop and the command line read the same presets from the same settings file and resolve them with the same function, so one preset gives one plan in both.

A preset sets only what it names. Everything else is decided as it would be without the preset.

## Editing a preset on Mac

In **Settings → Presets**, choose the list for new archives or for extracting. **New** and **Edit** open a draft. The name pattern shows the output filename for a sample input named Photos. For example, `Release-{name}` and 7z produce `Release-Photos.7z`. A filename you type in New Archive takes priority.

**Save** applies the preset, any change to its default and its Drop Bar choice together. The two lists have separate defaults. A running operation keeps its plan. If another window changed the same preset, reopen it to see the saved version. **Cancel** or closing the editor discards the draft, including a new password. ArcForge sends the password to Keychain only when you save.

## Which value wins

For each setting, the first of these that has a value decides:

1. the option given for this one operation, in its window or on the command line;
2. the preset;
3. the user's settings, where one exists: the ZIP write limits, the macOS metadata choice and the download mark;
4. what ArcForge does by itself.

The plan shows each value with its origin before the work starts: `option`, `preset`, `settings` or `default`. `--dry-run` prints it, and `--dry-run --json` has it in `data.preset`.

Three rules follow from that:

- Switching formats drops the old format’s level, volume size and recovery settings. The password choice still applies. For example, `--format 7z` with a RAR preset can protect the files and hide their names. With `--format zip`, the files can use a password, but a request to hide their names is refused.
- A filter is one value. A filter given for the operation replaces the preset's. The same goes for the actions afterward. `--entry` beside a preset with a filter is refused, as it is beside `--include`.
- A path given for the operation replaces the preset's destination, and whether one archive is made or one for each item.

## Use one in the window

**File > New Archive with Preset** and **Archive > Extract with Preset** list the saved presets. On macOS the menu of the toolbar's Extract button lists them too. **Extract with Preset** starts with the whole archive; choose the selected items in its window.

A preset fills in what the window would otherwise ask. Everything can still be changed there, and nothing is written before you start the operation:

- **A new archive** opens New Archive with every page filled in. The page **Purpose** names the preset, and another one or none can be chosen there. A preset with a folder saves there; if the name is taken, Create asks and offers a free one. The actions afterward are on the page **Save** and can be turned off for this archive. If the format cannot use the preset’s password, Create is off, and the page **Protection** offers a format that can, or no password. ZIP protects the file contents and leaves names visible. To hide names, choose 7z or RAR.
- **An extraction** opens its window with the folder and the choices of the preset, and names the preset, the filter and what follows. The choices are gone with that extraction: the next one starts with what you chose before. A preset that says whether times and permissions are restored answers the question about metadata. Entries that stay out because the filter needs a value the archive does not have are counted in the result. **Extract…** in [Select by Filter](filters.md#in-the-window) leaves out the filter of the default preset and uses its other choices, so it extracts what you saw in the list.

**Save as Preset…** at the end of the page **Save** in New Archive makes a preset from the choices in the window. It leaves out the password; the preset asks for one.

One preset of each kind can be the default, on its page in Settings or with `afc preset default`. **New Archive…**, **Extract All…** and **Extract Selected…** start with it, and **No Preset** in the menus starts without it.

A preset that cannot be used, or whose programs nobody has allowed on this computer, starts nothing. Its window opens and says what is wrong, at the page **Afterward** when its programs wait for you to allow them. A default preset like that is left out, and the window of the operation says so.

Settings > Presets makes, edits, duplicates, removes, imports and exports them.

On macOS, **Reset Settings** keeps your presets and their remembered
passwords. It clears the default presets, Drop Bar assignments and local
program approvals when those choices are available. Review a program and
approve it again before using that preset.

## Use one on the command line

```sh
afc create --preset Release --preset-destination ~/Reports --dry-run
afc create reports.rar ~/Reports --preset Release --level 5
afc extract archive.zip --preset Inbox
afc create reports.rar ~/Reports --preset-file release.json
```

`--preset-file` uses a preset from an exported file without saving it. Add `--preset NAME` when the file has several. Names are compared without regard to case in the settings, and exactly in a file. A name that the file has twice is refused.

Without an archive name, `--preset-destination` says that every argument is an input and that the preset names the folder and the file. With a name, the preset's format must match its suffix: with a preset for RAR, `reports.zip` is refused with exit code 2 before anything is written. A name without a suffix, or with one that no format has, takes the preset's format.

The command line uses a preset only when it is named. The default presets are for the desktop's windows; a script must not change when someone chooses another one there. A command without a preset reads no settings at all, and works as it did before presets existed.

There are options only for turning things on, such as `--solid` and `--flat`. Use another preset to leave out what a preset turns on.

```sh
afc preset list
afc preset show Release
afc preset import release.json
afc preset export Release --output release.json
afc preset rename Release "Release 2.1"
afc preset duplicate Release Nightly
afc preset remove Nightly
afc preset default Release
afc preset default --clear create
```

Each takes `--json`, except `export`, which writes JSON already. A `preset` command that fails exits with 4 and leaves the settings file as it was. `remove` with several names removes all of them or none. A preset that cannot be used in a `create` or `extract` exits with 2, as a wrong option does.

The settings are in `settings.json` in ArcForge's folder of the user's configuration. `ARCFORGE_PORTABLE_HOME` names another folder, for the desktop and the command line alike.

The file has at most 1 MiB. Versions of ArcForge before presets and saved filters refuse one of more than 64 KiB and start with the defaults, so keep the file small if you use such a version on the same computer. A file that is damaged, also one where `presets` or `filters` is not a list, is named in the error and is not written over.

## What is checked before the work

The plan is checked before anything is written, and every problem is named with its setting and what to do about it: a format this build does not write, a level or size out of range, an option the format does not have, a password for a format written without one, a choice for existing items that cannot apply, a folder that is gone or is not a full path on this system, macOS metadata that only macOS can apply, rules that are not valid, and a system without a credential store for a preset that needs one.

## Passwords

A preset never holds a password. It says one of three things:

| `password` | Create | Extract |
| --- | --- | --- |
| `{"use": "none"}` | No password | The preset brings none. The desktop asks for an encrypted archive as usual; the command line exits with 15 |
| `{"use": "ask"}` | Ask for a new one, typed twice | Ask when the archive needs one |
| `{"use": "stored", "id": "…"}` | Use the one in the system's credential store | Try it once, then ask. The desktop tries a password remembered for this archive first, and this one if there is none or the archive refuses it. For an archive inside another one it asks at once |

The `id` is 32 random hexadecimal digits that name an item in the [credential store](architecture.md#remembered-passwords). It says nothing about the password. On another computer, or after the item was deleted, the password is not there and is asked for. ArcForge deletes the item when no preset refers to it any more: after another choice for the password, a format without one, or the removal of the preset.

Nobody can be asked without a terminal. A create then fails and names `--password-stdin`, which replaces the password of any preset. An extraction goes on, and exits with 15 if the archive needs a password.

Anything else in `password`, such as the password itself, is refused when the preset is read. The message does not repeat what was written there, and neither do `preset list` and `preset show`.

## Programs and sources

A preset can name [actions for after the operation](post-actions.md), the same as the `--after-*` options: run a program, move the sources to the Trash or to a folder, show the result, show a notification. They run only after the archive work succeeded, and a `create` or `extract` whose actions were not all done exits with 19.

A program of a preset runs only when the user approved it on this computer:

- Importing a preset, opening its file or looking at it runs nothing. An imported preset is never approved, whatever its file says: the file has no place for an approval.
- On Mac, review the program paths, arguments and time limits on **Afterward**. Choose **Allow These Programs**, then **Save**. Editing any of those values requires fresh approval.
- The Mac App Store edition runs no programs. For a preset with programs, choose **Remove Programs** and **Save** before using it. Other actions such as notifications stay in the preset.
- The approval is kept beside the presets, as a SHA-256 digest of the programs, their arguments and their time limits. A change to any of them, in an editor or in the file, takes the approval away. Other changes to the preset do not.
- The command line refuses a preset with programs that are not approved, before it creates or extracts anything. `--allow-programs` allows them for one command. The preset of a `--preset-file` always needs it.
- `--dry-run` shows the programs, their arguments and what happens to the sources, and runs none of them.
- An `--after-*` option replaces all actions of the preset. What you type for one command needs no approval.

## Import and export

On Mac, choose **Import…** in Settings → Presets. ArcForge reads the whole
file before asking you to confirm the names. The sheet shows up to four,
with renamed presets first. Cancel leaves the settings file untouched.
Import adds the reviewed presets together. It never replaces a preset or
changes a default. If another window takes a name or fills the list before
you confirm, check the list and import again. The first imported preset
is selected after the save.

An exported file is JSON with one or more presets:

```json
{
  "version": 1,
  "presets": [
    {
      "name": "Release",
      "preset": {
        "version": 1,
        "kind": "create",
        "format": "rar",
        "level": 5,
        "volume_size": 100000000,
        "recovery_record": 3,
        "destination": { "place": "folder", "folder": "/srv/releases" },
        "gitignore": true,
        "filter": {
          "version": 1,
          "include": "everything",
          "exclude": { "name": { "test": "glob", "value": "*.log" } }
        },
        "password": { "use": "ask" },
        "encrypt_names": true
      }
    }
  ]
}
```

**An export has the paths of folders and the programs with all their arguments in it.** Read it before you give it to someone, and do not put a secret into an argument. Preset IDs, approvals and default choices stay on this computer. A saved password contributes only its credential ID to the export. If the destination store has no matching item, ArcForge asks before writing.

An import adds every preset of the file or none:

- A file has at most 1 MiB and 100 presets. The settings have room for 100 presets.
- A preset with an unknown word, a missing version or a value of the wrong type is refused, and the message gives its place in the file and its name. An unknown setting is not skipped, because the operation would then do something else than the file says.
- A preset of a newer version is refused, with its version.
- A name that is in use gets a number, such as “Release 2”. `--keep-names` fails instead.
- The settings file is replaced only after everything was read and added.

A newer ArcForge on the same computer may have saved presets this one cannot read. They are listed with the reason and cannot be used here. They stay in the settings unchanged, can be renamed and removed, and are exported as they are. A damaged preset is listed and kept too, but not exported, because what is wrong in it may be a password someone typed there.

## The JSON of a preset

`version` and `kind` (`create` or `extract`) are required. ArcForge reads versions 1 to 4. A creation preset with a name pattern needs version 2, an extraction preset that asks about macOS metadata version 3, and a creation preset with volumes for another format than RAR version 4. Without them a preset has version 1. The transfer file around the presets stays at version 1. An older reader refuses to import a preset of a version that it does not know, and preserves an existing one in Settings without using it.

For both kinds:

| Member | Value |
| --- | --- |
| `destination` | `{"place": "ask"}`, `{"place": "beside"}`, or `{"place": "folder", "folder": PATH}` with a full path |
| `filter` | The rules of a filter, as `--filter` reads them |
| `password` | See [Passwords](#passwords) |
| `after` | The actions for afterward: `{"version": 1, "programs": [{"program": PATH, "arguments": ["{archive}"], "time_limit_seconds": 60}], "sources": {"action": "keep"}, "reveal": false, "notify": true}`. `action` is `keep`, `trash`, or `move` with a `folder` |

A path that is not valid Unicode is written as an object with its `encoding` and its bytes in `hex`.

For `create`:

| Member | Value |
| --- | --- |
| `format` | The word `--format` takes: `zip`, `cab`, `wim`, `7z`, `rar` (RAR 5), `rar4`, `tar`, `tar.gz` and the other compressed TARs, `gzip` and the other single-file formats |
| `compression` | ZIP: `stored` or `deflate` |
| `level` | A number in the range of the format, or `"smallest"` for RAR 5 |
| `zip64` | ZIP: whether ZIP64 may be written where it is needed |
| `tar_format` | TAR: `ustar`, `pax` or `gnu` |
| `solid` | `true` or `false` for 7z or RAR |
| `dictionary_size` | 7z LZMA2 dictionary ceiling in bytes, a power of two from 4,096 to 16,777,216 |
| `threads` | Maximum LZMA2 workers for a 7z block, 1 through 4 |
| `solid_block_size` | Group whole files up to this many bytes, 1 through 268,435,456. Requires 7z with `solid` set to `true`. |
| `volume_size` | The most bytes of a volume, for [an archive in several files](zip-browser.md#archives-in-volumes). From 65,536 on, or any size for RAR. Another format than RAR makes the preset version 4 |
| `volume_kind` | ZIP: `native` for a split ZIP (`.z01`, `.zip`), the default, or `numbered` (`.zip.001`). Version 4 |
| `recovery_record` | RAR: percent of the archive |
| `recovery_volumes` | RAR 5 volume sets: `{"count": N}` or `{"percent": N}` |
| `outputs` | `one` archive, or one for `each` selected item |
| `name_pattern` | One `{name}` with optional text on either side. Creation presets only, version 2. |
| `gitignore` | Leave out `.git` and what `.gitignore` files name |
| `encrypt_names` | Encrypt the listing with a password for 7z or RAR. ZIP keeps names visible. |

See the [ZIP and 7z settings](verification/creation-settings.md) for examples,
fixed limits and how to read the resource estimate.

For `extract`:

| Member | Value |
| --- | --- |
| `placement` | `new_folder` in the destination, or `existing_folder` |
| `existing_files` | `stop`, `skip`, `replace`, `keep_both` or `keep_newer` |
| `existing_folders` | `merge`, `skip`, `keep_both` or `stop` |
| `flat` | Extract files without their folders |
| `skip_empty_folders` | Leave out folders that would stay empty |
| `preserve_metadata` | Restore the exact permissions, and check them and the times |
| `apple_double` | `ask`, `apply`, `keep` or `skip` for the macOS metadata in `._` files. `ask` needs version 3. A command cannot ask and uses the [default of the system](apple-double.md#ask) |
| `leave_out_download_mark` | Do not pass the archive's download mark on |

### Names in a folder the preset chose

On the **General** page of a creation preset, leave **Name pattern** blank to keep the usual names. To add a prefix or suffix, include `{name}` exactly once. For a pattern, ArcForge uses the same Unicode spelling (NFC) for the source name in both output modes. It appends the extension for the chosen format. The page **Save** shows the proposed name. A name entered there or supplied to `afc create` takes precedence. For separate outputs, an explicit path chooses the destination folder and the pattern still names each file.

For example, save this transfer file as `weekly.json`.

```json
{
  "version": 1,
  "presets": [{
    "name": "Weekly",
    "preset": {
      "version": 2,
      "kind": "create",
      "format": "7z",
      "destination": { "place": "beside" },
      "name_pattern": "Weekly-{name}-final",
      "password": { "use": "ask" },
      "encrypt_names": true
    }
  }]
}
```

Run these commands from a folder with the two source files. A dry run asks for no password and writes nothing. Remove `--dry-run` to create the archive. With this preset, creation asks for a password and protects the listing as well as the contents.

```sh
afc create --preset-file weekly.json --preset-destination Reports/notes.txt --dry-run
afc create --preset-file weekly.json --preset-destination Reports/notes.txt Reports/summary.txt --dry-run
```

| Selection | Result in the destination folder |
| --- | --- |
| `Reports/notes.txt` | `Weekly-notes.txt-final.7z` |
| Two files in `Reports` | `Weekly-Reports-final.7z` |
| Files in different folders | `Weekly-Archive-final.7z` |
| One ZIP per item for the same two reports | `Weekly-notes.txt-final.zip` and `Weekly-summary.txt-final.zip` |

For the last row, choose ZIP, turn off name encryption and choose one archive for each item. With no rule, ArcForge keeps the existing numbering for duplicate input names. With a rule, two generated names that would collide on a case-insensitive system stop the plan. A pattern cannot include folders, extra braces or reserved filename characters. Each result must fit a single portable filename of at most 255 bytes including its extension. An existing output stops the operation before writing. Choose another destination or name to proceed.

[See the keyboard edit and both output names on macOS, Windows and Linux](../screenshots/preset-naming/README.md).

Extraction into a new folder uses the archive's name and `-extracted`. An existing folder still stops that operation.

## Not in a preset yet

- Bulk renaming of members inside an archive. A creation pattern names the output file only.
- Password protection for TAR archives.
- The compression methods of ZIP beyond Stored and Deflate, which ArcForge reads but does not write.
- Choices for one path of one extraction, skipping inputs with problems, the limits of a single command and the encoding of names. They depend on the archive or the inputs at hand.
