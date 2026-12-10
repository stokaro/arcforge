# Japanese archive rename on Windows ARM64

The native replay reopened the generated two-entry ZIP in a fresh
ArcForge instance. It used the clean packaged build from `1daac7f2` on
Windows 11 ARM64 (build 26200.0). The original window frames are
902 × 661 at 96 DPI, 1× app zoom, and Light appearance. The observer
verified foreground ownership for native key input and kept focus
unchanged while recording the frames.

| Keyboard action | Observed state |
| --- | --- |
| Down, F2, Ctrl+A, then Japanese input and conversion | [System candidate list](03-rename-conversion-candidates.png) highlights 日本 in the editor for Canada.txt. |
| First Return | [Confirmed draft](04-rename-confirmed-draft.png) keeps 日本 in the editor with the original archive title and no staged rename. |
| Second Return | [Staged rename](05-rename-staged.png) shows an edited title, the new entry name 日本, the unchanged sibling 日本-guide.txt, and one pending rename or move. |

The probe matched the exact name and title after each Return. Both the
source ZIP and the application stayed byte-identical.
[Search replay](../../windows-archive-search/README.md) ·
[Capture provenance](replay.json) ·
[Original native artifact](https://github.com/stokaro/arcforge/actions/runs/48162312189/artifacts/16220130755) ·
[Driver and fixture](https://github.com/stokaro/arcforge/blob/f390857745d3c243eaf2a1dc6fd69fe2eb91a5cb/scripts/probe_windows_ime_search.ps1)
