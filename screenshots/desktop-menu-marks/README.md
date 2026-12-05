# State marks in the View menu

The View menu distinguishes settings, view modes, and commands. An enabled
pane shows a check mark. The selected view has the platform's selection mark.
Toggling Files removes its mark when the pane closes, and the Inspector stays on.

Open the synthetic `FilesDemo.zip` with Files and Inspector visible. The
fixture stores `Guide.txt` with `ArcForge guide.\n` and `Notes.txt` with
`ArcForge notes.\n`. The replays verified that the ZIP stayed byte-identical.
They built source `fc6e06a00d4ef6811dcb800c4c33cedcd297d9ff` with the
pinned toolchain and `cargo build --locked --target "$TARGET" -p arcforge`.
The original captures use 100% app zoom.

## macOS 26 ARM64

On macOS 26.7.2 (25G332), Quartz clicked View in the real menu bar. Accessibility
reported marks on **as Outline**, **Hide Sidebar**, and **Hide Inspector**.
Clicking **Hide Sidebar** closed Files. Reopening View exposed **Show Sidebar**
with no mark, and the Inspector remained visible. The 1600 × 660 px desktop
region at 1× includes the system menu bar and the top of the 900 × 660 pt
ArcForge window. It shows the native toolbar, column headings, both archive rows,
and the Inspector's Archive Info. The bottom of the window lies outside the
capture region.
[Both panes](macos-26-arm64/01-view-checked.png) ·
[Files off](macos-26-arm64/02-view-files-off.png) ·
[Replay result](macos-26-arm64/replay.json) ·
[Hosted replay](https://github.com/stokaro/arcforge/actions/runs/47549401290/job/145765369652)

## Windows Server 2025 x64

On Windows Server build 26100 at 96 DPI, the replay clicked the caption's
**View** heading at the screen position reported by UI Automation. The
Win32 menu used a dot for **Outline** and check marks for **Files pane** and
**Info and preview**. A click on **Files pane** removed the pane from UI
Automation, and the reopened menu shows its former mark position empty.
The two original 252 × 376 px PNGs show the native popup only.
[Both panes](windows-server-2025-x64/01-view-checked.png) ·
[Files off](windows-server-2025-x64/02-view-files-off.png) ·
[Replay result](windows-server-2025-x64/replay.json) ·
[Hosted replay](https://github.com/stokaro/arcforge/actions/runs/47549401290/job/145765370014)

## GNOME Wayland ARM64

On Ubuntu 24.04.5, GNOME Shell 46.0 and Mutter 46.2, XTEST sent **Down** and
**Alt+V** to the nested Wayland session. AT-SPI reported checkable pane items,
the selected radio choice, and the ordinary preview command. Outline's name
included `Ctrl+2`. Activating Files through AT-SPI hid it, cleared its mark,
and then restored the pane and the same selected row. The Inspector stayed on
and the archive bytes stayed unchanged in both appearances.

The original 1600 × 1000 px desktop captures at 1× include the 1180 × 690 pt
client and the Adwaita frame. The leading marks and trailing shortcuts are
readable in both appearances. The archive row retains its selection color,
and the Inspector shows the text preview above properties and collapsed
metadata. The popup overlaps the start of the selected row while it is open.
[Light](gnome-wayland-arm64/light/01-view-checked.png) ·
[Light with Files off](gnome-wayland-arm64/light/02-view-files-off.png) ·
[Dark](gnome-wayland-arm64/dark/01-view-checked.png) ·
[Dark with Files off](gnome-wayland-arm64/dark/02-view-files-off.png) ·
[Hosted replay](https://github.com/stokaro/arcforge/actions/runs/47550078825/job/145767514494)

## KDE Plasma Wayland x64

The same AT-SPI checks passed on Ubuntu 26.04.1 with Plasma and KWin 6.6.7.
KWin supplied the window controls. The 1600 × 1000 px originals show the
1180 × 690 pt client at 1× with the Breeze Light desktop outside it. Both
ArcForge appearances show aligned marks and shortcuts and the exposed
Inspector. The light captures show the menu before and after Files closes.
The dark Files-off frame caught the popup fade-in and was omitted. The dark
replay still verified both checkbox states, restored Files, retained the
selected row, and checked the archive bytes.
[Light](plasma-wayland-x64/light/01-view-checked.png) ·
[Light with Files off](plasma-wayland-x64/light/02-view-files-off.png) ·
[Dark](plasma-wayland-x64/dark/01-view-checked.png) ·
[Dark replay result](plasma-wayland-x64/dark/replay.json) ·
[Hosted replay](https://github.com/stokaro/arcforge/actions/runs/47550078816/job/145767514458)
