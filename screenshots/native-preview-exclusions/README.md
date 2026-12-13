# Native preview exclusions

## Windows x64

The native Explorer replay ran on Windows Server 2025 Datacenter 24H2 (build
26100.33828), at 96 DPI in light mode. It used the release preview DLL built
from [`9344ce3b0`](https://github.com/stokaro/arcforge/commit/9344ce3b06c8f0f069d8f4d0b320a08ca8c92377).
The original Explorer window frames include the DWM chrome. The selected
archives are synthetic fixtures built by the replay.

| Explorer selection | Observed pane | Native frame |
| --- | --- | --- |
| Select `Vacation Photos.zip` with ZIP listed under Not Archives | ArcForge's status says archive preview is off for this file type. There is no entry list. | [ZIP excluded](windows-x64/07-zip-excluded-by-settings.png) |
| Select `Solid.7z` with ZIP still excluded | The native preview lists four top-level entries. | [7z still previewed](windows-x64/08-7z-with-zip-excluded.png) |
| Remove ZIP from Not Archives and select `Vacation Photos.zip` again | The native preview lists three top-level rows and reports seven items, including four hidden items. | [ZIP preview restored](windows-x64/09-zip-after-removing-exclusion.png) |

The replay writes the two lists to the normal installed settings location in
the same Explorer session, with the original settings restored in cleanup.
It does not reinstall the handler. Explorer continues using its assigned
handler for the excluded type and displays ArcForge's status in that pane.
The job's `preview-handler-x86_64-pc-windows-msvc` artifact includes the
complete report and original frames.
[Native job](https://github.com/stokaro/arcforge/actions/runs/49125856224/job/151117731866).

## Windows ARM64

The same release commit passed on the Windows 11 ARM64 hosted runner
(25H2, build 26200.9974) at 96 DPI in light mode. The report lists no errors
and records the same three selected files, status, and entry counts as x64.
The artifact `preview-handler-aarch64-pc-windows-msvc` includes the native
window frames and original replay report.
[Native job](https://github.com/stokaro/arcforge/actions/runs/49125856224/job/151117731903).

- [ZIP excluded](windows-arm64/07-zip-excluded-by-settings.png)
- [7z still previewed](windows-arm64/08-7z-with-zip-excluded.png)
- [ZIP preview restored](windows-arm64/09-zip-after-removing-exclusion.png)

## macOS and Linux

The signed ArcForge Finder scenario still needs host evidence.
The [synthetic Finder run](https://github.com/stokaro/arcforge/actions/runs/49128690358)
tested Finder's response to a view-based extension declining a ZIP request.
This release's Linux build has no corresponding native preview handler.
