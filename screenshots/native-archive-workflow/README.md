# Open, preview, and save an archive on the desktop

This replay checks one archive from empty startup through the system file
picker, keyboard selection, detached Preview, and Save As. The original
ZIP stays byte-identical through cancellation and publication of a copy.
[Acceptance issue #477](https://github.com/stokaro/arcforge/issues/477)

## GNOME Shell Wayland

Ubuntu 24.04.5 ARM64 ran GNOME Shell 46.0 and Mutter 46.2 in an isolated
nested Wayland session. ArcForge used a 1040 × 700 light workspace at 1×.
The unaltered 1600 × 1000 desktop PNGs include the GNOME panel and window
decorations. The empty margins on the right and bottom belong to the outer
Xvfb display.

The workflow built the application and its GTK chooser helper from the
clean main revision `42f96c50aa36a2798607625b08d8dc274684c001` with
`cargo build --locked --target aarch64-unknown-linux-gnu -p arcforge -p arcforge-alert-gtk`.
The [pinned driver](https://github.com/stokaro/arcforge/blob/472140b68d2a77b448959aaf24da547b410090e1/scripts/check_wayland_open_preview_save.py)
created `Desktop smoke.zip` with two stored text entries, `Guide.txt` and
`Notes.txt`. It drove the application using XTEST input through the
compositor and observed focus from Wayland and selection from AT-SPI.
[Passing workflow and original trace](https://github.com/stokaro/arcforge/actions/runs/47387800285/artifacts/15868772620)
· [Replay result](gnome-wayland-arm64/replay.json) · [Desktop versions](gnome-wayland-arm64/versions.txt)

| Action | Observed result |
| --- | --- |
| Press Alt+F and click Open archive | [File menu](gnome-wayland-arm64/01-file-menu.png) opens the [GTK file chooser](gnome-wayland-arm64/02-system-open.png). |
| Choose the ZIP, press Down, then Space | [Detached Preview](gnome-wayland-arm64/03-detached-preview.png) receives focus. Ctrl+A and Ctrl+C put all 36 expected bytes of Guide.txt on the clipboard. |
| Press Escape | [The same workspace](gnome-wayland-arm64/04-workspace-focus.png) regains keyboard focus with Guide.txt still selected. |
| Press Down, Delete, and Ctrl+Shift+S | Notes.txt is staged for removal and the [GTK Save As chooser](gnome-wayland-arm64/05-system-save-as.png) opens. |
| Cancel with Escape | [The workspace regains focus](gnome-wayland-arm64/06-save-cancel-preserves-stage.png) with the deletion still pending. The source bytes are unchanged and no destination exists. |
| Reopen Save As and confirm | [The edited copy](gnome-wayland-arm64/07-saved-copy.png) opens in the same workspace. Python's ZIP reader verifies the single remaining entry, its CRC, and its payload. The original archive is unchanged and no save temporary file remains. |

## KDE Plasma Wayland

Debian 13.8 ARM64 ran Plasma and KWin 6.3.6 at 1× in a disposable session
with a 1440 × 900 Wayland output hosted in Weston 14.0.2 with Pixman. The
1040 × 700 light ArcForge client and both Breeze dialogs are visible in
the original 1600 × 1000 composed desktop captures at 96 DPI.

The [native ARM64 build](https://github.com/stokaro/arcforge/actions/runs/47391478334/artifacts/15871395513)
compiled the same clean main revision with the GNOME build command above
and stripped debug information after compilation. The driver used the
same ZIP fixture and assertions in the [nested Plasma
session](../linux-file-chooser/README.md#kde-portal-on-debian-13-arm64).
It detected the KDE portal through AT-SPI and entered the fixture path in
the chooser's Name field with Alt+N. The original source ZIP matched its
starting bytes after both Save As branches.
[Build identity](plasma-wayland-arm64/BUILD-INFO.json) ·
[Replay result](plasma-wayland-arm64/replay.json) ·
[Desktop versions](plasma-wayland-arm64/versions.txt)

| Action | Observed result |
| --- | --- |
| Activate Open archive | [File menu](plasma-wayland-arm64/01-file-menu.png) opens the [Breeze file chooser](plasma-wayland-arm64/02-system-open.png). |
| Open the ZIP, select Guide.txt, and press Space | [Detached Preview](plasma-wayland-arm64/03-detached-preview.png) receives focus and Ctrl+A and Ctrl+C copy all 36 expected bytes. |
| Dismiss Preview by pressing Escape | [Keyboard focus and the selected row](plasma-wayland-arm64/04-workspace-focus.png) return to the same workspace. |
| Stage the deletion of Notes.txt and invoke Save As | The [Breeze Save As chooser](plasma-wayland-arm64/05-system-save-as.png) opens. |
| Press Escape | [The workspace retains the staged deletion](plasma-wayland-arm64/06-save-cancel-preserves-stage.png) with no destination file. |
| Retry Save As and confirm | [The edited copy](plasma-wayland-arm64/07-saved-copy.png) opens. Its only entry is Guide.txt with valid CRC and matching data. No save temporary file remains. |

## macOS

The replay used the clean ARM64 desktop package from commit
`a10990ea9b62ae177577384954d663757404aa16` on macOS 26.7.2 (25G332),
in light mode at 1×. The File menu capture shows the 1600 × 1200
desktop. The remaining captures show the 1280 × 800 window.
The [pinned driver](https://github.com/stokaro/arcforge/blob/b8841e0765b111cb4c817377de337e6cc889596d/scripts/check_macos_native_archive_workflow.swift)
used Accessibility for the AppKit menus and Quartz keyboard input for
the picker, the archive workspace, and Preview.
[Original artifact](https://github.com/stokaro/arcforge/actions/runs/47396031599/artifacts/15871778916)
· [Build identity](macos-arm64/build-info.json)
· [Replay result](macos-arm64/replay.json)
· [Display](macos-arm64/display.json)

| Action | Observed result |
| --- | --- |
| Choose Open in the [File menu](macos-arm64/01-file-menu.png) | The workspace owns the [AppKit file picker](macos-arm64/02-system-open.png). |
| Open the fixture, press Down, then Space | [Detached Preview](macos-arm64/03-detached-preview.png) opens. Command+A and Command+C copy all 36 expected bytes of Guide.txt. |
| Press Escape | [Keyboard focus and the selected row](macos-arm64/04-workspace-focus.png) return to the same workspace. |
| Stage deletion of Notes.txt and invoke Save As | The owned [AppKit Save As sheet](macos-arm64/05-system-save-as.png) opens. |
| Cancel and retry Save As | [Cancel preserves the staged edit](macos-arm64/06-save-cancel-preserves-stage.png). Confirming on retry opens the [verified copy](macos-arm64/07-saved-copy.png). |

## Windows

The replay used the clean ARM64 and x64 packages from the same commit
as macOS on Windows 11 ARM64 (build 26200) and Windows Server 2025 x64
(build 26100). Both ran in a light interactive desktop at 96 DPI with
a 920 × 610 client. The 922 × 611 workspace captures are composed
window frames. The owned system file dialogs measure 611 × 473 and
the detached Preview window measures 782 × 572. The desktop driver
activated the File menu with Alt+F, used Win32 pointer and keyboard
input, and checked the system dialogs and Preview through UI Automation.
[Pinned driver](https://github.com/stokaro/arcforge/blob/da03ec5b9aea6da4b7e27d5d00cc494cc1239c57/scripts/check_windows_native_archive_workflow.ps1)
· [Desktop setup](https://github.com/stokaro/arcforge/blob/da03ec5b9aea6da4b7e27d5d00cc494cc1239c57/scripts/probe_windows_native_archive_workflow_desktop.ps1)
· [Source package run](https://github.com/stokaro/arcforge/actions/runs/47391932243)

[ARM64 original artifact](https://github.com/stokaro/arcforge/actions/runs/47394522768/artifacts/15869694312)
· [ARM64 replay](windows-arm64/replay.json)
· [x64 original artifact](https://github.com/stokaro/arcforge/actions/runs/47394522768/artifacts/15872512478)
· [x64 replay](windows-x64/replay.json)

| Verified state | Windows 11 ARM64 | Windows Server 2025 x64 |
| --- | --- | --- |
| File menu | [File menu](windows-arm64/01-file-menu.png) | [File menu](windows-x64/01-file-menu.png) |
| Owned file chooser | [Open](windows-arm64/02-system-open.png) | [Open](windows-x64/02-system-open.png) |
| Detached Preview, with all 36 bytes copied | [Preview](windows-arm64/03-detached-preview.png) | [Preview](windows-x64/03-detached-preview.png) |
| Focus and selection after Escape | [Workspace](windows-arm64/04-workspace-focus.png) | [Workspace](windows-x64/04-workspace-focus.png) |
| Save As with the staged deletion | [Save As](windows-arm64/05-system-save-as.png) | [Save As](windows-x64/05-system-save-as.png) |
| Staged deletion retained after cancellation | [Canceled save](windows-arm64/06-save-cancel-preserves-stage.png) | [Canceled save](windows-x64/06-save-cancel-preserves-stage.png) |
| Reopened copy with verified contents | [Saved copy](windows-arm64/07-saved-copy.png) | [Saved copy](windows-x64/07-saved-copy.png) |

An independent ZIP reader verified Guide.txt and its CRC in each
saved copy. Each replay confirmed the source ZIP was byte-identical
and no save temporary file remained. Windows x64 coverage refers to
the Server desktop image used for this run.
