# Undo and Redo in archive text fields

Edit menu commands and keyboard shortcuts change the text in the focused Search, Rename, or Comment field. A staged folder stays in the archive's history. After staging a comment and returning focus to the list, the archive's Undo and Redo remove and restore the staged comment. The source ZIP remains byte-identical throughout.

| Desktop | Text edit after Redo | Staged comment | Replay report |
| --- | --- | --- | --- |
| Windows Server 2025 x64, 24H2 | [Rename](windows-x64/rename.png) | [Comment and folder](windows-x64/comment-staged.png) | [Report](windows-x64/replay.json) |
| Windows 11 ARM64, 25H2 | [Rename](windows-arm64/rename.png) | [Comment and folder](windows-arm64/comment-staged.png) | [Report](windows-arm64/replay.json) |
| GNOME Shell 46 Wayland, Ubuntu 24.04.5 x64, light, 1× | [Rename](gnome/rename.png) | [Comment and folder](gnome/comment-staged.png) | [Report](gnome/replay.json) |
| Plasma Wayland, Ubuntu 26.04.1 x64, light, 1× | [Rename](plasma/rename.png) | [Comment and folder](plasma/comment-staged.png) | [Report](plasma/replay.json) |

The [four-desktop replay](https://github.com/stokaro/arcforge/actions/runs/49456088174) built `7e3e062d6`. The replay generates `Archive history.zip` with `scripts/verify_internal_archive_edits.py` and checks focus, text, history, and source checksums. On Windows it sends keys to the native menu and reads the fields through UI Automation. On Wayland it uses keyboard input, menu clicks, and AT-SPI. The artifacts also include Search, the comment draft, and the archive after Redo.

The Windows images include the native caption and use a light workspace on a 1024 × 768 desktop. The Wayland images include the compositor and window chrome on a 1600 × 1000 capture surface.
