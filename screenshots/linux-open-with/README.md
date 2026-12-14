# Linux Open With application chooser

**Open With → Other Application…** opens the desktop chooser for one selected file in an archive. ArcForge keeps the temporary copy available while the chooser is open and updates the operation status after the portal answers.

| Capture | Observed behavior |
| --- | --- |
| [GNOME · Chooser](gnome/01-owned-dialog.png) | The GTK chooser dims the archive window. The selected `README.txt` stays visible behind it. |
| [GNOME · Cancel](gnome/02-canceled.png) | Cancel closes the chooser. ArcForge keeps the selected row and releases the temporary copy. |
| [GNOME · Choose application](gnome/03-chosen-application.png) | The test viewer receives the exact stored bytes of `README.txt`. ArcForge reports the handoff and retains the copy. |
| [GNOME · Stop](gnome/04-stopped.png) | Activating Stop in ArcForge closes the active portal request and releases the copy. The archive and its selection remain open. |
| [Plasma · Chooser](plasma/01-owned-dialog.png) | The KDE chooser imports ArcForge’s Wayland parent. KWin records the same exported and imported handle and the chooser’s `set_parent_of` request. |
| [Plasma · Escape](plasma/02-canceled.png) | Escape dismisses the chooser. ArcForge keeps `README.txt` selected and releases the copy. |
| [Plasma · Choose application](plasma/03-choose-handler.png) | The KDE chooser shows the registered text handler. The archive window and selection remain visible behind it. |
| [Plasma · Handoff](plasma/04-handoff-complete.png) | KWin returns keyboard focus to ArcForge. The row stays selected and the status bar reports the handoff. |

## Source and setup

- [Product source 65bb0f2](https://github.com/stokaro/arcforge/commit/65bb0f2b96b984e92c59b33ec392f2c0a24f98aa) was built as Linux ARM64 with the pinned Rust toolchain and `CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`. The [artifact run](https://github.com/stokaro/arcforge/actions/runs/47093469311) used a checkout with the same product code and a temporary build workflow. A later source commit moved diagnostics for an unconfirmed handoff to stderr. The captures exercise confirmed handoff and cancellation.
- GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04 ARM64. The GTK application chooser ran in a nested Wayland session. The Plasma 6.3.6 session on Debian 13 ARM64 used KWin Wayland in Weston 14.0.2 with the Breeze light theme. Both use a scale of 1 in an Xvfb host. The 1600 × 1000 captures include real desktop and window chrome.
- Generate the archive with `python3 scripts/generate_ui_fixture.py open-with-fixture.zip --images`. In a clean desktop profile, open it in ArcForge, select `README.txt`, press Shift+F10, then choose **Open With → Other Application…**. To verify a handoff, register a local `text/plain` desktop handler that records the received file and compare its bytes to the ZIP member. For Cancel and Stop, verify that the generated temporary file disappears and the row remains selected. Compare the source archive before and after each run.
- The [recorded outcomes](replay.json) use the portal’s response codes and the observed selection and file lifetimes. GNOME and Plasma each confirmed cancellation with response `1`. GNOME confirmed handoff with `0` and recorded `Request.Close` for Stop. A fresh Windows native cancellation replay remains unverified. The Windows x64 adapter compiled, and [the existing native menu captures](../archive-context-menu/README.md) show Windows and macOS.


## Plasma handoff on the main Linux ARM64 build

The [Linux ARM64 bundle](https://github.com/stokaro/arcforge/actions/runs/47157320129/artifacts/15752806968) came from [main at e473964](https://github.com/stokaro/arcforge/commit/e47396401fe1ed3100358c109eabf75f3e92dd7d). The archive matched its SHA-256 sidecar. The session ran on Debian 13.8 with Plasma 6.3.6 and Breeze light at 1×. KWin Wayland ran in Weston 14.0.2 on Xvfb. Both images are unaltered 1600 × 1000 desktop captures of the configured 1280 × 780 application window.

Register a desktop entry with `Type=Application`, `MimeType=text/plain;`, and an `Exec` that passes `%f` to a test handler. Have the handler record the path and copy its contents. Rebuild the Plasma application index with `XDG_MENU_PREFIX=plasma- kbuildsycoca6 --noincremental` in the test session. Open the fixture and the chooser as described above, then click the handler tile.

The portal emitted `Response(0)` for that request. The handler received all 226 bytes of the synthetic `README.txt`, and the temporary path still contained those bytes after the handoff. KWin recorded the dialog importing ArcForge’s exported parent and keyboard focus returning to that parent. The source archive remained byte-identical.

The portal parent, completion, and close semantics are described by the [OpenURI](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.OpenURI.html#org-freedesktop-portal-openuri-openfile) and [Request](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Request.html#org-freedesktop-portal-request-close) interfaces.

## Open in the default application on Wayland

[The native replay](https://github.com/stokaro/arcforge/actions/runs/49411930891) used the [Linux x64 bundle from main](https://github.com/stokaro/arcforge/actions/runs/49383728138) at [194b69f10](https://github.com/stokaro/arcforge/commit/194b69f10fe0f8dc6b2cb1d9c12881199aa0eb49). The script checks the bundle checksum and source revision before running [`check_wayland_default_member_open.py`](../../scripts/check_wayland_default_member_open.py) in a disposable desktop profile. The 1600 × 1000 desktop captures include the window controls at 1×. GNOME Shell 46.0 ran on Ubuntu 24.04.5 and Plasma 6.6.7 ran on Ubuntu 26.04.

| Desktop | Command | Focused viewer | Replay |
| --- | --- | --- | --- |
| GNOME Wayland | [Open in Default App](default-gnome-wayland/01-default-app-command.png) | [Handoff viewer](default-gnome-wayland/02-focused-default-viewer.png) | [Result](default-gnome-wayland/replay.json) · [CI artifact](https://github.com/stokaro/arcforge/actions/runs/49411930891/artifacts/16818047236) |
| Plasma Wayland | [Open in Default App](default-plasma-wayland/01-default-app-command.png) | [Handoff viewer](default-plasma-wayland/02-focused-default-viewer.png) | [Result](default-plasma-wayland/replay.json) · [CI artifact](https://github.com/stokaro/arcforge/actions/runs/49411930891/artifacts/16818187579) |

Select `Handoff notes.txt` in the synthetic ZIP and use **Shift+F10**, then **Open in Default App**. On both desktops the registered GTK viewer received the same 38 bytes from the tracked private copy and took keyboard focus. Closing the viewer returned focus to ArcForge. The unchanged copy and its recovery record survived **Close Archive** and were removed on a normal **Quit**. The source ZIP was byte-identical after the replay.
