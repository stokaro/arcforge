# Windows File after canceling the native Save dialog

The [Windows replay](https://github.com/stokaro/arcforge/actions/runs/47522055582)
builds clean product commit `a696f6df82522be85ee2a85199b72242ff4a0dc5`
with `cargo build --locked --target x86_64-pc-windows-msvc -p arcforge`.
The x64 job runs on Windows Server 2025 (build 26100), in light appearance,
on an isolated Win32 desktop. The client is 900 × 660 at 96 DPI. Fourteen
Ctrl+= presses grow the Name header from 27 to 59 physical pixels. The
902 × 681 PNG includes the actual caption and native File popup.

Open the [shared compact menu archive](../linux-compact-file-menu/README.md#reproduce).
Choose File → Export listing → Full archive → CSV. Press Escape in the
native Save dialog, then press Alt+F as soon as the archive window regains
foreground focus. The driver sends Alt+F without waiting for ArcForge's
cancellation status. Move to Export listing and open its submenu.

[File with Export listing enabled after Escape](windows-server-2025-x64/light/01-file-after-cancel.png)

The replay confirms that Escape writes no CSV. The reopened menu accepts
keyboard navigation to Full archive → CSV. Choosing CSV with the pointer
then saves all fourteen entries in archive order, returns focus to the
archive, and leaves the input archives byte-identical.

The change is scoped to the integrated Windows caption menu. The macOS
and Linux menu implementations are outside this replay.

[Previous disabled menu](https://github.com/stokaro/arcforge/actions/runs/47520557480) ·
[Fixed x64 replay](https://github.com/stokaro/arcforge/actions/runs/47522055582/job/145680371749) ·
[Replay driver](https://github.com/stokaro/arcforge/blob/cb9da5af931860cc1f76713960e0d9d987d32152/scripts/check_windows_nested_file_menu.ps1)
