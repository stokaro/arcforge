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

## Folders First, manual widths, and Information

[03 — Folders First with manual widths and the selected CRC32](macos-27/03-folders-first-and-information.png)
shows source `cf0b178` on macOS 27.2.1 ARM64 with Glow, dark appearance,
1280 × 800 pt, and 2× scale. The unaltered framebuffer excludes AppKit
controls and the material below the GPU view. The window was inactive.

Generate `table-demo.zip` with the fixture command above and open it in
Outline. Enable **Folders First** and drag the **Name** divider to a width
of 140 pt. Select `README.txt` and open **Information** once the preview
verifies the file. The temporary capture runner loaded saved manual widths,
selected the row, and waited for its verified preview. **Source** is above
**Image.png**, the shorter Name column leaves the remaining space after
Ratio, and CRC32 appears beneath Archive metadata.

The macOS `cargo xtask check` passed. Tests cover both sort directions,
the trailing movement in the divider release frame, reapplying manual
widths, deselection through Files and modifier-click, the checksum in
Information, and synthesized Back and Forward inputs. The native path
action compiles against the AppKit SDK. The capture does not exercise a
physical mouse or clicking the AppKit path control. The Linux and Windows
desktop captures remain unverified.

## Files footer spacing and context menu

[04 — Files footer](macos-27/04-files-footer.png) shows the dark client
framebuffer on macOS 27.2.1 ARM64 with Glow, 1280 × 800 pt, and 2× scale.
The capture window launched in the background. It uses the Files footer from source
`e6bb081`. The temporary `--capture-type` runner replaced the filesystem
browser with one selected synthetic folder, **Sample Archives**, to avoid
capturing personal paths. Open the `table-demo.zip` fixture described above
and leave the Files pane open to reproduce the layout. The macOS pane inset and
footer margins put the bottom toolbar 8 pt closer to the window edge.

The screenshot omits native materials, the AppKit search and refresh controls,
and menus. The Screen Recording preflight reported no access on this host. Windows
and Linux desktop captures were not run. The macOS check covers right-click on
both Files row types, preserving selection when opening the menu, choosing
**Show Archive Info**, and the Launch Services application list. A focused
AppKit probe recorded the physical mouse's separate horizontal swipe events.
