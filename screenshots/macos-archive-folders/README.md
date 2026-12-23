# Open an archive as a folder in Finder

[Issue #906](https://github.com/stokaro/arcforge/issues/906) adds **File →
Archive Folders** on macOS. The archive appears in Finder as a read-only disk.
ArcForge ejects it, says which program still uses it, and shows when a program
waits for a file that takes long to decode.

## macOS 26

| Scene | What to check |
| --- | --- |
| [01 · Finder](macos-26-arm64/01-finder.png) | The folder opens in Finder under the name of the archive. ArcForge stays open behind it. |
| [02 · Still in use](macos-26-arm64/02-still-in-use.png) | A Python script has a file open. The native alert names it. Try Again is the default button, and Eject Anyway is marked as destructive. |
| [03 · A program waits](macos-26-arm64/03-waiting-program.png) | A script reads a 4-byte file behind 2 GB in one XZ block. The status row names the file, counts up and offers Stop and Extract…. |
| [04 · Extract while it waits](macos-26-arm64/04-extract-while-waiting.png) | Extract… selects the file and opens the native panel. The status row behind it still counts: the program keeps its read. |
| [05 · Changed archive](macos-26-arm64/05-changed-archive.png) | Another program replaced the archive. ArcForge ejected the old folder and offers to open the new version. |
| [06 · Quit](macos-26-arm64/06-quit-question.png) | A script still has a file open. The alert names it, and Cancel is the default button. |
| [07 · Setting](macos-26-arm64/07-setting.png) | **Show archives from Finder as folders** is on. An archive opened from Finder then also opens as a folder. |

## macOS 27

[Finder](macos-27-arm64/01-finder.png), the [alert](macos-27-arm64/02-still-in-use.png)
and the [waiting program](macos-27-arm64/03-waiting-program.png) match macOS 26.
All seven scenes ran on both systems with the same results.

## Capture and replay

The frames are unedited 1920 × 1080 desktop PNGs at 1×, in the light
appearance, with native menu bars and windows. They come from disposable Tart
VMs with macOS 26.6.2 (25G83) and macOS 27.3 (26C62) on Apple silicon. The
notifications at the right are from macOS, about extensions of newly installed
applications.

The ad hoc signed package came from `cargo xtask package` at
`0db741c4180306b271e60b77140f25d2f61d9814`, without local edits. In the VM run
[`check_macos_finder_folders.py`](../../scripts/check_macos_finder_folders.py)
beside `ArcForge.app`. It makes the archives, chooses the commands through the
accessibility interface and takes the pictures. See the
[development guide](../../docs/development.md) for the command. The open
**Archive Folders** menu has no picture, because the script chooses its items
without opening it.

[Windows](../windows-archive-folders/README.md) and
[Linux](../linux-archive-folder/README.md) have their own galleries.
