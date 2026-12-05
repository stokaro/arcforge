# Compact archive overview on packaged main

The [package run](https://github.com/stokaro/arcforge/actions/runs/47497824456)
built clean main `97d99b0b151c46abb32781ee804873717e344b9c`. It includes the
heading changes from #514, property reflow from #515, and zoomed file icon
reuse from #517. The earlier capture in #517 used a branch predating #514 and
#515 and still showed a split word.

Generate the [original fixture](https://github.com/stokaro/arcforge/blob/580d0d199a6fbc4ac14a298ad98689916002a6ba/scripts/generate_inspector_probe_fixture.py)
as `property-demo.zip`. Use a 900 × 660 point workspace with both side panes
visible. Keep the three-entry archive open with no file selected. Apply Zoom In
through the platform's keyboard shortcut until the archive rows are enlarged
and the right pane is narrow. Return to the ordinary scale and confirm the
original rows and archive are unchanged. The packages and frames were checked
independently in each light and dark scene.

| Desktop | Display scale and capture | Light | Dark |
| --- | --- | --- | --- |
| macOS 26.7.2 ARM64 AppKit | 1×, 900 × 660 px with window chrome | [Original frame](macos-light.png) | [Original frame](macos-dark.png) |
| Windows 11 build 26200 ARM64 | 125%, 984 × 736 px with DWM window chrome | [Original frame](windows-light.png) | [Original frame](windows-dark.png) |
| GNOME Shell 46 Wayland ARM64 | 1×, composed 1600 × 1000 px desktop | [Original frame](gnome-light.png) | [Original frame](gnome-dark.png) |
| KDE Plasma/KWin 6.3.6 Wayland on Debian 13 ARM64 | 200%, composed 3200 × 2200 px desktop | [Original frame](plasma-light.png) | [Original frame](plasma-dark.png) |

Windows and both Linux desktops exercised 2.4× app zoom. The Windows driver
requested 900 × 660 points and capped the frame to fit the 1024 × 768 display. AppKit measured the
width of the first file label at approximately 2.52× in light appearance and
2.28× in dark appearance. Windows returned its desktop to 96 DPI after the
run. The [measurements](replay-summary.json) record the geometry, app zoom
recovery, and unchanged archive.

In all eight frames, **Archive info** wraps between words and the fully visible
archive rows retain their file icons. Native window controls remain visible.
The narrow Linux and Windows layouts wrap the Inspector tabs across two rows
and show the top of the property card or leave it below the viewport. The
AppKit frame shows the stacked properties. Its dark frame splits
**Compressed** inside the word, so the narrow property card still needs work.
The views show the unselected archive overview. Selected-entry preview, scroll
reachability, and command dispatch have separate evidence.

[AppKit replay](https://github.com/stokaro/arcforge/actions/runs/47501987173) ·
[Windows replay](https://github.com/stokaro/arcforge/actions/runs/47502390867) ·
[GNOME replay](https://github.com/stokaro/arcforge/actions/runs/47501549020) ·
[Plasma desktop setup](../../plasma-hidpi-workspace/README.md) ·
[Original compact heading and selection tests](../README.md)
