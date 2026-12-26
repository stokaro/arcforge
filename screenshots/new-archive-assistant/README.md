# New Archive with pages

The window of New Archive (#1124) on each system. The
[decision](../../docs/decisions/new-archive-assistant.md) has the reasons for
the pages and their words.

The images come from the native capture job of CI and are not here yet. Each
target gets a folder with the scenes below and a `capture-provenance.json`,
as the [conventions](../README.md) ask. `cargo xtask gui-capture` makes the
same scenes; [Native GUI captures](../../docs/native-captures.md#new-archive)
describes what the harness checks in each.

| Scene | Shows | Appearance |
| --- | --- | --- |
| `172-new-archive-files` | Files: three items, and a note about a link to an absolute path | Light |
| `173-new-archive-purpose` | Purpose: Send it to anyone, a ZIP | Light |
| `174-new-archive-compression` | Compression: the slider at Normal | Light |
| `175-new-archive-protection` | Protection: a password for the files is missing, and what a ZIP cannot do | Light |
| `176-new-archive-parts` | Parts: 10 MB for mail | Light |
| `177-new-archive-save` | Save: name, folder, afterward and summary | Light |
| `178-new-archive-name-taken` | The question about a name that is taken | Light |
| `179-new-archive-each` | Save: one gzip file for each item | Light |
| `180-new-archive-recovery` | Parts of a RAR: recovery data and spare parts | Light |
| `181-new-archive-advanced` | Compression of a RAR 4 with Advanced open | Light |
| `182-dark-new-archive-files` to `187-dark-new-archive-save` | The six pages for a 7z. On Protection it is to hide the names, and the password is missing | Dark |

The fixture is the one of the capture run: Agenda.txt, the folder Station Log
and the folder Linked Notes, which the harness writes. The window is a sheet
on macOS and a dialog on Windows. On Linux ArcForge draws it, and the harness
captures it with the frame of the window manager.
