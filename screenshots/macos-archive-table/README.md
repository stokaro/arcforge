# Archive table and Files sidebar on macOS

- [01 — Light appearance](macos-27/01-table-light.png)
- [02 — Dark appearance](macos-27/02-table-dark.png)

Source `cdd16f8`. Build with
`cargo build --locked -p arcforge --features native-capture`.
Create the synthetic archive with
`python3 scripts/generate_ui_fixture.py folder-demo.zip --utc-only --file-types`.
Run `arcforge --capture-type capture -- folder-demo.zip`. The app waits for
the archive rows and the system icons before saving each frame. The command
completed on macOS 27.2.1 ARM64 with the Glow renderer at 2× and a 1280 × 800
point window.

The PNGs contain the original client framebuffer. The capture hides Files and
omits the native toolbar, path control, and the AppKit material under the
inspector. The titlebar rule, the archive navigation rule, and the archive to
inspector boundary each occupy one pixel. Their RGB is `229,229,229` in light
appearance and `70,70,71` in dark appearance. Filenames use the 13 pt system
font with quieter metadata. These frames show compact rows and the standard
column set. The layout and colors of the AppKit surfaces need a WindowServer
capture. The shell lacked Screen Recording access.

During interactive macOS testing before the divider and Files changes,
clicking **Size** twice showed descending sizes and preserved the folder
outline. Right-clicking a heading opened the native column menu. **View >
Large List Icons** enlarged the list icons and rows. The AppKit path control
showed a selected file's nested path. Files pagination was tested against
temporary directories. The test exceeded the first 512-entry page and checked
that the earlier results stayed visible while the next scan ran. Windows and
Linux captures are unverified for this change.

## Files footer

Commit `50b8599` places the native search field and refresh button in a
reserved Files footer row. A macOS regression verifies the row, the initial
disabled refresh action, query isolation from archive search, clearing, and
removal of the row after collapse. The packaged app opened a 1280 × 800 point
window on the same macOS host. The Screen Recording restriction prevented a
capture that includes those AppKit controls.
