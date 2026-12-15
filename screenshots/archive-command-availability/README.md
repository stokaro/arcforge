# Commands for read-only and mixed-method ZIP archives

The replay opens the repository's three-volume Info-ZIP sample from
`Field.z01` and an independently generated ZIP with one Stored member
and one empty entry declaring ZIP method 1. It checks the visible toolbar
and the open File and Edit menus after selecting a file. The selected file is `log-01.txt` in the split archive and
`Unsupported member.txt` in the mixed archive.

| Case | Observed behavior |
| --- | --- |
| Split ZIP | Info explains the read-only restriction. Add Files, Rename, and Delete are disabled even with a file selected. Extract and Test Archive remain available. |
| Mixed-method ZIP | The selected Shrink entry explains the unsupported method in the Inspector. The adjacent Stored member opens and shows its verified text. Archive-level Add Files, Extract, and Test Archive remain available. |
| Staged change to the mixed ZIP | Renaming the Stored member enables Save and Save As. Undo restores the original filename and disables Save. Neither the staged change nor Undo writes to the source files. |

Both replays also verify that the split volumes and mixed ZIP remain
byte-identical. They exercise command availability and a preview refusal.
They do not attempt to decode the unsupported entry or extract the entire
mixed archive.

## Original captures

| Scene | Windows x64 | Windows ARM64 | GNOME | Plasma |
| --- | --- | --- | --- | --- |
| Split ZIP toolbar | [PNG](windows-x64/split-01-toolbar.png) | [PNG](windows-arm64/split-01-toolbar.png) | [PNG](gnome/split-01-toolbar.png) | [PNG](plasma/split-01-toolbar.png) |
| File menu | [PNG](windows-x64/split-02-file-menu.png) | [PNG](windows-arm64/split-02-file-menu.png) | [PNG](gnome/split-02-file-menu.png) | [PNG](plasma/split-02-file-menu.png) |
| Edit menu | [PNG](windows-x64/split-03-edit-menu.png) | [PNG](windows-arm64/split-03-edit-menu.png) | [PNG](gnome/split-03-edit-menu.png) | [PNG](plasma/split-03-edit-menu.png) |
| Read-only reason | [PNG](windows-x64/split-04-read-only-reason.png) | [PNG](windows-arm64/split-04-read-only-reason.png) | [PNG](gnome/split-04-read-only-reason.png) | [PNG](plasma/split-04-read-only-reason.png) |
| Unsupported method | [PNG](windows-x64/mixed-04-refusal.png) | [PNG](windows-arm64/mixed-04-refusal.png) | [PNG](gnome/mixed-04-refusal.png) | [PNG](plasma/mixed-04-refusal.png) |
| Save enabled after Rename | [PNG](windows-x64/mixed-06-staged.png) | [PNG](windows-arm64/mixed-06-staged.png) | [PNG](gnome/mixed-06-staged.png) | [PNG](plasma/mixed-06-staged.png) |

Windows Server 2025 x64 build 26100.33828 and Windows 11 ARM64 runner build
26200.9974 used the checksum-verified portable bundle from main
[`194b69f10`](https://github.com/stokaro/arcforge/tree/194b69f10fe0f8dc6b2cb1d9c12881199aa0eb49).
The original window captures include native chrome at 96 DPI, light
appearance, and 932 × 711 pixels on a 1024 × 768 desktop.
[Windows run](https://github.com/stokaro/arcforge/actions/runs/49427347763) ·
[x64 report](windows-x64/replay.json) · [ARM64 report](windows-arm64/replay.json)

GNOME Shell 46.0 on Ubuntu 24.04.5 used the x64 debug application from
[`5c7a8e575`](https://github.com/stokaro/arcforge/tree/5c7a8e5753460977b3b495001430ab772e86b603).
The original 1600 × 1000 nested Wayland desktop captures include the window
frame, with light appearance and 1× scaling. The replay clicked Edit →
Rename and typed into the field without clicking it first.
[GNOME run](https://github.com/stokaro/arcforge/actions/runs/49426774204/job/152141079280) ·
[GNOME report](gnome/replay.json)

KDE Plasma 6.6.7 on Ubuntu 26.04.1 used the x64 debug application from
[`52e680fd6`](https://github.com/stokaro/arcforge/tree/52e680fd6c90c4e7ef51eed9aee6090730a98034).
It passed the same keyboard focus and content checks in light appearance
at 1×. The unaltered 1600 × 1000 captures include the window frame on
the 1440 × 900 nested desktop.
[Plasma run](https://github.com/stokaro/arcforge/actions/runs/49427520162/job/152143687562) ·
[Plasma report](plasma/replay.json)

The packaged main application opened the Rename field without giving it
keyboard focus on GNOME and Plasma. The opening click was outside the new
field, so egui removed its initial focus. The correction restores focus
after that click has been handled. [Baseline run](https://github.com/stokaro/arcforge/actions/runs/49425876866) ·
[Correction](https://github.com/stokaro/arcforge/commit/6d3faad9222615199844259d78ca8bf4b3612daa)

## Reproduce

The [fixture generator](../../scripts/generate_archive_availability_fixture.py)
uses committed public split-ZIP bytes and Python's ZIP writer. Launch the
[Wayland observer](../../scripts/check_wayland_archive_availability.py) in a
disposable GNOME or Plasma desktop with the unpacked app. Pass the exact
product commit used to build the executable.

```sh
bash scripts/run_linux_desktop_replay.sh gnome "$ARCFORGE_APP" \
    "$NEW_OUTPUT" "$PRODUCT_COMMIT" check_wayland_archive_availability.py
```

On a disposable Windows desktop, place the unpacked bundle at
`target/$env:TARGET/debug`, then use the isolated Win32 launcher.

```powershell
./scripts/run_windows_native_desktop.ps1 -Check ArchiveAvailability -Output $newOutput
```
