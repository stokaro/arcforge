# Keep the startup actions visible in a short workspace

The empty ArcForge workspace reserves room for the drop hint and both
archive actions before sizing the drop outline. The existing compact
spacing now applies to the portable workspace as well as native AppKit.

| Scene | Light | Dark |
| --- | --- | --- |
| Empty 900 × 660 client at 2.4× app zoom | [Original frame](gnome-wayland/light/01-compact-empty-workspace.png) | [Original frame](gnome-wayland/dark/01-compact-empty-workspace.png) |

GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04.5 ARM64 ran the unmodified
debug binary from source `a8dd26e48ca9f614e9dfbf52628647eef97f7fc3`.
The nested Wayland output was 1440 × 900 at 1×. The 1600 × 1000 PNGs
include the composed GNOME desktop and window controls. No archive or
fixture is needed for startup.
[Original captures and replay](https://github.com/stokaro/arcforge/actions/runs/47474558632/artifacts/15913570736)

In both appearances the toolbar bottom was at client y=153. The drop
hint was at y=324–372, Open archive at y=398–474, and New Archive at
y=487–554. The status footer text began at y=604. AT-SPI exposed both
buttons as focusable. The narrow Files pane still truncates the search
placeholder and some locations at this zoom. Native replay of the
corrected revision on Windows and Plasma remains open.
[Measured bounds and source](gnome-wayland/replay.json)

## Reproduce

Use the [GNOME Shell replay workflow](https://github.com/stokaro/arcforge/blob/71be3b182efc28dc3e570ca19b9563172b698e0f/.github/workflows/gnome-workspace-475-probe.yml).
Build the recorded revision with `cargo build --locked -p arcforge`.
Launch into an empty 900 × 660 client with a fresh profile, both side
panes open, and either appearance. Press Ctrl+= fourteen times. Verify
the drop hint and both archive buttons fit between the command strip
and status footer, and confirm the buttons remain keyboard focusable.
