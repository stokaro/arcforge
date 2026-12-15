# Undo and Redo in archive text fields

Edit menu commands and keyboard shortcuts change the text in the focused Search, Rename, or Comment field. A staged folder stays in the archive's history. After staging a comment and returning focus to the list, the archive's Undo and Redo remove and restore the staged comment. The source ZIP remains byte-identical throughout.

| Desktop | Text edit after Redo | Staged comment | Replay report |
| --- | --- | --- | --- |
| GNOME Shell 46 Wayland, Ubuntu 24.04.5 x64, light, 1× | [Rename](gnome/rename.png) | [Comment and folder](gnome/comment-staged.png) | [Report](gnome/replay.json) |
| Plasma Wayland, Ubuntu 26.04.1 x64, light, 1× | [Rename](plasma/rename.png) | [Comment and folder](plasma/comment-staged.png) | [Report](plasma/replay.json) |

The original desktop captures use a 1440 × 900 compositor window on a 1600 × 1000 capture surface. The two jobs built `7f26e77a1`, which has the same application and workspace crate sources as `35dec1839`. The replay generates `Archive history.zip` with `scripts/verify_internal_archive_edits.py` and uses keyboard input, menu clicks, AT-SPI focus and value checks, and source checksums. The [GNOME artifact](https://github.com/stokaro/arcforge/actions/runs/49451893846/artifacts/16839191606) and [Plasma artifact](https://github.com/stokaro/arcforge/actions/runs/49451893846/artifacts/16839261662) include Search, the comment draft, and the archive after Redo.
