# Windows document commands on Windows 11 Enterprise ARM64

[Desktop run](https://github.com/stokaro/arcforge/actions/runs/53170304309) · [Application](https://github.com/stokaro/arcforge/commit/f70274b2430b87d08aa000b4cbb99f30ae7c1fd2) · [Keyboard and pointer replay](https://github.com/stokaro/arcforge/blob/adedb057f8a6e70e7ddc8c39a4c0d38c0fb118ac/scripts/windows-document-commands.ps1) · [Window measurements, UI Automation and hashes](measurement.json)

Native arm64, build 26200.10251, light appearance, 144 DPI at 150% display scale, 100% app zoom. The desktop used the Mesa test driver and a debug build with the native capture feature. The screenshots are unmodified. Window shots include the DWM frame and the native popup where visible. The About screenshot captures the system dialog. The full-screen capture covers the monitor.

1. Open Field notes.zip, select Alpine lake.png under Illustrations and show Preview. Check the three caption targets on the 1536 × 921 frame.
2. Press F11. The client fills 1920 × 1080 pixels without a caption or sizing border. The former drag region at (310, 3) returns HTCLIENT. Both Alt and F10 reach the File menu. View offers Exit full screen.
3. Press F11 again. Compare the exact frame coordinates with the original, confirm all caption hit tests and verify the selected file.
4. Open Help with Alt+H, navigate to the enabled About ArcForge entry with the arrows and press Enter. Read the version and OK through UI Automation. Press Escape and verify the original window returns to the foreground.

The next check pressed the real Maximize button. It used the View menu to enter and exit full screen, confirmed the maximized frame and then clicked the real Restore button. All three native targets returned 8, 9 and 20 before both clicks. The normal rectangle and file selection survived the round trip. The observer checked that the About dialog belonged to the archive window.

## Keyboard focus after the menu

The [earlier run](https://github.com/stokaro/arcforge/actions/runs/53168032481) at [946f2996](https://github.com/stokaro/arcforge/commit/946f29966e3132c29f2e0933a515fce327b18437) exposed the focus discrepancy despite UI Automation reporting the correct selected item. Compare [the initial archive](before-B02.png) with [the first return](before-Restored.png) and the [earlier UI Automation measurements](before-measurement.json). A [whole-frame comparison](return.json) of B02 with the F11 return found 5,138 unequal RGBA pixels before and 1 after the change. The comparison uses the original screenshot from the same run in each pair. The archive pane receives focus again after a keyboard menu. An unfocused list keeps the blue selection without an extra keyboard outline when extraction is opened by pointer. The new observer also measures both edges of the active row at the position specified by UI Automation. This checks return to the same application state. The separate [design comparison](../visual-65-arm64/README.md) measures differences from the mockups.

The same run continued to text preview, archive testing and a three-file extraction review. The input archive digest was unchanged. These observations apply to this desktop. Native Windows 10 and Windows 11 x64 client coverage remain open.

![B02](B02.png)

![Full-screen](Full-screen.png)

![Restored](Restored.png)

![About-menu](About-menu.png)

![About](About.png)

![From-maximized](From-maximized.png)

![Back-to-maximized](Back-to-maximized.png)

![After-menu](After-menu.png)
