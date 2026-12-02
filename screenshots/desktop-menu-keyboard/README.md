# Linux application menu keyboard access

## Captured states

The X11 control ran ArcForge at `6debea0a428ebeffe69fff62c1d441514cdae8c4`.
The corrected X11 and Wayland runs used
`4330a11824e2f19079459f4f6e1893f276400632`. Both Linux binaries were built
with the pinned Rust 1.100.1 toolchain and the workspace lockfile.

| State | Original frame |
| --- | --- |
| The baseline is at empty startup after Alt+V. A subsequent pointer click opens View. | [Openbox X11 baseline](openbox-x11/01-baseline-alt-v.png) |
| The pointer is parked over Help while F10 opens File. | [Openbox X11 File](openbox-x11/02-f10-file.png) |
| View's Files command hides the pane at empty startup. | [Openbox X11 Files hidden](openbox-x11/03-files-hidden.png) |
| Shift+F10 opens the selected archive entry's row menu after the File menu is dismissed. | [Openbox X11 row menu](openbox-x11/04-row-menu.png) |
| Alt+V opens View with `needle` still in Files Search. | [Plasma Wayland View](plasma-wayland/01-alt-v-from-search.png) |
| Escape closes the menu. Typing `tail` continues editing the field without clicking it. | [Plasma Wayland Search](plasma-wayland/02-editor-focus-restored.png) |
| F10 leaves the edited filename visible during inline rename. Escape then restores the original filename. | [Plasma Wayland inline rename](plasma-wayland/03-inline-rename.png) |

Debian 13.8 ARM64 ran both sessions at 1× with the Light appearance. Openbox
3.6.1 ran in a 1600 × 1000 Xvfb desktop at 96 DPI. Plasma 6.3.6 and Breeze ran
in a 1440 × 900 KWin Wayland desktop nested in Weston 14.0.2 with a 1600 ×
1000 Xvfb outer display. The client was launched with `DISPLAY` unset for the
Wayland run. The PNGs are full 1600 × 1000 output captures including window
chrome. The Wayland server advertised scale 1. [Client protocol excerpt](plasma-wayland/protocol-excerpt.txt)

## Replay

1. Start ArcForge with empty portable settings and the Light appearance.
   Park the pointer over Help and press F10. Press Down to highlight a
   File item, then Right twice to move through Edit to View. Press Down
   and Enter to hide Files. Use Alt+V and the same action to restore it.
2. Click Search Files and type `needle`. Open View with Alt+V, press Escape,
   and type `tail`. The field should read `needletail`. Click View and move
   the pointer over Edit to check pointer switching as well.
3. Open an archive containing a single text entry named `README.txt`. Select
   it, press F10, and then press Shift+F10 and Delete. File should stay open,
   with the selected entry preserved. Press Escape and then Shift+F10 to
   open the entry's context menu. Dismiss it, press F2, and type `draftname`.
   Press F10 and then Escape. The edit stays visible after F10 and the
   original entry name returns after Escape.

The replay sent X11 input through `xdotool`. For Plasma, KWin forwarded
those events to the ArcForge client as native Wayland keyboard events.
Window-level evidence covers these two sessions. GNOME Shell, Windows
portable fallback interaction, and other scale and appearance settings
remain outside this run. Both Windows targets passed compilation checks.
