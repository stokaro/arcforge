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

## Source and setup

- [Product source 65bb0f2](https://github.com/stokaro/arcforge/commit/65bb0f2b96b984e92c59b33ec392f2c0a24f98aa) was built as Linux ARM64 with the pinned Rust toolchain and `CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`. The [artifact run](https://github.com/stokaro/arcforge/actions/runs/47093469311) used a checkout with the same product code and a temporary build workflow. A later source commit moved diagnostics for an unconfirmed handoff to stderr. The captures exercise confirmed handoff and cancellation.
- GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04 ARM64. The GTK application chooser ran in a nested Wayland session. The Plasma 6.3.6 session on Debian 13 ARM64 used KWin Wayland in Weston 14.0.2 with the Breeze light theme. Both use a scale of 1 in an Xvfb host. The 1600 × 1000 captures include real desktop and window chrome.
- Generate the archive with `python3 scripts/generate_ui_fixture.py open-with-fixture.zip --images`. In a clean desktop profile, open it in ArcForge, select `README.txt`, press Shift+F10, then choose **Open With → Other Application…**. To verify a handoff, register a local `text/plain` desktop handler that records the received file and compare its bytes to the ZIP member. For Cancel and Stop, verify that the generated temporary file disappears and the row remains selected. Compare the source archive before and after each run.
- The [recorded outcomes](replay.json) use the portal’s response codes and the observed selection and file lifetimes. GNOME and Plasma each confirmed cancellation with response `1`. GNOME confirmed handoff with `0` and recorded `Request.Close` for Stop. The KDE handler handoff and fresh Windows native cancellation replay remain unverified. The Windows x64 adapter compiled, and [the existing native menu captures](../archive-context-menu/README.md) show Windows and macOS.

The portal parent, completion, and close semantics are described by the [OpenURI](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.OpenURI.html#org-freedesktop-portal-openuri-openfile) and [Request](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Request.html#org-freedesktop-portal-request-close) interfaces.
