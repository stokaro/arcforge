# Compact Files controls and status in GNOME

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47361337275)
built clean source `102bc0e8379da62f3aa1b203e530a0a734474a9a` with the
pinned Rust toolchain. The [build record](gnome-compact-footer/build-info.json)
identifies the executable. The [original run artifact](https://github.com/stokaro/arcforge/actions/runs/47361337275/artifacts/15854911889)
includes the compositor and client traces. The screenshots are unchanged
1600 × 1000 capture frames of an isolated nested desktop. They include the
window decorations and desktop. Ubuntu 24.04.5 ARM64 ran GNOME Shell 46.0,
Mutter 46.2, and Mesa 25.2.8. The 900 × 660 ArcForge client was on a 1× display.
The 2.4× value is ArcForge's UI zoom.

## Reproduction

1. Generate `workspace-demo.zip` with `python3 scripts/generate_ui_fixture.py
   workspace-demo.zip --images`. Its SHA-256 is
   `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`.
2. Launch with fresh Files settings and both side panes visible. Capture empty
   startup and the archive with `Photos/Color-study.png` selected in Outline.
3. Press Ctrl+= 14 times from 1×. Check that the first Files row stays above
   Search and that the status text and version share the bottom row.
4. Click the Files actions button under Search. Check all six menu commands
   and their sensitivity, then dismiss the menu. Repeat in both appearances.

The [light](gnome-compact-footer/light/replay.json) and
[dark](gnome-compact-footer/dark/replay.json) reports record the AT-SPI bounds,
menu state, and unchanged fixture. In the archive scene the status message ends
at client x = 612 px, the version starts at x = 628 px, and the two share
client y = 604 px. At default zoom the Pin and Refresh controls remain available
in the Files footer. At 2.4×, Refresh and Pin are enabled in the menu without
a pinned folder selected. The other four commands depend on the selection.

At this combination of width and app zoom, the table can show only part of its
headers and the Inspector tabs wrap. These frames qualify the Files controls
and status strip. Corresponding macOS, Windows, and Plasma captures at high
app zoom remain open.

## Original frames

| Appearance | Workspace | Frame | PNG SHA-256 |
| --- | --- | --- | --- |
| Light | Startup | [Default zoom](gnome-compact-footer/light/empty/01-default-zoom.png) | `3a62aa29be6688f2951457af5ff4a35175843541dc5c399ab83d29c67427f058` |
| Light | Startup | [2.4× layout](gnome-compact-footer/light/empty/02-compact-files-and-status.png) | `b8339a7803e8a2d32dbe11053e299eaf8ff58f64950c6b870270b88ff8aaf61c` |
| Light | Startup | [Files actions](gnome-compact-footer/light/empty/03-files-actions.png) | `0d78983231384b0453f63265eb0b060f6e3a6e6641c5167d16c7c64dd3df308c` |
| Light | PNG selected | [Default zoom](gnome-compact-footer/light/archive/01-default-zoom.png) | `de19823d9b9f780cf242a2e803e5f38cbe988a43a90bc7cee61b8ea8b15afe7a` |
| Light | PNG selected | [2.4× layout](gnome-compact-footer/light/archive/02-compact-files-and-status.png) | `b7c10b6792a4b9cbe05ba0b5514da008e072381c1abfde4ac873fe34513b0c32` |
| Light | PNG selected | [Files actions](gnome-compact-footer/light/archive/03-files-actions.png) | `5f93cbf8ee8b62910eb1350078bfc1fe2559b5946a1b9ce0b7f064865c809b3b` |
| Dark | Startup | [Default zoom](gnome-compact-footer/dark/empty/01-default-zoom.png) | `772200a7203500c45e5c529e58db7e2d599d21063b32126d217991d4f527dcdb` |
| Dark | Startup | [2.4× layout](gnome-compact-footer/dark/empty/02-compact-files-and-status.png) | `3f5558aea87f6ddd3af11d38dfee030ff9b971f99a21660d05f43581c0800981` |
| Dark | Startup | [Files actions](gnome-compact-footer/dark/empty/03-files-actions.png) | `e4676325306531ea419bee3f084dd4079bf606f6dc757efb4d49b57f01fbe1b2` |
| Dark | PNG selected | [Default zoom](gnome-compact-footer/dark/archive/01-default-zoom.png) | `f23141ad8261fb50d8daf43395a816418eccfe6177c2b164e9f9d06a0045c7e3` |
| Dark | PNG selected | [2.4× layout](gnome-compact-footer/dark/archive/02-compact-files-and-status.png) | `7eff7f15efafba46aa1e5622ec1863de49549bd39e1ab66156992633d42374bb` |
| Dark | PNG selected | [Files actions](gnome-compact-footer/dark/archive/03-files-actions.png) | `8a4fdc7bc10726d5779444d6ab10f5607431be2f2f65c3045fe9eefdfa72907c` |
