# Japanese archive search on Windows ARM64

The native replay drove ArcForge's Search field on the clean packaged
`1daac7f2` build for Windows 11 ARM64 (build 26200.0). Both original
902 × 661 frames include the window controls at 96 DPI, 1× app zoom,
and Light appearance. The observer verified the foreground window
owner before sending each key and captured without changing focus.

The driver generated `IME Search.zip` with `Canada.txt` and
`日本-guide.txt`. A standard Windows Edit on the same desktop confirmed
`二本` from Japanese Microsoft IME before the ArcForge case. Ctrl+F
focused Search. Typing `nihonn` produced `にほん`. Space opened native
conversion candidates, and Up selected `日本`. Return committed it.
Escape kept the exact query and the only matching file,
`日本-guide.txt`. The fixture ZIP and the application stayed byte-identical.

| State | Original frame |
| --- | --- |
| The native IME candidate list highlights 日本 | [Conversion candidates](01-conversion-candidates.png) |
| The candidate list closes and Search keeps 日本 | [Confirmed query and filtered Outline](02-confirmed-search.png) |

[Replay provenance](replay.json) ·
[Original artifact](https://github.com/stokaro/arcforge/actions/runs/48160797207/artifacts/16215986362) ·
[Driver and fixture](https://github.com/stokaro/arcforge/blob/d4dd9f59a4a06341b1cf34487423feb3630f2ab2/scripts/probe_windows_ime_search.ps1)

[Search and Rename trials on Windows Server 2022 x64](windows-server-2022-x64/README.md).
[Search and Rename on Windows Server 2025 x64](windows-server-2025-x64/README.md).
