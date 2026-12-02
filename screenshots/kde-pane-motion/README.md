# Pane motion in KDE

This check covers ArcForge's Files pane and Inspector under KWin X11 for [issue #334](https://github.com/stokaro/arcforge/issues/334). KDE Portal 6.3 does not expose the standard reduced-motion key. On supported newer KDE versions, the portal derives that key from the global animation duration. [KDE Portal 6.3](https://github.com/KDE/xdg-desktop-portal-kde/blob/v6.3.6/src/settings.cpp) · [KDE Portal 6.6](https://github.com/KDE/xdg-desktop-portal-kde/blob/v6.6.0/src/settings.cpp#L264-L283)

## Environment and fixture

Debian 13 x64, KWin 6.3.6, KDE portal 6.3.5, software OpenGL, and a 1600 × 1000 Xvfb desktop at 1×. The native ArcForge client was 1280 × 800 in light mode. The root captures include KWin's Breeze caption. The container used a disposable desktop profile, a session bus, and a private X11 display.

Generate the public fixture with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`. Fixture SHA-256 `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`. The baseline used the packaged source `8f2137a718523951e8729aaf91d98ac3134b57de`, whose tree matches `7fb67ea`. The fixed binary used that baseline and the `portal.rs` blob `c1141ccc347533b52127ebe6ed5bd1814444a6d8` committed in `4ec89c5`. Build with `cargo build --locked -p arcforge` and Rust 1.100.1.

## Reproduction

1. In the isolated KDE profile, run `kwriteconfig6 --file kdeglobals --group KDE --key AnimationDurationFactor --notify 0`. Start ArcForge with the fixture and both panes open.
2. Click Files to close and reopen it. Repeat with Inspector. Sample the rendered vertical divider during each transition. This run used XTEST clicks and X11 pixel reads from client row 680, about every 4 ms. Both dividers use the same `#bebebe` line. The first client-relative click was `(42, 45)` for Files and `(1219, 45)` for Inspector.
3. While ArcForge remains open, repeat with the factor `1`, then restore it to `0` and repeat. `kwriteconfig6 --notify` emits `/kdeglobals` `org.kde.kconfig.notify.ConfigChanged` with the `KDE` group and `AnimationDurationFactor` key. Check that the other divider stays stationary.

The [divider traces](kde-x11/divider-traces.json) store elapsed milliseconds and widths in pixels. The baseline moved through intermediate widths in all 12 transitions. The fix jumped directly between endpoints in all eight transitions with the factor at zero. With the factor at one, all four transitions showed 21–22 different widths and reached their endpoints after about 264–270 ms from the click.

| Composed frame | Visible state | PNG SHA-256 |
| --- | --- | --- |
| [Baseline still sliding](kde-x11/01-baseline-still-sliding.png) | Files still occupies part of the window while KDE is set to Instant. | `a8186ed290c26a21ff20614248faf57eea105e65db8459eb71554fc4951deef9` |
| [Files hidden](kde-x11/02-files-hidden-instantly.png) | The archive takes the former Files space and Inspector stays in place. The trace shows the direct jump. | `a5c9d1f1b52cf4b883abb68d9cb9730e86592db7579c0ead83d5f7821b8ffa00` |
| [Inspector sliding](kde-x11/03-inspector-sliding.png) | After the live change to an enabled animation, the moving divider reveals more archive space. The inspector remains pinned to the right edge. | `268690ae287d55727ac961e9e05b0a2297920fa1922365d317859bfeda2fd376` |

The container denied public portal reads of `/proc/<pid>/root`. The test exercised real KConfig notifications and ArcForge's older-Plasma fallback. Composed Plasma Wayland, application motion through the GNOME frontend, and a native Windows preference-change run remain open under #334.
