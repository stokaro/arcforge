# Rename the open archive on Wayland

A clean package built from `2c57d9c6ebb686ae73f7a8b612accb85abf8bd34`
opened the system Save chooser through **File → Rename Archive** in each replay.
The initial filename matched the current ZIP. Escape returned keyboard focus
to the existing archive surface and left the original path in place. Entering
`Renamed Archive.zip` and confirming updated the title of that same surface.
The ZIP's bytes and its `KeepMarker.txt` row survived the rename.

The fixture was a fresh synthetic `Rename Source.zip` with a single text
entry. Each replay used an isolated portable profile and a vacant destination.
These are original composed desktop frames including the system chooser or
the workspace's window decorations. The 1180 × 680 logical-point workspace
was used at both display scales. On GNOME the GTK portal chooser stayed light
in both application appearances. Plasma's KDE portal chooser followed the
desktop appearance.

| Desktop | Capture scale and canvas | Light | Dark | Replay |
| --- | --- | --- | --- | --- |
| GNOME Shell 46.0, Ubuntu 24.04.5 ARM64 | 200%, 3000 × 1940 px | [Chooser](gnome/light/01-rename-picker.png) · [Renamed archive](gnome/light/04-renamed-archive.png) · [Report](gnome/light/replay.json) | [Chooser](gnome/dark/01-rename-picker.png) · [Renamed archive](gnome/dark/04-renamed-archive.png) · [Report](gnome/dark/replay.json) | [Run](https://github.com/stokaro/arcforge/actions/runs/47945596562) · [Scenario](https://github.com/stokaro/arcforge/blob/83e7637f49c273076818f4c4de9e3d3b82398456/scripts/probe_wayland_archive_rename.py) |
| Plasma 6.6.7, Ubuntu 26.04.1 x64 | 100%, 1600 × 1000 px | [Chooser](plasma/light/01-rename-picker.png) · [Renamed archive](plasma/light/04-renamed-archive.png) · [Report](plasma/light/replay.json) | [Chooser](plasma/dark/01-rename-picker.png) · [Renamed archive](plasma/dark/04-renamed-archive.png) · [Report](plasma/dark/replay.json) | [Run](https://github.com/stokaro/arcforge/actions/runs/47946819558) · [Scenario](https://github.com/stokaro/arcforge/blob/65aa63e0421f32e8f411c68863f50f6a89f40cc3/scripts/probe_wayland_archive_rename.py) |

Windows x64 and ARM64 opened the foreground native chooser and returned focus
to the original workspace on Escape. The replay confirmed that cancellation
retained the original ZIP and left the target vacant. The second opening
reached the chooser, where Windows reported the focused file-name editor as a
pane with no UI Automation ValuePattern. A successful rename through that
editor still needs verification on Windows. [Windows replay](https://github.com/stokaro/arcforge/actions/runs/47947880550)
