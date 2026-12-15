# Cancel an extraction while it writes the last file

The fixture has four 32 MiB members. When 112 MiB is on disk, the replay uses the native Cancel extraction button. The report names `04-payload.bin` as incomplete. The verifier checks the three complete files and the first 16 MiB of the fourth byte for byte, and checks that the source ZIP is unchanged. Done returns focus to the archive and leaves the cancellation status and Details button visible.

| Desktop | Writing the last member | Report | Workspace after Done | Data |
| --- | --- | --- | --- | --- |
| Windows Server 2025 x64, 24H2 | [Progress](windows-x64/01-late-extraction.png) | [TaskDialog](windows-x64/02-canceled-report.png) | [Workspace](windows-x64/03-retained-output-status.png) | [Replay](windows-x64/replay.json) |
| Windows 11 ARM64, 25H2 | [Progress](windows-arm64/01-late-extraction.png) | [TaskDialog](windows-arm64/02-canceled-report.png) | [Workspace](windows-arm64/03-retained-output-status.png) | [Replay](windows-arm64/replay.json) |
| GNOME Shell 46 Wayland, Ubuntu 24.04 x64 | [Progress](gnome/01-late-extraction.png) | [Owned GTK alert](gnome/02-canceled-report.png) | [Workspace](gnome/03-retained-output-status.png) | [Replay](gnome/replay.json) |
| Plasma Wayland, Ubuntu 26.04 x64 | [Progress](plasma/01-late-extraction.png) | [Owned alert](plasma/02-canceled-report.png) | [Workspace](plasma/03-retained-output-status.png) | [Replay](plasma/replay.json) |

The original light-appearance images include OS window chrome. The Windows frames show individual windows from the hosted desktop. The Wayland frames show the compositor and workspace at 1×.

[Run 49456613903](https://github.com/stokaro/arcforge/actions/runs/49456613903) built the [capture source at `1898e5efd`](https://github.com/stokaro/arcforge/tree/1898e5efd). Its capture-only gate holds the ordinary worker in the last entry after 7/8 of the bytes reach disk, so the capture does not depend on host disk speed. The driver uses the platform's real folder picker and progress window, and checks the workspace focus after dismissing the report.
