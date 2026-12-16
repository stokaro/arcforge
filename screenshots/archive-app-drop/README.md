# Drop archive entries onto apps

An archive file dragged from ArcForge onto an app opens a copy in the
private recovery folder. ArcForge records the copy as dragged out and
watches it. When the app saves a change, ArcForge asks once whether to
update the archive. Not Now asks again when ArcForge quits and before the
archive closes, and Update in Archive stages the change for Save
([#540](https://github.com/stokaro/arcforge/issues/540)).

| Desktop | Captures | Native artifact |
| --- | --- | --- |
| macOS 26.7.3 (25G342), ARM64 | [An app window received the recorded copy](macos-26-arm64/01-app-window-received-copy.png), [TextEdit opened the copy dropped on its Dock icon](macos-26-arm64/02-textedit-opened-dock-drop.png), [update question](macos-26-arm64/03-update-question.png), [quit question](macos-26-arm64/04-quit-question.png), [question before closing](macos-26-arm64/05-before-closing-question.png) | [replay](https://github.com/stokaro/arcforge/actions/runs/49138495786/artifacts/16687135094) |
| macOS 15.8.3 (24H241), ARM64 | [TextEdit opened the copy dropped on its Dock icon](macos-15-arm64/02-textedit-opened-dock-drop.png), [update question](macos-15-arm64/03-update-question.png) | [replay](https://github.com/stokaro/arcforge/actions/runs/49138495786/artifacts/16686508363) |
| Windows Server 2025 Datacenter (26100), x64 | [update question](windows-server-2025-x64/01-update-question.png), [quit question](windows-server-2025-x64/02-quit-question.png), [question before closing](windows-server-2025-x64/03-before-closing-question.png) | [replay](https://github.com/stokaro/arcforge/actions/runs/49138495786/artifacts/16686258766) |
| Windows 11 Enterprise (26200), ARM64 | [update question](windows-11-arm64/01-update-question.png) | [replay](https://github.com/stokaro/arcforge/actions/runs/49138495786/artifacts/16686497888) |
| Ubuntu 24.04.5, Openbox X11, x64 | [Mousepad opened the dropped copy](linux-x11-x64/01-notes-in-mousepad.png), [update question](linux-x11-x64/02-update-question.png), [quit question](linux-x11-x64/03-quit-question.png), [question before closing](linux-x11-x64/04-before-closing-question.png) | [replay](https://github.com/stokaro/arcforge/actions/runs/49138495589/artifacts/16686418259) |

All captures are original whole-display frames of light, 1× GitHub-hosted
desktops and include native window chrome: 1024 × 768 on macOS and Windows,
1600 × 1000 on X11. The replays built and ran the debug ArcForge executable
at `4c717ecbd6bedc1ef5a27dfbc757299ab08a2b07`, in the
[app-drop run](https://github.com/stokaro/arcforge/actions/runs/49138495786)
(macOS jobs [151157705974](https://github.com/stokaro/arcforge/actions/runs/49138495786/job/151157705974)
and [151157705984](https://github.com/stokaro/arcforge/actions/runs/49138495786/job/151157705984),
Windows jobs [151157705967](https://github.com/stokaro/arcforge/actions/runs/49138495786/job/151157705967)
and [151157705803](https://github.com/stokaro/arcforge/actions/runs/49138495786/job/151157705803))
and the [X11 run](https://github.com/stokaro/arcforge/actions/runs/49138495589/job/151157704435).
The artifacts hold the source identity, OS version, the original archive,
the replay log and every frame.

The questions are the platform's own alerts: `NSAlert` on macOS, a Win32
TaskDialog on Windows, and the GTK alert on Linux. ArcForge draws none of
them.

## Drag count on macOS

The [one-item experiment](macos-one-item/README.md) shows how a prepared
copy shares its promise item and when the second item is still needed.

| macOS | Finder | App window |
| --- | --- | --- |
| 15 | [Two files](macos-one-item/macos-15-finder.png) | [One file](macos-one-item/macos-15-app.png) |
| 26 | [Two files](macos-one-item/macos-26-finder.png) | [One file](macos-one-item/macos-26-app.png) |

## What the replays do

The [macOS replay](../../scripts/probe_macos_archive_app_drop.swift) uses
Quartz mouse and keyboard events and Accessibility on an isolated hosted
desktop, with a ZIP of `Notes.txt` and `Other.txt` written by Python's
standard library.

1. Hold `Notes.txt` over TextEdit's Dock icon and press Escape: the copy the
   Dock read is removed, nothing is recorded, and TextEdit opens nothing.
2. Drop it on the window of a [minimal AppKit app](../../scripts/probe_macos_url_receiver.swift)
   that reads dropped file URLs. The app gets one recorded copy with the
   entry's bytes. TextEdit's own window refused every drag on the hosted
   runners, even one with only a plain file URL, so the app stands in for it.
3. Drop it on TextEdit's Dock icon, releasing within half a second. TextEdit
   opens a second recorded copy and nothing else; the promise the Dock also
   asks for in the temporary folder is refused.
4. Change the copy in TextEdit. Answer the update question with Not Now,
   choose Quit, and answer the quit question with Update in Archive: ArcForge
   stays open and stages the change. Change the copy again, answer Not Now,
   close the archive, and answer the question before closing with Update in
   Archive. Save writes both changes, and `Other.txt` is unchanged.
5. Quit: the copies given to the apps stay.

To check drops on an app icon inside a Finder window, run the app-drop
workflow manually with `finder_app_icon` enabled. The replay first drops a
regular file on the same icon to confirm that Finder can open it. When
ArcForge offered both a promise and a file URL, Finder extracted the
entry next to the app on macOS 15 and 26. The optional replay expects the
app to open a recovery copy, so this result fails the check. Offering a
file URL alone opened the archive
entry on both versions. Folder drops in that experiment left a recovery
copy after extraction. ArcForge uses both representations for eligible
files. [Two-representation app test](https://github.com/stokaro/arcforge/actions/runs/49269108864),
[file-URL-only app test](https://github.com/stokaro/arcforge/actions/runs/49270565507),
[file-URL-only folder test](https://github.com/stokaro/arcforge/actions/runs/49272373147).

The [Windows replay](../../probe/check-arcforge-app-drop.ps1) drops onto
Notepad and the [X11 replay](../../scripts/check_linux_drag_out.py) onto
Mousepad, with the same questions. ArcForge's Windows TaskDialog is found
through Win32 and its buttons are pressed by control ID.

On macOS, TextEdit is in front when ArcForge asks, so ArcForge's window is
drawn inactive behind the alert.
