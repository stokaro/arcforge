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

## Windows Server 2025 x64

The composed frames include the ArcForge title band and Windows caption buttons. The GitHub-hosted desktop ran Windows Server 2025 build 26100 at 96 DPI, with an ArcForge frame of 902 × 572 pixels in light appearance. The [focused run](https://github.com/stokaro/arcforge/actions/runs/46873262378) used the x64 development bundle from the same `b81fa90bc651cede78e69fa760d271ec1bf52bfc` source as the GNOME capture. The bundle hash is `e0f1d208f5f36bcaae9c2ec27c5d826170ea70c2887ebdc2093efbcbf753ffe5`. The trace's `source_commit` identifies the harness checkout. The runner verified the executable's bundle identity before launching it.

1. Use the isolated Windows workflow described in [Native GUI capture](../../docs/native-captures.md). The harness generates `marquee-demo.zip` with `python scripts/generate_ui_fixture.py marquee-demo.zip --long-outline`, opens it in Outline, then tests dragging with the pointer outside the window. Fixture SHA-256 `75e4b65a7d2c9844fc4df4702ce951a3b9731d57d2f2258881edccfb24331aaa`.
2. Leave the selection in place. The harness resolves Files and Inspector through Windows UI Automation, clicks each control with `SendInput`, and measures the dividers from the composed desktop. It runs with the session's client-area animation setting disabled, enabled, and disabled again, then restores the original value.

The [divider trace](windows-x64/divider-trace.json) records eight disabled transitions with only the start and end widths, reaching the first changed frame in 46–124 ms. The four enabled transitions showed three to six intermediate widths and ended in 270–316 ms. The opposite divider stayed fixed throughout.

The [initial ARM64 diagnostic run](https://github.com/stokaro/arcforge/actions/runs/46874244248) could not activate the window. The isolated desktop replay below verifies motion on ARM64.

| Composed frame | Visible state | PNG SHA-256 |
| --- | --- | --- |
| [Files hidden](windows-x64/01-files-hidden-with-motion-disabled.png) | Inspector remains fully visible and the outline fills the available width. | `49faf0cfa6a9ae1ea5a60ddbd20d9b8847c19e3e53ae8ec86400eb5926e81be2` |
| [Inspector in motion](windows-x64/02-inspector-during-enabled-motion.png) | The divider has moved toward the right side of the window and clips the closing Inspector. Files stays open at its original width. | `d0848a5ee73dfe2dde2e7f5c9c4d95fb111fff76862d048008a297b254caf0ef` |

## Windows 11 ARM64

The [marquee and pane replay](../desktop-marquee/README.md#windows-11-arm64)
used the packaged main application on Windows 11 build 26200, in light
appearance at 96 DPI. Native pointer clicks closed and reopened Files and
Inspector with an archive open and a 47-entry selection. The observer changed
the Windows client-area animation setting while ArcForge was running and
restored it and the original input desktop afterward.

All 12 [transitions](../desktop-marquee/windows-11-arm64/marquee.json)
reached their expected endpoints. Eight disabled transitions reached the end
width on the first observed changed frame, at 49 ms. Four enabled transitions
each showed seven intermediate widths and reached their endpoints in
270–336 ms. The opposite pane's edge stayed fixed in all recorded frames.

| Composed frame | Visible state |
| --- | --- |
| [Files hidden with animation disabled](windows-11-arm64/01-files-hidden-with-motion-disabled.png) | The archive view uses the recovered width. The Inspector and the selection are visible. |
| [Inspector closing with animation enabled](windows-11-arm64/02-inspector-during-enabled-motion.png) | The Inspector is clipped at the moving divider. Files stays at its original width. |

This replay covers toggling from the toolbar with a loaded document.
The [125 percent replay in light and dark](../desktop-marquee/README.md#windows-11-arm64-at-125-percent)
also verifies the 12 toolbar transitions per appearance, both outside releases,
and restoration of the system animation and display settings. The
[held divider replay at the same scale](../sidebar-resize/README.md#windows-11-arm64-at-125-percent)
covers collapse, reversal in the same press, and original-width restoration
in the empty workspace.

## Files row labels during closure on GNOME Wayland

Ubuntu 24.04.5 ARM64 ran GNOME Shell 46.0 and Mutter 46.2 with Xwayland
disabled and software rendering. The original, composed images include
the window and desktop chrome at 1600 × 1000 pixels and 96 DPI. Both
builds use the 1040 × 700 light workspace and a 220-point Files pane.

The control is `58435a5c90d203fab01c7485d9974903fa48c0af` and the
fix is `732d806548df14dd50353bd5003dbc2aa8a86022`. Build each in the
Linux session using the pinned Rust 1.100.1 and
`CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`.
The original [Linux CI failure](https://github.com/stokaro/arcforge/actions/runs/47225752670/job/144679726449)
also reproduced on this machine. The complete Linux `arcforge-ui-egui`
test suite passed after the change with 437 passed and two ignored.

Start the nested Shell with `--force-animations` and confirm that the
GNOME Settings portal returns true for `enable-animations`. Launch with
fresh portable preferences and a temporary home. Create a folder named
Sample folder and pin it with the display label Sample location for
archive drafts. Press Ctrl+B and sample the divider during the close.
Press Ctrl+B again and confirm that it returns to its starting position.

| Composed frame | Divider x | Visible result |
| --- | --- | --- |
| [Files open](gnome-wayland-files-labels/01-open.png) | 418 | The Home count is visible and the long pinned name is shortened to fit. |
| [Control in motion](gnome-wayland-files-labels/02-control-closing.png) | 322 | Home becomes `H...`. The pinned label gains an earlier ellipsis and the count moves with the divider. |
| [Fixed in motion](gnome-wayland-files-labels/03-fixed-closing.png) | 320 | Home keeps its label. The pinned name is revealed only up to the moving edge and the count stays in its original position beyond that edge. |

The [control](gnome-wayland-files-labels/control.json) and
[fixed](gnome-wayland-files-labels/fixed.json) reports record the measured
positions in the 1600-pixel desktop. The macOS ARM64 workspace gate passed,
including the anchored-layout test. Native Windows and macOS frames of
this transition have yet to be captured from these builds.
