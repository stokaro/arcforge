# Reach Settings from the compact Linux File menu

The debug application from clean source `fb610674985ec55a3deda7a4f62015df62f58b69`
ran on Ubuntu 24.04.5 ARM64 with GNOME Shell 46.0 and Mutter 46.2. The
nested 1440 × 900 Wayland output used system scale 1×. ArcForge used a 900 × 660
requested client size and 2.4× app zoom. The original 1600 × 1000 PNGs
include the composed GNOME desktop and window controls.
[All 16 original frames and raw replay](https://github.com/stokaro/arcforge/actions/runs/47471276460/artifacts/15911539744)

| Scene | Capture |
| --- | --- |
| Top of File with an archive open and a PNG selected | [Light](light/archive/01-file-menu.png) |
| Settings exposed by clicking the scrollbar track | [Light](light/archive/02-pointer-revealed-settings.png) |
| Up reveals Settings from the top of File at empty startup | [Dark](dark/empty/03-keyboard-revealed-settings.png) |
| Enter opens a focused Settings window | [Dark](dark/empty/04-focused-settings.png) |

The replay passed at empty startup and with `Photos/Color-study.png`
selected, in light and dark. It confirmed Settings opens from both mouse
and keyboard, Escape restores keyboard focus to the workspace, and
reopening File or switching File → Edit → File returns to the first row.
The ZIP bytes stayed unchanged. The overlay scrollbar can cover part of
the shortcut label while hovered. The nested compositor did not deliver
the synthetic wheel event in a separate run. Native wheel input and the
Plasma and Windows portable-menu fallback remain unverified here.
[Replay results](replay.json) · [Earlier wheel attempt](https://github.com/stokaro/arcforge/actions/runs/47470772066)

## Reproduce

Use the [GNOME replay workflow and driver](https://github.com/stokaro/arcforge/blob/65e2eae45df3a16e5144c4884fb30143c779711e/.github/workflows/gnome-workspace-475-probe.yml).
Build the recorded source with `cargo build --locked -p arcforge`.
Generate the fixture with
`python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`.
The generated archive has SHA-256
`eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`.

Open an empty window or select the PNG in the fixture, then press Ctrl+=
14 times. Open File with Alt+F, click near the bottom of its scroll track,
click Settings, and close it with Escape. Reopen File with F10 and press
Up to reveal Settings. Press Right, Left, Up, and Enter to check that
switching menus resets File and that keyboard activation opens Settings.
The replay observes AT-SPI menu and scrollbar bounds and Wayland keyboard
focus before and after each Settings window.
