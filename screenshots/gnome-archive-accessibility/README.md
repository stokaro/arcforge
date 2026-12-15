# Archive selection and folder disclosure on Linux

The application tree exposes **Archive contents** as a tree table. File
and folder rows are selectable and report their selection state. Opening
or closing Documents leaves the selected file and its Inspector intact.
An independent AT-SPI client recorded the roles, states, and actions in
GNOME and KDE Plasma.

## GNOME Wayland

| Action | Observed result |
| --- | --- |
| Invoke the README.txt row's Click action | README.txt reports Selected and the Inspector shows its text. [Original frame](02-selected.png) |
| Invoke the Expand Documents button | Documents reports Expanded, Guide.txt appears in the tree, and README.txt stays selected. [Original frame](03-expanded.png) |
| Invoke the Collapse Documents button | Documents reports Collapsed, Guide.txt leaves the tree, and README.txt stays selected. [Original frame](04-collapsed.png) |
| Click the Data row through the GNOME Wayland seat | Data reports Selected, README.txt clears Selected, and the Inspector shows Data. [Original frame](05-pointer-selection.png) |

Before the fix, the same native AT-SPI client saw rows under a generic
panel and Checked on the selected file at `853dd94`. The updated tree
exposes selection without a check state. The pinned AccessKit AT-SPI
adapter does not export the folder expansion state from the node, so
ArcForge also supplies a state description and a named disclosure button.
The [AT-SPI report](atspi-report.json) records the exposed states. The
[Wayland protocol excerpt](protocol-excerpt.txt) records the click
delivery. The archive was byte-identical after replay.

## Reproduce

The application was built from `b510fb0da8a71594875775d7144ac94652a3cb77`
with pinned Rust 1.100.1 and
`cargo build --locked --target aarch64-unknown-linux-gnu -p arcforge`.
The isolated [Linux build run](https://github.com/stokaro/arcforge/actions/runs/47071916397)
also verified the row identity at a width that wraps the navigation
caption and the duplicate staged-folder regression in List and Flat List.

Ubuntu 24.04 ARM64 ran GNOME Shell 46.0 and Mutter 46.2 in a nested Wayland
session with software Mesa, a 1440 × 900 logical output at 1×, and a
1600 × 1000 Xvfb outer display at 96 DPI. The original, full-output PNGs
include window chrome. ArcForge used a 1280 × 780 client area with Light
appearance, Outline, and both panes open. The nested decoration had a
blank caption even though the client sent the archive title.

1. Generate the original fixture with
   `python3 scripts/generate_ui_fixture.py accessibility-demo.zip`.
2. Enable screen reader support in GNOME and open the fixture using fresh
   portable settings in the Wayland session. The replay used the AT-SPI
   bus with its screen reader status enabled, and launched ArcForge with
   `DISPLAY` unset.
3. Use an AT-SPI client to locate **Archive contents** and inspect
   README.txt. Invoke the row's Click action, then the **Expand Documents**
   and **Collapse Documents** buttons. Check each resulting tree state
   and the unchanged Inspector selection.
4. Click the Data name in the real window. Check that the selected row
   changes in the independent AT-SPI client and the Inspector.

## KDE Plasma Wayland

The same Linux binary and fixture passed all four actions on Debian 13
ARM64, Plasma 6.3.6, KWin Wayland 6.3.6, and AT-SPI 2.56.2. The
1280 × 800 client used Breeze light at 1× in a 1440 × 900 KWin output
nested in Weston 14.0.2 with a 1600 × 1000 Xvfb outer display at 96 DPI.
The [AT-SPI report](plasma-wayland/atspi-report.json) records the same
selection and disclosure behavior. Debian names the button role
“button” where Ubuntu prints “push button”. The numeric AT-SPI role is
the same.

- [Documents expanded with README.txt still selected](plasma-wayland/03-expanded.png)
- [Data selected by a native Wayland pointer click](plasma-wayland/05-pointer-selection.png)
- [Wayland protocol excerpt](plasma-wayland/protocol-excerpt.txt)

The replays cover GNOME and KDE Plasma Wayland at 1×. Orca speech,
VoiceOver, Narrator, and other display scales remain unverified. macOS
workspace checks passed for this source. Windows and macOS have no new
capture for this Linux-specific accessibility mapping.

## Keyboard disclosure in active and inactive windows

[The native replay](https://github.com/stokaro/arcforge/actions/runs/49412897102) used the [Linux x64 bundle from main](https://github.com/stokaro/arcforge/actions/runs/49383728138) at [194b69f10](https://github.com/stokaro/arcforge/commit/194b69f10fe0f8dc6b2cb1d9c12881199aa0eb49). It checked the bundle checksum and source revision before running [`check_wayland_inactive_outline.py`](../../scripts/check_wayland_inactive_outline.py) in a disposable desktop profile. The 1600 × 1000 captures are original outer desktop frames at 1× with window controls. GNOME Shell 46.0 ran on Ubuntu 24.04.5. Plasma 6.6.7 ran on Ubuntu 26.04.1. Light and dark refer to ArcForge's client appearance. Plasma retains its own light title bar in these sessions.

| Desktop and appearance | Active, collapsed | Active, expanded | Inactive, expanded |
| --- | --- | --- | --- |
| GNOME, light | [Frame](inactive-outline/gnome/light/01-active-collapsed.png) | [Frame](inactive-outline/gnome/light/02-active-expanded.png) | [Frame](inactive-outline/gnome/light/03-inactive-expanded.png) |
| GNOME, dark | [Frame](inactive-outline/gnome/dark/01-active-collapsed.png) | [Frame](inactive-outline/gnome/dark/02-active-expanded.png) | [Frame](inactive-outline/gnome/dark/03-inactive-expanded.png) |
| Plasma, light | [Frame](inactive-outline/plasma/light/01-active-collapsed.png) | [Frame](inactive-outline/plasma/light/02-active-expanded.png) | [Frame](inactive-outline/plasma/light/03-inactive-expanded.png) |
| Plasma, dark | [Frame](inactive-outline/plasma/dark/01-active-collapsed.png) | [Frame](inactive-outline/plasma/dark/02-active-expanded.png) | [Frame](inactive-outline/plasma/dark/03-inactive-expanded.png) |

Select **Documents** in `Disclosure.zip` and press **Right**. Switch to another window and verify that **Documents** is still selected, its disclosure is open, and **Guide.txt** is visible. The selected fill remained blue and distinct from the unselected row while the archive window was inactive. When focus returned, **Left** collapsed the folder and kept its selection. The Wayland event log, AT-SPI checks, and sampled fill colors established the transitions. The fixture ZIP was byte-identical after replay.

[A second run](https://github.com/stokaro/arcforge/actions/runs/49414394744) on the same package confirmed that **Documents** was the only selected row at every step. The table keeps the original frames from the first run.

- GNOME [exact-selection report](inactive-outline/gnome/replay.json), [original frames](https://github.com/stokaro/arcforge/actions/runs/49412897102/artifacts/16820215040), and [second-run artifact](https://github.com/stokaro/arcforge/actions/runs/49414394744/artifacts/16818404293).
- Plasma [exact-selection report](inactive-outline/plasma/replay.json), [original frames](https://github.com/stokaro/arcforge/actions/runs/49412897102/artifacts/16816979309), and [second-run artifact](https://github.com/stokaro/arcforge/actions/runs/49414394744/artifacts/16819611211).
