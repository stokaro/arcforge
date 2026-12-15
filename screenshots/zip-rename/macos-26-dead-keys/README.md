# macOS dead keys in Search and Rename

| Scene | Evidence |
| --- | --- |
| Option-E in the toolbar Search field | [Active acute accent](02-search-accent.png) |
| E completes the Search query | [Only the matching row remains](03-search-composed.png) |
| Option-E in inline Rename | [Pending accent, with the original extension intact](04-rename-accent.png) |
| E and Return complete the rename | [Staged café.txt](05-rename-staged.png) |
| Option-E in a standalone AppKit search field | [NSSearchField reference](06-native-search-accent.png) |

The replay sent ordinary macOS keyboard events with the U.S. layout. Search
reported `caf´` during composition and `café` afterward. The active accent
is highlighted yellow in the Search screenshot. Inline Rename stayed
active, kept the `.txt` extension, and showed the marked accent before E.
Return staged `café.txt`, and the fixture ZIP stayed byte-identical.
[Replay report](replay.json)

The 900 × 660 PNGs show a 1× light window with AppKit title bar and toolbar.
The hosted ARM64 machine was a VirtualMac2,1 running macOS 26.7.3
(25G342). The [replay](https://github.com/stokaro/arcforge/actions/runs/49460767419)
installed the checksum-verified unsigned DMG from
[PR #670's successful CI](https://github.com/stokaro/arcforge/actions/runs/48766904759).
The package built source `116db7128d58fe67555ffca33523a2ce26d0dca1`.
[Environment and application checksum](environment.txt)

## Reproduce

Open a ZIP with `readme.txt` and `café reference.txt`. Select the U.S. or ABC
layout. Press Command-F, type `caf`, press Option-E and then E. Press Escape
to leave Search, select `readme.txt`, then press Return. Type `caf`, press
Option-E, E and Return. The
[Swift driver](https://github.com/stokaro/arcforge/blob/2a8c8f6e1c5ad347116e4439d3d70737f37f7114/scripts/probe_macos_rename_ime.swift)
records the text exposed through AppKit accessibility at each step.

This run covers the dead-key actions in [#678](https://github.com/stokaro/arcforge/issues/678).
The [separate AppKit reference run](https://github.com/stokaro/arcforge/actions/runs/49461528998/job/152259521626)
repeated the ArcForge steps and compared Search with a standalone
NSSearchField on the same macOS version. Both used yellow highlighting for
the pending acute accent, rather than the underline named in the issue.
VoiceOver captions and password field composition remain open.
[Reference report](native-reference-replay.json)
