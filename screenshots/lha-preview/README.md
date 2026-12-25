# LHA and LZH in Quick Look and File Explorer

The first pair of names is `漢字.txt` and `表.txt`. The CP932 bytes for
`表` are `95 5C`. The second byte is part of the name. Both files appear in the root
and total 12 bytes. In the second fixture the member CRC is wrong. The
preview explains the damage and does not present an empty archive.
Since [#1061](https://github.com/stokaro/arcforge/issues/1061) opening
does not read the members, so the preview lists both files of the second
fixture. The right column shows the state before that.

| Host and packaged target | Japanese Names.lzh | Damaged Member.lha |
| --- | --- | --- |
| [macOS 15.8.3, Apple silicon host, x86-64 extension](https://github.com/stokaro/arcforge/actions/runs/50917789099/job/157179349941) | ![Quick Look with two Japanese names](macos/01-japanese-names.png) | ![Quick Look diagnoses the CRC mismatch](macos/02-damaged-member.png) |
| [Windows 11 25H2 ARM64](https://github.com/stokaro/arcforge/actions/runs/50917789099/job/157179349989) | ![Explorer on ARM64 with the two names](windows-arm64/01-japanese-names.png) | ![Explorer on ARM64 shows the member error](windows-arm64/02-damaged-member.png) |
| [Windows Server 2025 x64](https://github.com/stokaro/arcforge/actions/runs/50917789099/job/157179350078) | ![Explorer on x64 with the two names](windows-x64/01-japanese-names.png) | ![Explorer on x64 shows the member error](windows-x64/02-damaged-member.png) |

## Reproduce the checks

These six original PNGs come from [the December 21 preview steps](https://github.com/stokaro/arcforge/actions/runs/50917789099)
on [51bf44aa5](https://github.com/stokaro/arcforge/commit/51bf44aa51203011fcbc8ff23b6eb37976745bc7).
Both [shared fixtures](../../tests/fixtures/native-preview-corpus.json)
come from the [corpus builder](../../scripts/native_preview_corpus.py).
Run the corresponding native step in [CI](../../.github/workflows/ci.yml)
in a clean graphical login. These steps register components for the test.

- On macOS, unpack the release ZIP and run
  `python3 -B scripts/check_macos_quicklook.py --app <ArcForge.app> --output <results> --automation --open-in-app --corpus`.
  Inspect `report.json`. Both corpus cases passed. The installed extension
  returned two rows with outline focus and then a corrupt state. The
  captured windows are Quick Look panels from `qlmanage`, including its
  debug title and system controls, without shadows. The light windows
  measure 770 × 523 points at 1× on build 24H241.
- On Windows, run
  `./scripts/check_windows_preview_handler.ps1 -Dll <arcforge_preview.dll> -Output <results>`
  with the matching release DLL. Inspect `preview-handler.json`. On builds
  26200.10251 and 26100.34034, each preview matched both corpus cases.
  The light 978 × 681 windows at 96 DPI include Explorer's native frame.
  Both rows fit beside the shell columns. The error wraps inside the pane.
  The x64 job failed separately during a drag from an external test window.

These checks cover the installed preview hosts. The Mac App Store sandbox
and a physical Intel Mac need separate evidence. Linux does not load either
of these extensions. The shared reader tests also run on Linux.
