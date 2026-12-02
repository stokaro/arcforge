# Desktop pane motion

Files and Inspector follow the desktop animation preference. These scenes exercise the toolbar in a running archive window for [#334](https://github.com/stokaro/arcforge/issues/334). [KDE pane motion](../kde-pane-motion/README.md) records the equivalent Plasma test.

## GNOME 46 on X11, ARM64

The composed frames include the GNOME Shell panel and native window chrome. Ubuntu 24.04 ARM64 ran GNOME Shell 46.0, Mutter 46.2, the GNOME Settings portal backend 46.2, and Xvfb 21.1.12 with software OpenGL. The display was 1600 × 1000 at 1× and the ArcForge client was 1280 × 800 in light appearance. The session ran as a disposable desktop user.

The [ARM64 bundle](https://github.com/stokaro/arcforge/actions/runs/46861420974/artifacts/15593793932) has source `b81fa90bc651cede78e69fa760d271ec1bf52bfc`. Its tree `7a2be1585e375b224cb748b7ca6f5bc49f0fca50` matches main `ebe4ae3106ba18976e2de0f4a99bc0b5cc1009c3`. Generate the public archive with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`. Fixture SHA-256 `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`.

1. Run a GNOME Shell X11 session with the GNOME backend selected for `org.freedesktop.impl.portal.Settings`. Use `gnome-shell --x11 --replace --force-animations` for this Xvfb scene so the software renderer can exercise animation. The GNOME Shell flag removes the software-rendering inhibition. The desktop preference still selects the effective value. [GNOME Shell animation gating](https://github.com/GNOME/gnome-shell/blob/46.0/js/ui/main.js#L947-L990) · [GNOME Settings portal](https://github.com/GNOME/xdg-desktop-portal-gnome/blob/46.2/src/settings.c#L395-L415)
2. Set `gsettings set org.gnome.desktop.interface enable-animations false`, launch ArcForge with the fixture, and exit Overview. Confirm the effective value with `org.freedesktop.portal.Settings.ReadOne` for `org.gnome.desktop.interface` / `enable-animations` at `/org/freedesktop/portal/desktop`.
3. Use XTEST mouse clicks on Files and Inspector to close and reopen each pane. The script sampled the rendered divider on client row 680, about every 4 ms. Repeat with `true` and then `false` while the archive remains open, waiting for the public portal to report each new value. The other pane's divider stays fixed.

The [divider trace](gnome-x11-arm64/divider-trace.json) records eight disabled transitions with only the starting and ending widths. The four enabled transitions showed 43–45 different widths and reached their endpoints about 250–256 ms after the click.

| Composed frame | Visible state | PNG SHA-256 |
| --- | --- | --- |
| [Files hidden](gnome-x11-arm64/01-files-hidden-with-motion-disabled.png) | The archive fills the space vacated by Files, with Inspector still open. | `31f74b50a15da7025365dd120f6d47ca91b4d302541d80a6e867a533bfa5cb5e` |
| [Inspector in motion](gnome-x11-arm64/02-inspector-during-enabled-motion.png) | After the live change, the archive expands and the moving divider clips the Inspector at its pinned edge. | `98d06cf090a1cf963e8804f56392dcefd4430824c732d5589385d93d836c1025` |
