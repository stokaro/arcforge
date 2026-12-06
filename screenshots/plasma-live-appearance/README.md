# Live system appearance on Plasma Wayland

[The native replay](https://github.com/stokaro/arcforge/actions/runs/47649768936)
kept one archive open while changing the desktop palette. With **Follow System
Style** selected, the Breeze title bar and the ArcForge workspace both changed
between light and dark. With **Light** selected in ArcForge, the workspace
stayed light through two subsequent desktop palette changes. KWin continued
to draw the title bar in the desktop's palette.

The [build record](application-build.json) identifies the x64 debug application
from clean source [d039d900](https://github.com/stokaro/arcforge/commit/d039d900f8b65019459f7d166b0c9ca41d10099f).
[The build job](https://github.com/stokaro/arcforge/actions/runs/47648903741)
ran `cargo build --locked -p arcforge --target x86_64-unknown-linux-gnu` with Rust 1.100.1.
The replay used Debian 13.8 x64, Plasma and KWin 6.3.6 with Breeze, and
the KDE XDG Desktop Portal. The client was 900 × 660 at 1×. The 1600 × 1000
PNG frames preserve the original capture of the nested 1440 × 900 desktop,
including the KWin title bar, window controls, and Plasma panel. See the [package versions](versions.txt)
and [measurements](replay.json).

| Scene | Breeze scheme | KWin title bar | ArcForge workspace |
| --- | --- | --- | --- |
| [01. Follow System Style at startup](01-system-light.png) | Light | Light | Light |
| [02. Change the desktop to Dark](02-system-dark.png) | Dark | Dark | Dark |
| [03. Choose Light in ArcForge](03-light-override-under-dark.png) | Dark | Dark | Light |
| [04. Change the desktop to Light](04-light-override-under-light.png) | Light | Light | Light |
| [05. Change the desktop back to Dark](05-light-override-back-under-dark.png) | Dark | Dark | Light |
| [06. Choose Follow System Style](06-system-dark-restored.png) | Dark | Dark | Dark |
| [07. Change the desktop back to Light](07-system-light-restored.png) | Light | Light | Light |

## Reproduce

1. Use a disposable Plasma Wayland session with Breeze and the KDE desktop
   portal. The [workflow](https://github.com/stokaro/arcforge/blob/82b47a0dbae86d78ee2c2f1ac64340c585d84764/.github/workflows/plasma-live-system-appearance.yml)
   installs the desktop and starts it in a nested KWin session.
2. Run the [replay driver](https://github.com/stokaro/arcforge/blob/82b47a0dbae86d78ee2c2f1ac64340c585d84764/scripts/probe_plasma_live_appearance.py)
   through the workflow's session launcher. The driver creates
   `Appearance replay.zip` with two small text members, starts ArcForge in
   Follow System Style, and selects `Selection.txt`. The Inspector shows
   the verified preview and collapsed metadata.
3. Switch between `BreezeLight` and `BreezeDark` with
   `plasma-apply-colorscheme`. Use **View → Appearance** when the sequence
   calls for **Light** or **Follow System Style**. For each scene, the
   replay checks the desktop and portal settings, the stored app preference,
   the palette of the actual desktop pixels, and the same focused window and
   selected file. It checks the archive bytes again after the last switch.

This covers a live appearance change on Plasma Wayland at 1× for
[#476](https://github.com/stokaro/arcforge/issues/476). The
[200% workspace replay](../plasma-hidpi-workspace/README.md) exercises the two
desktop palettes in separate sessions. Other platforms and fractional scales
are outside this replay.
