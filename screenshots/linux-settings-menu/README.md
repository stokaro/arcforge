# Settings on Linux

| Desktop | Menu | Window after Enter |
| --- | --- | --- |
| Plasma Wayland, Breeze Light | [Settings](plasma-light/01-menu.png) | [Configure ArcForge](plasma-light/02-settings.png) |
| Plasma Wayland, Breeze Dark | [Settings](plasma-dark/01-menu.png) | [Configure ArcForge](plasma-dark/02-settings.png) |
| Openbox X11, light | [Edit > Preferences](x11/01-menu.png) | Same command, separate window |

These are unaltered Xvfb screen captures from ArcForge on Ubuntu 26.10
ARM64 at 1280 × 900, scale 1. They include actual window decorations.
Plasma 6.7.5 and KWin 6.7.5 ran nested on Xvfb 21.1.24 with software
rendering, an active Plasma panel and the KDE Settings portal. ArcForge
ran as a Wayland client with `DISPLAY` unset. The X11 control ran under
Openbox 3.6.1 with `XDG_CURRENT_DESKTOP=ubuntu:GNOME`. It demonstrates
the other menu layout. It does not show GNOME Shell. macOS and Windows
keep their existing settings commands and were not captured in this run.

## Reproduce

Build the default desktop edition at `7a143d844dd30f0abbe211c4c7bda2b95db3de96`
with `CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`.
The captures preceded the commit. The remaining changes were tests,
documentation and replay scripts. Use a fresh profile and this synthetic
archive in an empty directory.

```python
from zipfile import ZipFile, ZipInfo

with ZipFile("Café & Ångström.zip", "x") as archive:
    for name in ("Notes.txt", "Plans/Tuesday.txt", "Plans/Archive/Report.pdf",
                 "Plans/._hidden", "Fonts/"):
        archive.writestr(ZipInfo(name, (2026, 1, 1, 12, 30, 0)), name.encode())
```

1. On Plasma choose Breeze Light or Breeze Dark. Leave ArcForge set to
   **Follow System Style**. Open the ZIP. Wait for the three top-level rows
   and the five-entry summary. Press **Alt+S** and wait for **Configure
   ArcForge…** with **Ctrl+,**. On X11 use **Alt+E** and look at the end of Edit.
2. On Plasma press Down and Enter. On X11 press Up and Enter. Wait for
   **ArcForge Settings**, with **General** selected and focus in Search.
3. On Plasma, leave Settings open. Switch the desktop color scheme to the
   other Breeze scheme and back. Press Escape and then **Ctrl+,**.

The menu text and shortcut fit in both themes. The settings window,
toolbar, list and inspector follow the same theme. At (594, 680) the
settings background changed from RGB (36, 36, 38) to (249, 249, 250)
and back during the dark run. The light run reversed that sequence.
The main list at (1105, 701) changed between (30, 30, 30) and white.
Before the fix, Settings stayed light on the dark desktop. Focus in
Search, the side borders and the group of 12 pages remain visible.
The desktop clock and unconfigured panel launchers belong to the test
session. No wallpaper, panel or window content has been replaced.

[The native keyboard and context menu run](https://github.com/stokaro/arcforge/actions/runs/49706222485)
used the same application code at `7a143d844` with a diagnostic workflow
on top. All five jobs passed. The keyboard traces include the round trip
from Go to Help and back, through Settings only on Plasma. The separate
Plasma menu replay also verified the source archive after all six checks.

See the [desktop comparison](../../docs/reference/betterzip-6.md)
and [keyboard commands](../../docs/commands.md).
