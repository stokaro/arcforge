# Archive workspace in Plasma Wayland

Debian 13 ARM64 ran Plasma Shell 6.3.6 and KWin Wayland `4:6.3.6-1+deb13u1` in Breeze light. KWin used QPainter on a 1440 × 900 logical output at scale 1 inside Weston Pixman. The unchanged PNGs show the 1600 × 1000 outer Xvfb desktop at 96 dpi. ArcForge was a native Wayland client with `DISPLAY` unset. The [Wayland trace](wayland-events.txt) includes the client geometry and pointer input.

The application binary was built from [ce3f999](https://github.com/stokaro/arcforge/commit/ce3f9994aac9c62b25ae2f09433c3b3ccc4759a9) with Rust 1.100.1 and `CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`. The app and its dependencies match main [b382c63](https://github.com/stokaro/arcforge/commit/b382c63c561e144eccaabf66006b9bc687bc324c), which added only documentation and Mutter captures. Generate the 100-entry `outline-demo.zip` with `python3 scripts/generate_ui_fixture.py outline-demo.zip --long-outline`. The fixture's SHA-256 was `75e4b65a7d2c9844fc4df4702ce951a3b9731d57d2f2258881edccfb24331aaa` before and after the replay.

## View menu and panes

Start with fresh portable settings, the light appearance, the default Outline, and a 1280 × 800 client. Select `entry-000.txt` and wait for its preview to show CRC32 verification. The composed caption and menu labels are readable. The Name, Modified, Size, Kind, and Ratio columns fit with both panes open. The inspector shows the selected filename, preview, detached-preview button, and attributes in that order.

| Frame | Input and resulting state |
| --- | --- |
| [01 · Selected file](01-workspace.png) | The initial selected row, text preview, and file properties remain readable with both panes open. |
| [02 · View menu](02-view-menu.png) | Click View at `(276, 125)`. The menu shows Outline, Full paths, Flat list, Columns, Icons, and both pane toggles. |
| [03 · Files closed](03-files-closed.png) | Choose Files pane at `(324, 407)`. The archive expands left and the selected file preview stays visible. |
| [04 · Inspector closed](04-inspector-closed.png) | Restore Files at `(226, 159)`, then close Inspector at `(1414, 159)`. The archive expands right and still reports one selected row. |
| [05 · Restored](05-panes-restored.png) | Click Inspector again. The same row and its verified preview reappear with both panes open. |

## Rectangle selection

Start in the blank part of a populated Name row. The positions in the table are outer desktop pixels. The Wayland client receives both moves outside its surface and both releases. A second capture taken one second after each release has zero differing pixels in the 1280 × 800 client. The released multi-selection stays visible and the inspector shows Archive Info.

| Direction | Held pointer path | In the list | Held outside | Released |
| --- | --- | --- | --- | --- |
| Down | Press `(570, 268)`, move to `(653, 743)`, then hold below the window at `(653, 949)`. | 18 selected | [31 selected](06-held-below.png) | [36 selected](07-released-below.png) |
| Up | Press `(570, 854)` in the scrolled Outline, move to `(653, 320)`, then hold above the window at `(653, 66)`. | 20 selected | [31 selected](08-held-above.png) | [36 selected](09-released-above.png) |

## Motion preference and compact width

KDE portal 6.3.5 reported the standard `org.freedesktop.appearance` `reduced-motion` key unavailable. In the isolated KDE profile, set the animation factor while ArcForge is running with `kwriteconfig6 --file kdeglobals --group KDE --key AnimationDurationFactor --notify 0`. Open and close each pane from its toolbar button, first at factor 0, then at 1, then back at 0. Sample the composed `#bebebe` divider through X11 at four different vertical positions. The [divider traces](divider-traces.json) contain the observed changes and samples per transition. At factor 0, all eight transitions moved directly between endpoints. At factor 1, all four transitions passed through 10–13 sampled intermediate positions. The opposite divider stayed fixed throughout. [Inspector in motion](10-inspector-sliding.png)

Drag the right KWin window border from `(1463, 560)` to `(1083, 560)` with both panes open. The native client settles at 900 × 800. The command strip and both panes remain visible. The compact Outline starts with Name and Modified, with the remaining columns to the right. Move the pointer into the Outline at `(670, 565)` and scroll horizontally right to reach Size, Kind, and Ratio. [Compact Outline](11-compact-outline.png) · [Metadata after horizontal scrolling](12-compact-metadata.png)

## Reproduction boundaries

Use an isolated D-Bus session, Weston with `--backend=x11 --renderer=pixman` on Xvfb, and a byte-identical KWin executable without its optional scheduling capability. Start KWin with `KWIN_COMPOSE=Q`, `-platform offscreen`, and `--wayland-display` pointing at the outer Weston socket. Start Plasma Shell and ArcForge on the inner KWin socket. Drive the outer display with XTEST pointer events, letting the motion reach the inner client before pressing or releasing the button. Use `xdotool click 7` for repeated horizontal wheel ticks. Capture the outer desktop with `import -window root`.

The default internal Qt Wayland platform plugin failed to initialize in this container. The offscreen Qt setup retained KWin's live compositor output in Weston, as shown by Plasma's panel and the native KWin frame. This run covers Breeze light, integer scale 1, and the pictured Outline and pane actions. Dark appearance, fractional scale, current Plasma generations, and the other archive views need separate evidence. The [X11 motion replay](../kde-pane-motion/README.md) and [Mutter Wayland replay](../mutter-wayland/README.md) cover their own settings and window systems.
