# Pane motion in KDE

This check covers ArcForge's Files pane and Inspector under KWin X11 for [issue #334](https://github.com/stokaro/arcforge/issues/334). KDE Portal 6.3 does not expose the standard reduced-motion key. On supported newer KDE versions, the portal derives that key from the global animation duration. [KDE Portal 6.3](https://github.com/KDE/xdg-desktop-portal-kde/blob/v6.3.6/src/settings.cpp) · [KDE Portal 6.6](https://github.com/KDE/xdg-desktop-portal-kde/blob/v6.6.0/src/settings.cpp#L264-L283)

## Environment and fixture

Debian 13 x64, KWin 6.3.6, KDE portal 6.3.5, software OpenGL, and a 1600 × 1000 Xvfb desktop at 1×. The native ArcForge client was 1280 × 800 in light mode. The root captures include KWin's Breeze caption. The container used a disposable desktop profile, a session bus, and a private X11 display.

Generate the public fixture with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`. Fixture SHA-256 `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`. The baseline used the packaged source `8f2137a718523951e8729aaf91d98ac3134b57de`, whose tree matches `7fb67ea`. The fixed binary used `87eb9794c4330733b0ec0121a07b28c22142b372`, the KDE patch on main `ffedb64`. Build with `cargo build --locked -p arcforge` and Rust 1.100.1.

## Reproduction

1. In the isolated KDE profile, run `kwriteconfig6 --file kdeglobals --group KDE --key AnimationDurationFactor --notify 0`. Start ArcForge with the fixture and both panes open.
2. Click Files to close and reopen it. Repeat with Inspector. Sample the rendered vertical divider during each transition. This run used XTEST clicks and X11 pixel reads from client row 680, about every 4 ms. Both dividers use the same `#bebebe` line. The first client-relative click was `(42, 45)` for Files and `(1219, 45)` for Inspector.
3. While ArcForge remains open, repeat with the factor `1`, then restore it to `0` and repeat. `kwriteconfig6 --notify` emits `/kdeglobals` `org.kde.kconfig.notify.ConfigChanged` with the `KDE` group and `AnimationDurationFactor` key. Check that the other divider stays stationary.

The [divider traces](kde-x11/divider-traces.json) store elapsed milliseconds and widths in pixels. The baseline moved through intermediate widths in all 12 transitions. The fix jumped directly between endpoints in all eight transitions with the factor at zero. With the factor at one, all four transitions showed 17–20 different widths and reached their endpoints after about 254–276 ms from the click.

| Composed frame | Visible state | PNG SHA-256 |
| --- | --- | --- |
| [Baseline still sliding](kde-x11/01-baseline-still-sliding.png) | Files still occupies part of the window while KDE is set to Instant. | `a8186ed290c26a21ff20614248faf57eea105e65db8459eb71554fc4951deef9` |
| [Files hidden](kde-x11/02-files-hidden-instantly.png) | The archive takes the former Files space and Inspector stays in place. The trace shows the direct jump. | `b9a3011ca2980ddae709cb7b2ad3ef4cc05d3880ae6111c88db49ad44e7e7eab` |
| [Inspector sliding](kde-x11/03-inspector-sliding.png) | After the live change to an enabled animation, the moving divider reveals more archive space. The inspector remains pinned to the right edge. | `15ea065e4b8539d125cacc381a815a89c6a6a65e3f6ebbe9f8783fcac230b8cc` |

The container denied public portal reads of `/proc/<pid>/root`. The test exercised real KConfig notifications and ArcForge's older-Plasma fallback. Composed Plasma Wayland, application motion through the GNOME frontend, and a native Windows preference-change run remain open under #334.

## Empty startup on Plasma Wayland

Both toolbar buttons closed and reopened their panes before any archive was
opened. With KDE's animation factor at `1`, the replay observed 13 to 14
distinct widths per transition. At factor `0`, only the starting and ending
widths appeared, with the first changed sample 14 to 39 ms after release.
The other pane stayed fixed. Both panes returned to their original rendered
widths of 219 and 330 pixels when reopened. The [enabled-startup trace](plasma-empty-startup-arm64/enabled-startup.json)
covers the live switch from `1` to `0` and back in the same process. The
[disabled-startup trace](plasma-empty-startup-arm64/disabled-startup.json)
covers a separate process started with factor `0` already set.

The clean [Linux ARM64 bundle](https://github.com/stokaro/arcforge/actions/runs/47300879574/artifacts/15825925191)
reports CI merge commit `3744ed44ba6e87b4fab0075efe4c2fccf1ecaee1` and
tree `15ecc6f17b2592cc34a221e8aa0e3eba0b7af623`, identical to the head of
[#467](https://github.com/stokaro/arcforge/pull/467). That tree differs from
main `91d55501` only in the 7z provider interface. The download matched
its bundle SHA-256 sidecar. Each replay report records the running binary
digest and confirms a Wayland toplevel and delivered primary-button events.

Debian 13.8 ARM64 ran Plasma and KWin 6.3.6 at 1×. KWin used QPainter
inside Weston 14.0.2 with Pixman. Xvfb supplied a 1600 × 1000 desktop
at 96 DPI. The 1100 × 680 light client ran with synthetic home folders and
a fresh portable configuration. The original screenshots include KWin's
window controls. Menu and toolbar text fit in this scene, including the
disabled Add files and Extract labels. Inspector shows the empty-state hint
and the central Open archive and New Archive buttons remain visible.
[Package versions](plasma-empty-startup-arm64/versions.txt)

| Original frame | Observed state |
| --- | --- |
| [01 · Empty workspace](plasma-empty-startup-arm64/01-startup.png) | Both panes open. The central drop target and Inspector empty-state hint are visible. |
| [02 · Files closing](plasma-empty-startup-arm64/02-files-closing.png) | Files remains anchored to the left while its divider moves. Inspector stays open. |
| [03 · Inspector closing](plasma-empty-startup-arm64/03-inspector-closing.png) | The right divider moves and Inspector's contents clip at the moving edge. Files stays open. |
| [04 · Files closed](plasma-empty-startup-arm64/04-files-hidden-with-motion-disabled.png) | The center occupies the space to the left after the disabled transition. |
| [05 · Inspector closed](plasma-empty-startup-arm64/05-inspector-hidden-with-motion-disabled.png) | The main area expands to the right while Files retains its width. |

Reproduce in an isolated nested Plasma session with `DISPLAY` pointing at
the outer Xvfb and `WAYLAND_DISPLAY` pointing at KWin. Give the Weston X11
window focus with `xdotool windowfocus --sync`, using the window ID in
Weston's `x11 output` log line. The
[replay](../../scripts/check_plasma_startup_motion.py) uses Pillow, python-xlib,
Tesseract and KConfig's command-line tools. Run it twice from the repository
root with fresh paths. It writes the KDE settings inside each output directory.

```sh
python3 scripts/check_plasma_startup_motion.py /path/to/arcforge /tmp/panes-enabled \
  --source 3744ed44ba6e87b4fab0075efe4c2fccf1ecaee1
python3 scripts/check_plasma_startup_motion.py /path/to/arcforge /tmp/panes-disabled \
  --source 3744ed44ba6e87b4fab0075efe4c2fccf1ecaee1 --initial-factor 0
```

The measurements cover the light startup scenario at 1×. The separate
[divider replay](../sidebar-resize/README.md#held-reversal-on-plasma-wayland-at-125)
covers resizing and reversal at 125% with an archive open.
