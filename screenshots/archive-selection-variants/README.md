# Archive selection across native desktops

The selection row of [#690](https://github.com/stokaro/arcforge/issues/690) passed on Windows Server 2025 x64, Windows 11 ARM64, GNOME Shell Wayland, and KDE Plasma Wayland. Win32 input used `SendInput`, and Wayland input was forwarded by the nested compositor. UI Automation on Windows and AT-SPI on Linux reported the exact selected entries during the replay. The input archives stayed byte-for-byte unchanged.

| Action | Selected entries | Windows x64 | Windows ARM64 | GNOME Shell | KDE Plasma |
| --- | --- | --- | --- | --- | --- |
| Click Entry 01 | 01 | [Frame](windows-x64/01-single.png) | [Frame](windows-arm64/01-single.png) | [Frame](gnome/01-single.png) | [Frame](plasma/01-single.png) |
| Shift-click Entry 04 | 01–04 | [Frame](windows-x64/02-shift-range.png) | [Frame](windows-arm64/02-shift-range.png) | [Frame](gnome/02-shift-range.png) | [Frame](plasma/02-shift-range.png) |
| Ctrl-click Entry 06 | 01–04, 06 | [Frame](windows-x64/03-ctrl-add.png) | [Frame](windows-arm64/03-ctrl-add.png) | [Frame](gnome/03-ctrl-add.png) | [Frame](plasma/03-ctrl-add.png) |
| Ctrl-click Entry 06 again | 01–04 | [Frame](windows-x64/04-ctrl-remove.png) | [Frame](windows-arm64/04-ctrl-remove.png) | [Frame](gnome/04-ctrl-remove.png) | [Frame](plasma/04-ctrl-remove.png) |
| Activate the second native window | 01–04 | [Frame](windows-x64/05-inactive-selection.png) | [Frame](windows-arm64/05-inactive-selection.png) | [Frame](gnome/05-inactive-selection.png) | [Frame](plasma/05-inactive-selection.png) |
| Refocus the archive and press Ctrl+A | 01–08 | [Frame](windows-x64/06-select-all.png) | [Frame](windows-arm64/06-select-all.png) | [Frame](gnome/06-select-all.png) | [Frame](plasma/06-select-all.png) |
| Click blank space below the rows | None | [Frame](windows-x64/07-blank-space-deselect.png) | [Frame](windows-arm64/07-blank-space-deselect.png) | [Frame](gnome/07-blank-space-deselect.png) | [Frame](plasma/07-blank-space-deselect.png) |

When the archive lost keyboard focus, the four rows remained selected. In the light appearance, the selected row measured `#1870e8` and the unselected row measured `#ffffff` in both focus states on all four targets. Clicking blank space cleared the selection and returned the Inspector to **Archive info**.

The jobs used verified packages built at `26a33795137776149ac0746187a6e46e65616aaa` by [main CI 49239427561](https://github.com/stokaro/arcforge/actions/runs/49239427561). The [Windows and GNOME jobs](https://github.com/stokaro/arcforge/actions/runs/49397728866) used observer revision `d0721b253216f4142310e7faf31cab638815d300`. The [Plasma evidence](https://github.com/stokaro/arcforge/actions/runs/49397203886) came from observer revision `2c6d4d763fe1af473cef6e844e69a0255256c89d`, with the same product build and gestures. Reports retain the exact executable and fixture digests, selected names, focus states, and sampled colors. [Windows x64 report](windows-x64/replay.json) · [Windows ARM64 report](windows-arm64/replay.json) · [GNOME report](gnome/replay.json) · [Plasma report](plasma/replay.json) · [Plasma confirmation with stricter capture checks](plasma/confirmation.json)

Windows Server build `26100.33828` and Windows 11 ARM64 build `26200.9974` used 96 DPI, with native window frames captured from an isolated 1024 × 768 desktop. GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04.5, and Plasma and KWin 6.6.7 on Ubuntu 26.04.1, used 1×. Their 1600 × 1000 desktop captures include the composited window borders. Each driver creates the ZIP fixture with eight small text entries.

Use the verified Linux x64 package and a fresh output directory in a disposable desktop environment. The driver expects the native packages installed by the hosted replay.

```sh
bash scripts/run_linux_desktop_replay.sh gnome "$app" "$output" \
  26a33795137776149ac0746187a6e46e65616aaa check_linux_archive_selection.py
```

Run the same command with `plasma` and a fresh output directory for KDE. On a disposable hosted Windows runner, stage the verified package in `target/$env:TARGET/debug`, prepare the capture driver, and run the isolated desktop replay.

```powershell
./scripts/prepare_windows_capture_driver.ps1 -Target $env:TARGET
./scripts/run_windows_native_desktop.ps1 -Check ArchiveSelection -Output "$env:RUNNER_TEMP/arcforge-selection"
```

This completes the archive selection row. The remaining rows are tracked in [#690](https://github.com/stokaro/arcforge/issues/690).
