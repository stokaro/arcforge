# Linux Open with no chooser backend

[03-actionable-diagnostic.png](03-actionable-diagnostic.png) repeats the
no-backend replay of `01-picker-unavailable.png` with the chooser diagnosis
that names the failed part and the fix. ArcForge ran with a session bus
address that does not exist and without `arcforge-alert-gtk` beside the
executable, on Openbox X11. Ctrl+O left this line above the status bar:

> Could not open the file chooser: No D-Bus session bus is running, so the
> desktop file chooser portal cannot be reached. The bundled GTK file chooser,
> arcforge-alert-gtk, is missing. To fix this, reinstall ArcForge, or start
> ArcForge from a desktop session.

Tesseract read the same text from the frame. The archive window kept X11
focus, the selected row and its preview stayed, and the ZIP hash did not
change. The same package with its helper opened the owned GTK dialog with the
workspace as owner, and Escape returned focus with the selection and preview
kept.

| Item | Value |
| --- | --- |
| Product source | `p1/accessibility` `cfad2ae9`. The package was built from probe commit `c2af2411`, whose `crates`, `apps`, `vendor` and `Cargo.lock` trees match `cfad2ae9`. `BUILD-INFO.json` reports a clean tree |
| Build | `cargo xtask package --target x86_64-unknown-linux-gnu`, checksum verified before launch |
| Replay | `scripts/check_x11_picker_no_backend.py --mode no-backend`, after `--mode gtk-fallback` on the same package |
| Fixture | `PickerDemo.zip` with one stored entry, `Guide Notes.txt`, created by the replay |
| Desktop | Ubuntu 24.04.5 x86_64, Xvfb 21.1.12 at 1600 × 1000, 96 DPI, Openbox 3.6.1, GTK 4.14.5, libadwaita 1.5.0 |
| Window | 1440 × 820 settings, scale 1, Light. The frame is the whole X11 screen, including Openbox decorations |
| Input | One XTEST click selects the row, then Ctrl+O |
| Run | [48565727699](https://github.com/stokaro/arcforge/actions/runs/48565727699), job `x11-picker`, artifact `linux-x11-picker` |

The PNG is the original capture, copied unaltered from the artifact.
