# Filters

A filter is a set of rules that chooses entries: by name, path, kind, size and date, with exceptions ([#47](https://github.com/stokaro/arcforge/issues/47)). The desktop and the command line run the same rules with the same function, so one filter takes the same entries in both.

A filter is not a search. The search field of the archive window hides rows and chooses nothing, the one over Files looks for files on disk, and neither changes a filter.

## In the window

**Edit > Select by Filter…** opens a window beside the archive (on Windows a dialog over it) with three parts:

- The filter: a new one, or one of the saved ones. Rules that are not saved stay until ArcForge quits: they are there again when you choose their filter again. **Start Over** drops them and goes back to the saved rules, or to an empty filter.
- The rules. Select a line to change it below the list. A group says whether all, any or none of its rules must be true. The first group says what to take, the second what to leave out. A group without rules takes every entry, or leaves nothing out.
- **Affected entries**: every file and folder the rules take, with the reason, under their number and size. Files that come with a matching folder are in the list too, with the name of that folder.

The list is made again after each change of the rules and of the archive: a staged rename, an Undo, another filename encoding, a reload. The value of a rule counts while you type it, and the archive is looked at when you pause for a quarter of a second, so a long word does not mean a pass over the archive for every letter. Until the list is there the buttons are off, so a button never acts on entries that were not on screen before the click. A list of more than 1,000 entries is split into parts. **Undecided** has the entries that stay out because the archive does not say what a rule asks for.

| Button | What it does |
| --- | --- |
| Select | Selects the entries in the archive window. It clears the search, goes to the top of the archive, opens the folders that hold them, and shows Columns and Icons as Outline, because these two show one folder at a time |
| Extract… | Selects them and asks where to extract, as Extract Selected does. The filter of a default preset does not count: what was in the list is extracted |
| Delete | Stages their deletion. Nothing is written before Save, and Undo brings all of them back at once |

On macOS, changing a rule or staging an archive edit disables the previous results right away. The next scan waits 250 ms after the last change. A negative size keeps the draft open and explains how to enter a nonnegative value.

Escape on macOS closes the rule editor and keeps the previous selection and search. Select returns keyboard focus to the matching rows and clears the text in the toolbar search field. Extract also clears that field when it reveals the matches.

A rule that is not finished or not valid says what is wrong, beside its value. Until it is corrected the filter takes nothing.

**Save as** keeps the rules under a new name. A saved filter changes only with **Save Changes** below the rules, which is on once they differ. **Settings > Filters** lists the saved filters, and renames, duplicates and removes them. **Copy as JSON** copies one in the form that `--filter` reads. The list starts with three filters that are right for every archive: the folders of version control systems, what macOS adds (`__MACOSX`, `.DS_Store`, `._` files), and empty folders. There is none for build products or temporary files, because their names depend on the project.

Saved filters are in `settings.json`. One from a newer ArcForge is listed with the reason it cannot be used, and stays in the file. When two ArcForge windows save filters, the file keeps those of both, and each window shows the other's when you go back to it.

## On the command line

`list`, `test`, `hash`, `extract`, `delete`, `create` and `update` take a filter:

```sh
afc list photos.zip --include '*.jpg' --larger-than 10MB
afc extract backup.zip --output docs --include 'docs/**' --exclude '*.tmp' --list-affected
afc delete backup.zip --kind empty-folder --output smaller.zip
afc extract backup.zip --output recent --newer-than 30d
afc extract backup.zip --output raw --filter raw-photos.json
afc create site.zip ~/Projects/site --gitignore --exclude '*.log'
```

| Option | What it takes |
| --- | --- |
| `--include GLOB`, `--exclude GLOB` | Names, or paths when the pattern has a `/` inside. A `/` at the end means folders only. Both can be repeated |
| `--kind KIND` | `file`, `folder`, `empty-folder`, `link` or `special`. Can be repeated |
| `--larger-than SIZE`, `--smaller-than SIZE` | Files by their uncompressed size |
| `--older-than WHEN`, `--newer-than WHEN` | Files by their date: an age such as `12h`, `30d` or `2w`, or a date such as `2026-01-31` |
| `--match-case` | Makes `--include` and `--exclude` distinguish capital and small letters |
| `--filter FILE` | The whole filter from a JSON file, in place of the options above |
| `--list-affected` | Prints the entries with their IDs and does nothing else. With `--json` it also has the counts, the reasons, the undecided entries and the revision of the archive |
| `--gitignore` | `create` and `update` only: leaves out what Git ignores |

One of the names, one of the kinds and every size and date must be true, and no `--exclude`.

- A filter that takes nothing makes `test`, `hash` and `extract` fail with exit code 4. Otherwise a wrong pattern would look like an archive that passed.
- A filter and `--entry` cannot be combined.
- `delete` refuses a filter that only excludes, because it would delete everything else.
- A filter that is not valid ends with exit code 2 before the archive is touched.

## What a rule is true of

- **Paths** start at the top of the archive, without a slash at either end, and use `/` on every system. For files on disk the path is the one the file gets in the archive.
- **Folders** bring what is in them. A name, path or kind rule that is true of a folder is true of everything in it. Rules of one group must be true of the same folder: "kind is folder" and "name is build" take what is in a folder named build, not in a folder that holds a file named build.
- **`none`** looks at the whole path. "Not `*.txt`" never takes a text file through the folder it is in.
- **A folder is taken only whole.** When something in it stays out, the folder's own record stays out too, so Delete never removes a folder around a file that the rules keep. A folder that has no record of its own in the archive is taken the same way.
- **Case** does not matter unless the rule says so. Composed and decomposed letters are equal, so a name from macOS and the same name from Linux match alike.
- **Sizes and dates** are those of the entry itself. They say nothing about a folder: such a rule never takes one, and excluding by one does not keep a folder out. A date without a zone, and a time that the ZIP records without one, are on this computer's clock.
- **Entries with the same name** are separate entries.

A value the archive does not have never takes an entry. One without a date is not older than 30 days, and "none of: older than 30 days" does not take it either: it is undecided, stays out and is listed. The same holds for an unknown size, for a name that cannot be read or is recorded in two ways, and for an exception that cannot be answered.

## Patterns

| Pattern | Meaning |
| --- | --- |
| `*` | Any text. In a path it stays in one folder |
| `**` | Any number of folders, between the slashes of a path |
| `?` | One character |
| `[a-z]`, `[!a-z]` | One character of a range, or one outside it |
| `{jpg,png}` | One of the texts |
| `\` | The next character means itself |
| `/` at the end | Folders only |

A pattern must match the whole name or path. A regular expression is found anywhere in it, unless it has `^` and `$`. Regular expressions have the syntax of the Rust [`regex`](https://docs.rs/regex/latest/regex/#syntax) crate, which has no look-around and no backreferences. In exchange the time of a search grows only with the length of the text, so no pattern can hang ArcForge.

## The JSON of a filter

```json
{
  "version": 1,
  "include": {
    "all": [
      { "path": { "test": "glob", "value": "photos/**" } },
      { "none": [{ "name": { "test": "regex", "value": "^IMG_\\d+" } }] },
      { "size": { "test": "larger_than", "value": 1000000 } },
      { "modified": { "test": "since", "value": "2026-01-31" } }
    ]
  },
  "exclude": { "name": { "test": "ends_with", "value": ".tmp", "match_case": true } }
}
```

`version` and `include` are required, `exclude` is not. A rule is one of:

| Rule | Value |
| --- | --- |
| `"everything"` | True of every entry |
| `name`, `path` | `test` (`is`, `contains`, `starts_with`, `ends_with`, `glob`, `regex`), `value`, and `match_case`, which is false unless given |
| `kind` | `"file"`, `"folder"`, `"empty_folder"`, `"link"` or `"special"` |
| `size` | `test` (`larger_than`, `smaller_than`, `is`) and `value` in bytes |
| `modified` | `test` (`before` and `since` with a date, `older_than` and `newer_than` with an age) and `value` |
| `all`, `any`, `none` | A list of at least one rule |

A date is `2026-01-31`, `2026-01-31 18:00`, or `2026-01-31T18:00Z` with an offset, in the years 1 to 9998. The name of a time zone in brackets, as in `2026-01-31T18:00[America/New_York]`, is refused: write the offset, such as `2026-01-31T18:00-05:00`. An age is a number of hours, days or weeks: `12h`, `30d`, `2w`.

A word that is not in these tables is an error, and so is a newer version: a rule that was skipped would change what the filter takes. A message names the rule by its place, counted from 1, such as `include.all[2].none[1].name`.

A filter has at most 128 rules, groups 16 deep, patterns of 4,096 bytes and a file of 256 KiB, and runs over at most 10 million entries. It runs on a thread of its own in the window, and Ctrl+C or a change of the rules stops it.

## Files on disk

`create` and `update` apply the filter to the files and folders that would go into the archive. `--dry-run` names each one that stays out and the reason.

- A folder goes in when the rules take it or something in it, so the files keep their folders.
- `update --mode sync` does not delete what the filter leaves out, nor the folder it is in. A file that was not compared is no reason to remove the archive's copy.
- `--gitignore` leaves out `.git` and what the `.gitignore` files in the selected folders name, with Git's own rules and whatever the system, in the same case. In a Git repository the files above the selection count too, up to the folder that has `.git`.
- A folder with a `.git` of its own, as a folder or as the file of a submodule, is a repository of its own. Only the `.gitignore` files from that folder down count for what is in it, as Git does it.
- What you select yourself goes in, although a line names it or a folder above it: `--gitignore` with `project/build/report` takes the report of an ignored `build`. The lines decide only about what is in a selected folder. `.git` stays out also when it is selected.
- ArcForge does not read Git's index: a file that Git tracks although a line names it stays out. It does not read `.git/info/exclude` and the user's Git configuration either.
