# macOS accessibility tree and VoiceOver

This audit is part of #41. It comes from the same
[hosted run](https://github.com/stokaro/arcforge/actions/runs/48589565770)
as the [keyboard-only workflow](../macos-keyboard-workflow/README.md): probe
commit
[`9500e8a0`](https://github.com/stokaro/arcforge/commit/9500e8a05d0028fc3c076fa73dd729fb642404c8),
which merges p1/accessibility `ed1f4332` with the replay scripts at
`e3d6b8b1`. The source, package, runner images, display, window size and
light appearance are listed in that README. The JSON and log files here are
the original artifact files, copied without changes.

| | macOS 26 | macOS 15 |
| --- | --- | --- |
| Runner | `macos-26` 20261130.0538.1, macOS 26.7.2 (25G332), arm64 | `macos-15` 20261207.0585.1, macOS 15.8.3 (24H241), arm64 |
| Artifact | [macos-keyboard-accessibility-macos-26](https://github.com/stokaro/arcforge/actions/runs/48589565770/artifacts/16424874027) | [macos-keyboard-accessibility-macos-15](https://github.com/stokaro/arcforge/actions/runs/48589565770/artifacts/16425374929) |
| Files | [macos-26-arm64](macos-26-arm64/) | [macos-15-arm64](macos-15-arm64/) |

## Accessibility tree

[check_macos_accessibility_tree.swift](https://github.com/stokaro/arcforge/blob/9500e8a05d0028fc3c076fa73dd729fb642404c8/scripts/check_macos_accessibility_tree.swift)
walks `AXChildren` from every window of the ArcForge process, attached
sheets included. It records each interactive element's role, subrole, title,
description, value, actions, frame and whether it is focused or settable. An
element is a finding when it has no name, or when it has neither an operating
action nor a settable value. The keyboard replay runs the audit in seven
states. No walk was truncated.

| State | Window and sheet | Nodes (26 / 15) | Findings | Notes |
| --- | --- | --- | --- | --- |
| [workspace-opened](macos-26-arm64/ax-workspace-opened.json) | Archive window | 71 / 71 | 0 | No focused element right after the Open panel closes |
| [workspace-staged-rename](macos-26-arm64/ax-workspace-staged-rename.json) | Archive window with Inspector | 85 / 85 | 1 | Focus is the row "Notes renamed.txt, Renamed from Notes.txt" |
| [settings](macos-26-arm64/ax-settings.json) | ArcForge Settings (`AXDialog`) and the archive window | 98 / 98 | 2 | Filename fallback pop-up has no name |
| [unsaved-changes-alert](macos-26-arm64/ax-unsaved-changes-alert.json) | Alert sheet: Save, Don't Save, Cancel | 90 / 91 | 1 | Focus is the alert |
| [extraction-options](macos-26-arm64/ax-extraction-options.json) | AppKit Extract Archive sheet | 87 / 87 | 0 | Focus is the text field "Folder name". Scope and Placement are named pop-up buttons with values |
| [extraction-review](macos-26-arm64/ax-extraction-review.json) | Alert sheet: Extract, Review Metadata…, Cancel | 76 / 77 | 0 | Focus is the alert |
| [extraction-report](macos-26-arm64/ax-extraction-report.json) | Alert sheet: Done, Copy Destination | 78 / 79 | 0 | Focus is the alert |

The macOS 15 files have the same names in [macos-15-arm64](macos-15-arm64/).
The findings are the same on both systems:

- Settings: the AppKit `AXPopUpButton` with value "Automatic (use filename
  evidence)" has no `AXTitle`, `AXDescription` or `AXTitleUIElement`. The
  heading "Archive filename fallback" is a separate text element. Reported
  in #676.
- Inspector: an `AXStaticText` with zero width, no value and `AXPress`
  follows the text preview of "Notes renamed.txt", in the place of the empty
  line after the file's final newline. It is counted in every state in which
  the staged rename is selected.

### Archive rows

The selected row is an `AXRow` with subrole `AXOutlineRow` and `AXSelected`
true, with no `AXValue`. Its parent is an `AXOutline` named "Archive
contents", and it is the focused element after Down, Down and Up. This is
recorded under `selected_row` in the browse step of each `replay.json`.

### Controls missing from the tree

The Inspector page control (Overview, Information, Hex), Search Files, the
Files Refresh button and the archive path bar are AppKit views inside the
window's content view. None of them appears in any walk, although keyboard
focus can reach Search Files. The Inspector's checksum pop-up is on the
Information page, so the audit cannot check its name and value on macOS.
Reported in #705.

## VoiceOver

[check_macos_voiceover_row.swift](https://github.com/stokaro/arcforge/blob/9500e8a05d0028fc3c076fa73dd729fb642404c8/scripts/check_macos_voiceover_row.swift)
uses a second fixture, `voiceover/VoiceOver rows.zip`, with Guide.txt and
Notes.txt. Both runners have System Integrity Protection disabled.
`npx @guidepup/setup@0.30.0 setup --ci` enables VoiceOver's AppleScript
access ([setup log](macos-26-arm64/voiceover-setup.log)). The script starts
VoiceOver with `VoiceOverStarter`, opens the archive, presses Down, Down, Up
and Command-W, and after each key reads
`content of last phrase` from the VoiceOver AppleScript dictionary. It keeps
only phrases that differ from the one before the key.

| Key | macOS 26 heard | macOS 15 heard |
| --- | --- | --- |
| Down | "Guide.txt outline row" | "Previewed 25 bytes · CRC32 verified" |
| Down | "Notes.txt outline row" | "Notes.txt outline row" |
| Up | "Guide.txt outline row" | "Guide.txt outline row" |
| Command-W | "vertical splitter Resize panel  collapsed on left …" | the same |

[voiceover.json](macos-26-arm64/voiceover.json) ([macOS 15](macos-15-arm64/voiceover.json))
has the full sequence. VoiceOver started with "Welcome to macOS. VoiceOver
is on." on both systems.

VoiceOver followed the keyboard selection on both systems. On macOS 15 the
first Down was followed by the Inspector's status announcement, which
replaced the row phrase before it was read. After Command-W closed the
archive, VoiceOver moved to the sidebar splitter, and nothing announced that
the archive had closed.

`content of last phrase` returns the text VoiceOver sent to speech. It does
not prove audio output, voice, rate or verbosity settings, and it misses a
phrase that is replaced before the next read. VoiceOver's own navigation
keys, the rotor and Braille output were not tested.
