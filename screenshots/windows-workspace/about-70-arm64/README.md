# Returning to a typed query on Windows 11 Enterprise ARM64

[Run](https://github.com/stokaro/arcforge/actions/runs/53179259575) · [application](https://github.com/stokaro/arcforge/commit/38a7f03ce14f63b3bcb7bd1ca886043cdf2c93e6) · [observer](https://github.com/stokaro/arcforge/blob/f8815d6017af6dfeb8e10faa8c8012e95c835b85/scripts/windows-document-commands.ps1) · [UI Automation measurements](measurement.json) · [hashes](SHA256SUMS)

Build 26200.10251, native arm64, 150% display scaling, default text size, light. Field notes.zip, debug build with native capture and Mesa. The PNGs preserve the original frame and native popups.

The [previous attempt](../menu-69-arm64/README.md) reached OK but lost focus on return. The new build preserves the active editor while About temporarily disables the owner. The new regression test keeps the native alert pending across a focus loss. All 27 filtered UI tests and two additional platform tests passed on this host.

The native replay entered notes using Ctrl+F. At four checkpoints the UI Automation focus was an Edit called Search archive with value notes and a single result Notes.txt. These were the initial filter, full screen, the original placement after returning, and the same placement after Alt+H, About ArcForge, Enter on OK. Native window bounds returned to their original values. A separate Escape test on the selected photo returned to the file. The tab, submenu, caption and dialog checks used the actual operating system.

![B01](B01.png)

![B02](B02.png)

![C05](C05.png)

![H01](H01.png)

![D03](D03.png)

![View-root](View-root.png)

![View-sort](View-sort.png)

![Full-screen](Full-screen.png)

![Restored](Restored.png)

![About-menu](About-menu.png)

![About](About.png)

![Back-to-maximized](Back-to-maximized.png)

![After-menu](After-menu.png)

![Search-filtered](Search-filtered.png)

![Search-fullscreen](Search-fullscreen.png)

![Search-returned](Search-returned.png)

![About-OK](About-OK.png)

![Search-about](Search-about.png)
