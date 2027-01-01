# System menu, dragging and Snap Layouts on Windows 11

[Application](https://github.com/stokaro/arcforge/commit/4619c60410b7717a4dfdb14373023061bee558f7) · [Desktop replay](https://github.com/stokaro/arcforge/actions/runs/53211871606) · [Window measurements](measurement.json)

Native Windows 11 Enterprise ARM64 build 26200.10251, dark application, 144 DPI at 150%, original desktop captures limited to the document frame. The debug application with native capture opened Field notes.zip. The application hash is in measurement.json.

Alt+Space opened the Windows system menu. X maximized the window to 1600 × 1128. R in the reopened menu restored the exact 1536 × 921 frame. The pointer then dragged the title down 80 pixels. The 2.2 s hover over HTMAXBUTTON changed 5,144 pixels. All hover changes are within Maximize. Win+Z moved focus to XamlExplorerHostIslandWindow. The right edge of the Windows flyout extends beyond the recorded frame.

The dark surface measures #202020 at (1100, 9) and #202020 under the button group at (1500, 9).

![base-root](base-root.png)

![menu-Maximize](menu-Maximize.png)

![after-Maximize](after-Maximize.png)

![menu-Restore](menu-Restore.png)

![after-Restore](after-Restore.png)

![after-drag](after-drag.png)

![mouse-layouts](mouse-layouts.png)

![keyboard-layouts](keyboard-layouts.png)
