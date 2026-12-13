# Files between ArcForge, file managers and a second window

Captures of the native replays for #55: Paste of files copied in Finder, File
Explorer or Files (Nautilus) stages the same review as Add Files…; Copy of
archive rows lets the file manager paste them as files; a cut between
two ArcForge windows removes the source rows only after the target saved; an
archive that cannot be changed refuses the paste; under Wayland a drop from
Files goes through the same review. Every frame is from the running
application with real keyboard and pointer input. None is composited.

The replays are `scripts/check_macos_file_transfer.swift`,
`scripts/check_windows_file_transfer.ps1` and
`scripts/check_linux_file_transfer.py`. Each makes its own fixtures in a new
folder: `Target.zip` with `target.txt`, `Out.zip` with `Docs/guide.txt` and
`Docs/Images/logo.png`, `Move.zip` with `notes.txt`, `Locked.tar` with
`kept.txt`, and `Outside.txt` next to them for the file manager. The Linux
replay gives the ZIP members the time 2026-01-15 10:30:00; every other
member and file carries the time of the run.

## macOS, Apple silicon

macOS 15.8.3 (24H241) on a GitHub-hosted arm64 runner, display
set to 1600 × 1200 at scale 1, light appearance. CI run
[49076833535](https://github.com/stokaro/arcforge/actions/runs/49076833535)
at `7bfb4500` packaged the free edition (`VARIANT: free`), so Command-X of
rows does nothing there; the step copies between the windows instead and
checks that the source stays as it was. Input is Quartz keyboard events and
Accessibility actions, and the frames are the whole screen from
`screencapture`, with the menu bar and Dock.

| Scene | Result |
| --- | --- |
| [01 · Finder → ArcForge](macos-15-arm64/01-finder-to-arcforge-review.png) | Finder put `Outside.txt` on the pasteboard; Command-V in `Target.zip` shows the AppKit review of Add and Replace: 1 added. Stage Changes and the save wrote it. |
| [02 · ArcForge → Finder](macos-15-arm64/02-arcforge-to-finder.png) | Command-C on `Docs`, then Command-V in a Finder window: Finder pasted `Docs` with its two files from ArcForge's session folder. |
| [03 · Copy between windows](macos-15-arm64/03-copy-between-windows-review.png) | Command-X in `Move.zip` left the pasteboard empty and staged nothing. Command-C, then Command-V in `Target.zip`, shows the same review with `notes.txt`. Escape in an earlier review staged nothing. |
| [04 · The source after the copy](macos-15-arm64/04-cut-leaves-source.png) | After `Target.zip` saved, `Move.zip` still holds `notes.txt`, has no staged change, and is byte-identical. |
| [05 · A TAR refuses](macos-15-arm64/05-tar-refuses-paste.png) | Command-V in `Locked.tar` opens no review and stages nothing; the file is byte-identical. |
| [06 · Quit with a minimized window](macos-15-arm64/06-quit-asks-minimized.png) | `Pending.zip` has a staged paste and is minimized. A quit sent from outside, as the Dock and logout send it, brings the window forward and asks to save. Don't Save quit ArcForge, left the archive unchanged and removed its session folder. |

With the full edition the cut step moves `notes.txt` and removes it from the
source only after the target's save. The macOS VM run of an earlier package
and the Windows and Linux frames below show that path.

## Windows x64

Windows Server 2025 Datacenter 24H2 (build 26100.33828) on a GitHub-hosted
runner (image `win25-vs2026` 20261207.335.1), a 1024 × 768
desktop at 1×, light theme. The same CI run built `arcforge.exe` (the full
edition) from `7bfb4500`. Input is `SendInput` keyboard events. The ArcForge
frames are the window with its title bar (993 × 641); the File Explorer frame
is its window (786 × 593). The replay removed one session that an earlier
check of the job had left, before it started.

| Scene | Result |
| --- | --- |
| [01 · File Explorer → ArcForge](windows-server-2025-x64/01-explorer-to-arcforge-review.png) | File Explorer copied `Outside.txt`; Ctrl+V in `Target.zip` shows the Win32 review of Add and Replace: 1 added. Stage Changes and the save wrote it. |
| [02 · Copy in ArcForge](windows-server-2025-x64/02-copy-in-arcforge.png) | Ctrl+C on `Docs`: "Copied 1 item. Select a folder and choose Paste to copy it." |
| [03 · ArcForge → File Explorer](windows-server-2025-x64/03-arcforge-to-explorer.png) | Ctrl+V in File Explorer pasted `Docs` with its two files. |
| [04 · Cut, review in the second window](windows-server-2025-x64/04-cut-paste-review.png) | Ctrl+X in `Move.zip`, Ctrl+V in `Target.zip`. Escape in this review staged nothing; the second Paste showed the same review, and Stage Changes staged it. |
| [05 · Removal after the target's save](windows-server-2025-x64/05-cut-removal-staged.png) | `Move.zip` kept `notes.txt` until `Target.zip` was saved, then staged the removal: "Moved 1 item to “Target.zip”. Save to remove it here." Its own save left it empty. |
| [06 · A TAR refuses](windows-server-2025-x64/06-tar-refuses-paste.png) | Ctrl+V in `Locked.tar`: "Paste is not available: this archive cannot be changed." The file is byte-identical. |

The canceled review of scene 04 was byte-identical to the accepted one, so
only one is kept.

## Linux, Openbox X11

Ubuntu 24.04.5 x86_64 on a GitHub-hosted `ubuntu-24.04` runner, Xvfb
21.1.12 with a 1600 × 1000 screen at 96 dpi, Openbox 3.6.1, and Files
(Nautilus) 46 from Ubuntu 24.04 with the GTK desktop portal. The frames are
the whole X screen with the Openbox window frames. The package was built
from `d889ae9a`, whose `apps`, `vendor` and `Cargo.lock` trees are those of
`7bfb4500` and whose `crates` differ only in a capture scene that the package
does not build, by
`cargo xtask package --target x86_64-unknown-linux-gnu`
([run](https://github.com/stokaro/arcforge/actions/runs/49065467836)). Input
is XTEST through xdotool, and Tesseract reads the screen to find the controls.

| Scene | Result |
| --- | --- |
| [01 · Files → ArcForge](linux-x11-x64/01-files-to-arcforge-review.png) | Files copied `Outside.txt`; Ctrl+V in `Target.zip` shows the GTK review of Add and Replace: 1 added. Stage Changes and the save wrote it. |
| [02 · ArcForge → Files](linux-x11-x64/02-arcforge-to-files.png) | Ctrl+C on `Docs` put only text on the clipboard while ArcForge had the focus. When Files came to the front the clipboard held one `text/uri-list` entry, and Ctrl+V in Files pasted `Docs` with its two files. After ArcForge quit, the clipboard offered nothing of it. |
| [03 · Cut, review in the second window](linux-x11-x64/03-cut-paste-review.png) | Ctrl+X in `Move.zip`, Ctrl+V in `Target.zip`. Escape in this review staged nothing; the second Paste showed the same review, and Stage Changes staged it. |
| [04 · Removal after the target's save](linux-x11-x64/04-cut-removed-after-save.png) | `Move.zip` kept `notes.txt` until `Target.zip` was saved, then staged the removal, and its own save left it empty. |
| [05 · A TAR refuses](linux-x11-x64/05-tar-refuses-paste.png) | Ctrl+V in `Locked.tar` stages nothing: "Paste is not available: this archive cannot be changed." The file is byte-identical. |

The second review of scene 03 was byte-identical to the first, so only one is
kept.

## Linux, GNOME Shell on Wayland

The same runner and package, GNOME Shell 46.0 and Mutter 46.2 as a nested
Wayland session on Xvfb, with one virtual monitor: 1920 × 1080 at scale 1
in a 2000 × 1160 screen, and 3840 × 2160 at scale 2 in a 3920 × 2240
screen. ArcForge runs as a Wayland client with `DISPLAY` unset; Files runs
beside it. The frames are the whole screen with GNOME's top bar and window
decorations.

| Scene | 1× | 2× | Result |
| --- | --- | --- | --- |
| 01 · Side by side | [1×](linux-gnome-wayland-1x/01-files-and-arcforge.png) | [2×](linux-gnome-wayland-2x/01-files-and-arcforge.png) | Files on the left half, `Target.zip` on the right. |
| 02 · A drag over the archive | [1×](linux-gnome-wayland-1x/02-drag-over-archive.png) | [2×](linux-gnome-wayland-2x/02-drag-over-archive.png) | `Outside.txt` dragged from Files with the button held. An earlier drag ended with Escape and staged nothing. |
| 03 · The drop's review | [1×](linux-gnome-wayland-1x/03-drop-review.png) | [2×](linux-gnome-wayland-2x/03-drop-review.png) | The drop shows the libadwaita review of Add and Replace: 1 added. Stage Changes and the save wrote it. |
| 04 · Copy without an X server | [1×](linux-gnome-wayland-1x/04-copy-without-x-server.png) | [2×](linux-gnome-wayland-2x/04-copy-without-x-server.png) | Ctrl+C says the rows can be pasted in ArcForge, and why other apps cannot get them: "no X server (Xwayland) runs". The whole note fits the status line. |

## Reproduce

macOS: package the bundle, compile the replay with `swiftc`, and run it on a
disposable hosted runner or VM as `file-transfer-check ArcForge.app NEW_DIR`.
It needs Accessibility and input permission and refuses to run outside one.
Windows: build `arcforge.exe` and run
`scripts/check_windows_file_transfer.ps1 -Application PATH -Output NEW_DIR` on
the default desktop of a disposable machine. Linux: package the bundle and
run `scripts/run_linux_desktop_replay.sh SESSION ARCFORGE OUTPUT SOURCE
check_linux_file_transfer.py` with `SESSION` `x11` or `gnome`; for GNOME set
`ARCFORGE_REPLAY_MODE` and `ARCFORGE_REPLAY_SCREEN` as above, and for scale 2
`ARCFORGE_REPLAY_MONITORS=1` and `ARCFORGE_REPLAY_MONITOR_SCALES=2`.

## Not covered

KDE Plasma, Windows ARM64 (its checks use a separate desktop, where File
Explorer does not run) and ArcForge Unpacker Free (which has no Copy or Paste
of rows) were not replayed. The frames show the states the replays check; they
do not prove behavior on other desktops.
