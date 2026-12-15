# Move and copy entries inside an archive

The replay for [#690](https://github.com/stokaro/arcforge/issues/690) creates an empty folder in the Outline, drags a file into a different folder, and holds Ctrl during a second drag to keep both copies. The native Save ZIP As dialog writes a separate archive. An independent ZIP reader checks the full member list, directory records, CRCs, and payload bytes. The source ZIP keeps its original bytes.

| Action | Result | Windows x64 | Windows ARM64 | GNOME Wayland |
| --- | --- | --- | --- | --- |
| New Folder | Adds `Documents/Review/` | [Frame](windows-x64/01-new-folder.png) | [Frame](windows-arm64/01-new-folder.png) | [Frame](gnome/01-new-folder.png) |
| Drag to Documents | Moves `Move me.txt` to `Documents/Move me.txt` | [Frame](windows-x64/02-drag-move.png) | [Frame](windows-arm64/02-drag-move.png) | [Frame](gnome/02-drag-move.png) |
| Ctrl-drag to Media | Adds `Media/Copy me.txt` and keeps `Copy me.txt` | [Frame](windows-x64/03-control-drag-copy.png) | [Frame](windows-arm64/03-control-drag-copy.png) | [Frame](gnome/03-control-drag-copy.png) |
| Save ZIP As | Opens the verified archive with all six records | [Frame](windows-x64/05-saved-copy.png) | [Frame](windows-arm64/05-saved-copy.png) | [Frame](gnome/05-saved-copy.png) |

The [packaged baseline replay](https://github.com/stokaro/arcforge/actions/runs/49440604575) used observer revision `fe28732d924bf268d1eacbf92c0e62eaee832730` and verified main packages from source `194b69f10fe0f8dc6b2cb1d9c12881199aa0eb49`. Windows Server 2025 x64 build `26100.33828` and the Windows 11 ARM64 runner build `26200.9974` used 96 DPI. Both 932 × 711 window captures include the system title bar and menu. GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04.5 used 1×. Its original 1600 × 1000 frames show the entire composited desktop. All captures use the light appearance.

[Windows x64 report](windows-x64/replay.json) · [Windows ARM64 report](windows-arm64/replay.json) · [GNOME report](gnome/replay.json)

The packaged Plasma run highlighted Documents but left the source row in place when the compositor delivered the release and the pointer's exit in the same frame. The independent Rust regression reproduces that sequence. [#850](https://github.com/stokaro/arcforge/issues/850) tracks the fix and the native repeat.

## Reproduce

With the required native desktop packages installed, use a verified Linux x64 build and a fresh output directory. Set `source_commit` to the build's commit.

```sh
bash scripts/run_linux_desktop_replay.sh gnome "$app" "$output" "$source_commit" \
  check_wayland_internal_archive_edits.py
```

Use `plasma` in place of `gnome` for KDE. On a disposable hosted Windows runner, stage the verified package in `target/$env:TARGET/debug` and run the native driver.

```powershell
./scripts/prepare_windows_capture_driver.ps1 -Target $env:TARGET
./scripts/run_windows_native_desktop.ps1 -Check InternalArchiveEdits -Output "$env:RUNNER_TEMP/arcforge-internal-edits"
```
