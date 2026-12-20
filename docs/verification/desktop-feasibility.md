# Desktop accessibility and input verification

This record tracks the tested configurations for
[#41](https://github.com/stokaro/arcforge/issues/41). The oldest version
listed for a desktop is the oldest version exercised by the linked scenario.
The [release target manifest](../../release/targets.json) lists the supported
build targets. Each replay report identifies the source and build it tested.

| Desktop configuration | Verified interaction and runtime | Remaining verification |
| --- | --- | --- |
| macOS 15.8 and 26.7, ARM64 | The keyboard-only replay opened, browsed, searched, renamed, extracted through the native sheet, saved a copy and closed, with the focused element on each keyboard-selected row, and Tab reached each control of Settings, the filename review, New Archive and the extraction sheet. The accessibility audit found a name for every control, and in an ordinary window it found each control at its own center. The VoiceOver cursor entered Files, the archive list in every view, and the Inspector. VoiceOver read the name, the open or closed state and the number of items of a folder, opened and closed it with its own key, read the pop-up buttons and their menus, and announced the result of a requested preview and `Archive closed.` Kotoeri readings, candidates, Return and Escape stayed inside the composition in Search and Rename on macOS 26. The native workflow replay on macOS 26 opens and cancels native file panels, returns focus from detached Preview, and saves a verified copy. [New Archive and extraction reviews](../../screenshots/macos-accessibility-tree/README.md#alerts-with-a-list) accept one Return from the list and let Tab and Shift-Tab leave it. [Keyboard-only workflow](../../screenshots/macos-keyboard-workflow/README.md) · [Accessibility tree and VoiceOver](../../screenshots/macos-accessibility-tree/README.md) · [Kotoeri replay](../../screenshots/zip-rename/macos-26-ime/README.md) · [Native workflow](../../screenshots/native-archive-workflow/README.md#macos) · [Failed AppKit attach](../../screenshots/macos-shell-failure/README.md) · [AppKit event reports](../architecture.md#ui-and-platform-decisions) · [Window moves between a 2× and a 1× display on macOS 15.7 and 26.6](../../screenshots/display-moves/README.md#macos-a-2-display-and-a-1-display-682) | Speech quality and whether a person hears each announcement to its end. Braille and additional rotor categories. Japanese input on macOS 15. Window moves between real displays, as opposed to a virtual 2× display in a VM, and displays connected or removed while ArcForge runs. Keyboard operation and assistive coverage on Intel, and macOS 11 to 14, for which GitHub has no hosted runner. |
| Windows Server 2025 x64 build 26100 and Windows 11 ARM64 build 26200 | Both 96 DPI sessions used the system file panels and received the close event through UI Automation. The keyboard-only replay opened, browsed, searched, renamed, extracted through the native Extract archive dialog, saved a copy and closed, with UI Automation focus on each keyboard-selected row, and worked the Files tree, its pins and the menu bar. The UI Automation audit found a name and role for every ArcForge Tab stop, including the List view, and found each control at its own center. Narrator Speech recap included the automatic archive close announcement, the selected row with its position and level, the checksum pop-up with its value and collapsed state, the row again after a List view round trip, a Settings tab and the filename fallback pop-up. A US-International dead key composed `café` in Search and Rename, and AltGr typed `ś` on the Polish layout without a shortcut. With the Microsoft Japanese IME, Escape, Return and the arrow keys acted only on the composition in Search and Rename, as in a standard edit. [Owned panels and return focus](../../screenshots/native-archive-workflow/README.md#windows) · [Keyboard-only workflow](../../screenshots/windows-keyboard-workflow/README.md) · [UI Automation audit](../../screenshots/windows-accessibility-tree/README.md) · [Narrator reading](../../screenshots/windows-narrator-reading/README.md) · [Dead keys](../../screenshots/windows-dead-keys/README.md) · [Narrator and UI Automation events](../architecture.md#ui-and-platform-decisions) · [Microsoft Japanese IME in Search](../../screenshots/windows-archive-search/README.md) · [Native Rename on ARM64](../../screenshots/zip-rename/windows-arm64-ime/README.md) · [Microsoft Japanese IME Search and Rename on x64](../../screenshots/windows-archive-search/windows-server-2025-x64/README.md) · [Window moves between a 100% and a 150% monitor](../../screenshots/display-moves/README.md#windows-a-100-monitor-and-a-150-monitor-683) | Speech quality, scan mode and braille, native password input with an IME on Windows ARM64, consumer Windows 11 x64, scales above 150%, dark appearance, and window moves between real monitors or on Windows 10. |
| Windows Server 2022 x64 build 20348 | Microsoft Japanese IME committed 日本 in Search and Rename, with separate candidate confirmation and staging. [Original frames and key timing](../../screenshots/windows-archive-search/windows-server-2022-x64/README.md) | Diagnose the earlier mixed-script result with the same package. |
| Ubuntu 24.04, Openbox X11 x64 | IBus Mozc candidates, cancellation on a row change, and staging after candidate confirmation. Over XIM, Search kept later Mozc readings, placed the input method windows under the field text, and canceled a reading on Escape as a GTK XIM entry does. A US-International dead key composed `café` in Search. The keyboard-only replay opened, browsed, searched, renamed, saved a copy, extracted through the native choosers and closed, with AT-SPI focus on each keyboard-selected row. Its AT-SPI audit recorded row positions, named scroll bars and menu roles. Orca 46.1 handed progress, completion, and repeated native picker errors to Speech Dispatcher. [Mozc replay](../../screenshots/zip-rename/x11-mozc/README.md) · [Search input methods](../../screenshots/linux-ime-search/README.md#openbox-x11-dead-keys-and-ibus-mozc) · [Keyboard-only workflow](../../screenshots/linux-keyboard-workflow/README.md) · [Orca reports](../architecture.md#ui-and-platform-decisions) | Over XIM, BackSpace on the last reading character leaves it on screen, as in the GTK XIM entry. IME in password fields and a separate X11 fractional-scale exercise. |
| Ubuntu 24.04, GNOME Shell 46 Wayland | GTK portal Open and Save As with focus recovery on ARM64. Native x64 composition of `café` in Search and Rename. IBus Mozc readings, candidates, commit and Escape in Search on x64. The x64 keyboard-only replay completed the same workflow as on X11. On two nested monitors at 100% and 200%, the keyboard moved the window across and ArcForge drew at each monitor's scale. Orca and Speech Dispatcher received the repeated picker error, progress, and close events on the recorded Wayland runner. [Native workflow](../../screenshots/native-archive-workflow/README.md#gnome-shell-wayland) · [Dead-key replay](../../screenshots/zip-rename/gnome-wayland-dead-keys/README.md) · [Search input methods](../../screenshots/linux-ime-search/README.md#gnome-shell-wayland-ibus-mozc) · [Keyboard-only workflow](../../screenshots/linux-keyboard-workflow/README.md) · [Monitor move](../../screenshots/gnome-monitor-scale/README.md) · [Orca reports](../architecture.md#ui-and-platform-decisions) | Mozc in Rename on Wayland and staged editing with Orca. |
| Debian 13.8, Plasma 6.3.6 Wayland ARM64, and Ubuntu 26.04, Plasma 6.6.7 Wayland x64 | The Debian replay used the KDE portal, and the Ubuntu replay composed an accent in Search and Rename. The Ubuntu keyboard-only replay completed the same workflow as on X11. AT-SPI exposed the outline hierarchy, row selection, and folder disclosure on Plasma 6.3.6. [KDE workflow](../../screenshots/native-archive-workflow/README.md#kde-plasma-wayland) · [Dead-key replay](../../screenshots/zip-rename/plasma-wayland-dead-keys/README.md) · [Outline accessibility](../../screenshots/gnome-archive-accessibility/README.md) · [Keyboard-only workflow](../../screenshots/linux-keyboard-workflow/README.md) | Screen-reader speech on Plasma, candidate-window interaction, and focus across displays. |

The full [native workflow](../../screenshots/native-archive-workflow/README.md)
covers opening, selection, detached Preview, edits, and Save As. Some steps
use pointer input or an accessibility action. The
[macOS keyboard-only replay](../../screenshots/macos-keyboard-workflow/README.md),
the [Windows keyboard-only replay](../../screenshots/windows-keyboard-workflow/README.md),
the [Linux keyboard-only replay](../../screenshots/linux-keyboard-workflow/README.md)
on X11, GNOME and Plasma, and the Wayland replay below repeat those paths
from the keyboard alone,
including Extract and Close. [Focus and keyboard-menu captures](../../screenshots/desktop-menu-keyboard/README.md)
cover additional parts of that sequence.

The [Wayland keyboard replay](../../screenshots/wayland-keyboard-workflow/README.md)
verifies Open, browse, selection, search, a staged deletion and the
canceled and confirmed Save As on the packaged main build. The subsequent
GNOME and Plasma replays on the focus-fix candidate complete Extract and
Close with verified bytes and focus return.

The independent accessibility clients verify event delivery. Speech Dispatcher
acknowledgments, Narrator Speech recap and VoiceOver's last phrase separately
record the reader's output. None of them proves what a person hears. Linux X11 and Wayland have separate observations. For file selection,
the [owned chooser replays](../../screenshots/linux-owned-file-chooser/README.md)
distinguish the GTK fallback and GTK or KDE portal. The Orca missing-backend
replay verifies an actionable result on each retry.

The [native password dialog replays](../../screenshots/native-password-input/README.md)
record the [#678](https://github.com/stokaro/arcforge/issues/678) workflow on
macOS 26 with AppKit and Romaji, Windows Server 2025 x64 with Win32 and
Microsoft IME, and GNOME Wayland x64 with GTK and Mozc. Each verifies
protected ASCII input, Japanese preedit, confirmation, Escape, visibility
changes, and a CRC32-verified preview after reopening the encrypted archive.
The GNOME run used the reference package with the candidate GTK helper.

The [macOS dead-key replay](../../screenshots/zip-rename/macos-26-dead-keys/README.md)
records `café` in Search and inline Rename. The
[High- and Low-verbosity captures](../../screenshots/macos-accessibility-tree/captions-macos-26-arm64/README.md)
show the checksum control, the full verified preview caption in three trials
at each setting, and the Window Spots rotor. One High-verbosity caption was
replaced by “Inspector, group” about 0.17 seconds later. The captures record
captions only. Braille remains untested.

Preset text fields do not exist yet. They depend on
[#48](https://github.com/stokaro/arcforge/issues/48).
The [native controls checklist](https://github.com/stokaro/arcforge/issues/166)
also specifies speech and keyboard coverage for the platform controls.
