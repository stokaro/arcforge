# Archive column menu from the keyboard

With **Guide.txt** selected, move focus to the **Name** heading. **Shift+F10**
and the **Menu** key open the column menu. **Escape** returns focus to Name.
After reopening the menu, **Up** reveals the last item, **Method**. **Enter**
enables it and returns focus to Name with the file still selected. A pointer
resting over the popup leaves its keyboard highlight in place.

| Openbox X11 scene | Original frame |
| --- | --- |
| Before the change, Shift+F10 on Name opens the file's menu | [Light](x11/light/01-before-row-menu.png) |
| Keyboard focus on Name with the file still selected | [Light](x11/light/02-focused-heading.png) |
| Up reveals Method in the compact column menu | [Light](x11/light/03-last-column-option.png) · [Dark](x11/dark/03-last-column-option.png) |

## Source and environment

Debian 12 x64 ran Openbox 3.6.1 and AT-SPI 2.46 inside an isolated Xvfb
21.1.7 display at 96 DPI. The original 1600 × 1000 PNGs include the Openbox
window frame and desktop. The 900 × 660 ArcForge client used a fresh profile
with both panes open and fourteen Ctrl+= inputs to reach 2.4× app zoom.

The baseline was the clean Linux package of `0afbfb12ec3cdc7bbc573e77acbd1ff152655fd4`.
The candidate was built with `cargo build --locked -p arcforge` from executable
source `312ab331191bcf4e6b8969b355ffc8fa5046854a`. Its binary SHA-256 was
`6f14ba875e91ef064d2a9e64685f4a57ebef28fd8a682e1a7b77a0045570cd0f`.
AT-SPI identified the heading after 26 Tab inputs and the selected file stayed
selected in all three scenes. Both candidate themes enabled only Method and
left the ZIP bytes unchanged. The open menu covers part of the command strip
at this app zoom. The Win32 desktop replay and a Wayland replay are tracked
separately. This shortcut uses the existing Windows and Linux context-menu keys.
[Measured replay](x11/replay.json) · [Baseline build](https://github.com/stokaro/arcforge/actions/runs/47454346159)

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
