# Japanese input in Rename and Search on macOS

The [native replay](https://github.com/stokaro/arcforge/actions/runs/48743212066)
types Japanese with the system input method (Kotoeri, Romaji) into the name
field of **Rename…** and into the search field of the toolbar. It ran on hosted
macOS 26.7.2 (25G332) ARM64, image 20261130.0538.1, in light appearance on a
1600 × 1200 display at 1×. The window has 900 × 660 points. The frames are
unaltered and include the native title bar and the candidate window.

The product is commit `3dd639c2`. The package was built from probe commit
`eef67ee3`, which adds only scripts and workflows, in
[run 48736454305](https://github.com/stokaro/arcforge/actions/runs/48736454305).
[BUILD-INFO.json](BUILD-INFO.json) and [versions.txt](versions.txt) record the
package and the system. Probe commit `55bffe69` ran
[probe_macos_rename_ime.swift](../../../scripts/probe_macos_rename_ime.swift).

The commit after it, `a4601742`, changes only how the accessibility adapter
reports a folder that a client opens or closes (#767). It does not touch text
input, so this replay was not repeated on it.

## Steps

`RenameDemo.zip` has `notes.txt`, `other.txt`, `かな表.txt`, `カナ帳.txt` and
`仮名帳.txt`. The keys are typed as `kana`, so the reading is `かな`. Live
conversion of macOS can show it as `仮名` at once.

| Keys | Observed state |
| --- | --- |
| Rename, `kana`, then a click on `other.txt` | [The reading with its candidates](01-rename-reading.png). [The click](02-rename-click-away.png) closes the candidates and the field. `notes.txt` keeps its name. |
| Rename, `kana`, Escape, Escape | The first Escape goes back to `かな`, the second ends the composition. [The field stays open with `notes.txt`](03-rename-escape.png). The next Escape closes it. |
| Rename, `kana`, Space to a candidate, Return, Return | [The full candidate list](04-rename-candidates.png), then [the confirmed name in the open field](05-rename-confirmed.png). Escape then closes the field and stages nothing. |
| The same, then Return once more | [The candidates](06-rename-candidates-again.png). The last Return [stages `仮名.txt`](07-rename-staged.png), and the title says Edited. Command-Z undoes it. |
| Search, `kana`, Space to a candidate, Return, Return | [The reading](08-search-reading.png) and [the candidates](09-search-candidates.png) leave the rows as they are. [The confirmed `かな`](10-search-confirmed.png) lists only `かな表.txt`. Escape clears the search and leaves the field. |
| Search, `kana`, Escape, Escape | The composition ends and [the empty field keeps the keyboard](11-search-escape.png). |

Two presses of Return to confirm a candidate, and two of Escape to cancel a
reading, are what macOS does. Native text fields in a window of the probe
needed the same number. After the cancel the native name field contains only
`.txt`, and ArcForge's field has the old name again.

The archive file did not change during the replay. [replay.json](replay.json)
has the text after each key.

## Switching the input source

The replay also starts ArcForge nine times and switches to Japanese at different
moments. With Japanese selected before the start, and with the system shortcut
Control-Space in the list or in the open name field, the name field and the
search field composed in all six starts. In three starts the probe switched the
source itself with `TISSelectInputSource` from another process. In two of them
the name field did not notice the switch and received `kana`, and the search
field composed. A user does not switch this way.

## Limits

- The replay ran on macOS 26 only, not on macOS 15.
- It covers the name field and the search field. The comment, the password and
  the file panels were not tested with an input method.
- Other input methods, such as Chinese and Korean, were not tested.
