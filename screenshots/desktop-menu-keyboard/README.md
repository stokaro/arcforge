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
Both Windows targets passed compilation checks. Windows portable fallback
interaction and other scale and appearance settings still need a live replay.

## GNOME Shell Wayland

Ubuntu 24.04 ARM64 ran GNOME Shell 46.0 and Mutter 46.2 in a GNOME
Session Manager session. The nested compositor used software Mesa on a
1600 × 1000 Xvfb outer display at 96 DPI, with a 1440 × 900 logical output
at scale 1. The Light appearance was explicit. ArcForge was built from
`f6cc141de5fad9efe1f132cf18e69f074d27afeb` with
`cargo build --locked -p arcforge` on pinned Rust 1.100.1.
It connected to Wayland with `DISPLAY` unset. XTEST sent pointer and
keyboard input to the compositor, and the Wayland client reported the
forwarded events. The PNGs are full outer-display captures with window
chrome. [Client protocol excerpt](gnome-shell-wayland/protocol-excerpt.txt)

| Replay | Observed result and original frames |
| --- | --- |
| Application menu | All steps above passed. F10 opened File with the pointer over Help. View toggled Files at empty startup. Alt+V and Escape returned focus to Search, and the archive row menu became available after the application menu closed. [F10](gnome-shell-wayland/01-f10-file.png) · [Files hidden](gnome-shell-wayland/02-files-hidden.png) · [Search focus](gnome-shell-wayland/03-search-focus-restored.png) · [Row menu](gnome-shell-wayland/04-row-menu.png) |
| Files and Inspector motion | At startup with animations disabled, both panes moved directly to their endpoints. After enabling animations, sampled close and reopen motions had 18 to 23 distinct widths. Disabling animations again in the same process restored the direct transitions. [Files closing](gnome-shell-wayland/05-files-closing.png) · [Inspector closing](gnome-shell-wayland/06-inspector-closing.png) · [Twelve sampled transitions](gnome-shell-wayland/motion-report.json) |
| Outline rectangle selection | Holding the button beyond the window caused autoscroll in both directions. The selection grew from 17 to 40 entries downward and from 17 to 39 upward, then stayed selected after release outside. The source fixture had the same SHA-256 digest before and after the replay. [Held below the window](gnome-shell-wayland/07-marquee-held-below-window.png) · [Selection retained after release above the window](gnome-shell-wayland/08-marquee-retained-above-window.png) · [Selection counts and coordinates](gnome-shell-wayland/marquee-report.json) |

For a nested replay, register `gnome-shell --nested --wayland --no-x11` as
the required display-server component of a GNOME session. Wait until
`org.gnome.SessionManager.IsSessionRunning` returns true. Start ArcForge
with fresh portable settings in the resulting Wayland environment and
follow the menu steps above. The menu fixture is a ZIP containing one
`README.txt` entry.

For motion, start at empty startup with both panes open. Use
`gsettings set org.gnome.desktop.interface enable-animations false`, then
repeat with `true` and `false` while ArcForge stays open. At each setting
read `org.gnome.desktop.interface / enable-animations` through the public
Settings portal and capture the pane dividers during one close and one
reopen of each pane. This software compositor reported disabled by
default. The motion replay used Shell's `--force-animations` option so
the portal could expose both values of the user preference. The replay
confirmed each effective portal value before toggling the panes.
[GNOME Shell option](https://github.com/GNOME/gnome-shell/blob/46.0/src/main.c) · [GNOME Settings portal](https://github.com/GNOME/xdg-desktop-portal-gnome/blob/46.2/src/settings.c)

For the rectangle, open a ZIP fixture with 180 regular entries named
`Note 001.txt` through `Note 180.txt` in a 1100 × 680 window. Start in
the empty area to the right of an entry name, then hold the drag
beyond the bottom edge before releasing. Repeat toward the top edge.
Read the selected count both before crossing the edge and after release.
Physical display behavior, divider drag resize, and fractional display
scaling remain unverified in this run.
