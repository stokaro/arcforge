# Archive column menu from the keyboard

With **Guide.txt** selected, move focus to the **Name** heading. **Shift+F10**
and the **Menu** key open the column menu. **Escape** returns focus to Name.
After reopening the menu, **Up** reveals the last item, **Method**. **Enter**
enables it and returns focus to Name with the file still selected. A pointer
resting over the popup leaves its keyboard highlight in place.

These captures predate [#703](https://github.com/stokaro/arcforge/issues/703).
The archive list is now one Tab stop, so Tab no longer reaches the
headings. A screen reader can still focus a heading and open this menu.
From the keyboard, **View > Visible Columns** (**View > Columns** on macOS)
and **View > Sort by** offer the same choices.

| Scene | Openbox X11 | GNOME Wayland | Windows 11 |
| --- | --- | --- | --- |
| Before the change, Shift+F10 on Name opens the file's menu | [Light](x11/light/01-before-row-menu.png) | | |
| Keyboard focus on Name with the file still selected | [Light](x11/light/02-focused-heading.png) | [Light](gnome/light/01-focused-header.png) | [Light](windows/light/01-column-heading.png) |
| Up reveals Method in the compact column menu | [Light](x11/light/03-last-column-option.png) · [Dark](x11/dark/03-last-column-option.png) | [Light](gnome/light/03-last-column-option.png) · [Dark](gnome/dark/03-last-column-option.png) | [Light](windows/light/04-method-highlight.png) · [Dark](windows/dark/04-method-highlight.png) |

## Source and environment

Both Linux replays built executable source
`00cd12cec76b4c6a92cd3b0291028a50765ed47b` with
`cargo build --locked -p arcforge`. The 900 × 660 ArcForge client used a
fresh profile with both panes open and fourteen Ctrl+= inputs to reach
2.4× app zoom. The original 1600 × 1000 PNGs include the window frame and
desktop. The open menu covers part of the command strip at this zoom.

**Openbox X11.** Debian 12 x64 ran Openbox 3.6.1 and AT-SPI 2.46 inside
Xvfb 21.1.7 at 96 DPI. AT-SPI identified the heading after 26 Tab inputs
with Guide.txt selected. Both themes enabled only Method and left the ZIP
unchanged. The executable SHA-256 was
`0f9b3e53308429ad05c0c2edb9c41efd84d0fe4449eb052432069ee53c1cadf6`.
The baseline used the clean Linux package of
`0afbfb12ec3cdc7bbc573e77acbd1ff152655fd4`.
[Measured replay](x11/replay.json) · [Baseline build](https://github.com/stokaro/arcforge/actions/runs/47454346159)

**GNOME Wayland.** Ubuntu 24.04.5 ARM64 ran GNOME Shell 46.0 and Mutter
46.2 in a nested 1440 × 900 Wayland output at 1×. The unedited desktop
frames include the outer Xvfb border. AT-SPI identified the heading after
27 Tab inputs. Shift+F10 and Menu opened the expected settings. Escape and
the column choice both returned focus to Name. Up and Enter enabled only
Method and kept Guide.txt selected in both themes. The archive was unchanged.
At 2.4× the Inspector can break the Archive info heading inside the word.
[Measured replay](gnome/replay.json) · [Native run](https://github.com/stokaro/arcforge/actions/runs/47482029503)

**Windows 11.** Clean `main` source `3798bda8` on ARM64 build 26200 used
125% system scaling (120 DPI) and
2.4× app zoom on an isolated 1024 × 768 desktop. The 984 × 736 full-window
PNG includes the integrated title bar and caption buttons. The menu PNGs
show the owned Win32 popup captured directly from the desktop. UI Automation
found Name after 27 Tab inputs and confirmed focus return after Escape and
Enter. Win32 reported Method highlighted after Up, and selecting it changed
only that column in both themes. The popup labels use Windows sentence case,
including **Folders first**, **Auto size columns**, and **Total size**. The
archive remained unchanged and system scale returned to 100%. At this zoom
the compact workspace shows Name and Modified before horizontal scrolling. [Measured replay](windows/replay.json) · [Native run](https://github.com/stokaro/arcforge/actions/runs/47577014663/job/145852552100)

## Reproduce

Create a ZIP with one file called `Guide.txt`. The captured fixture used this
Python snippet.

```python
from zipfile import ZipFile, ZipInfo

with ZipFile("column-menu.zip", "w") as archive:
    info = ZipInfo("Guide.txt", (2026, 1, 15, 10, 30, 0))
    info.create_system = 3
    info.external_attr = 0o100644 << 16
    archive.writestr(info, b"ArcForge column settings replay\n")
```

Open the ZIP in the configured workspace. Select Guide.txt and leave the
pointer over the file row. Use Tab to focus Name and press Shift+F10. Check
that Auto Size Columns is offered and Escape returns focus to Name. Reopen
with the Menu key and press Up and Enter. Verify that only Method was added,
Guide.txt remains selected, and the archive digest is unchanged.
