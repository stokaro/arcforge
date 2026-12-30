# Scrolling through 100,000 archive records

[Run 52848243633](https://github.com/stokaro/arcforge/actions/runs/52848243633) · [Driver](https://github.com/stokaro/arcforge/blob/80b3aa4d700b27b5d9a9eb96787f630be761c3c3/scripts/check_windows_workspace_large.ps1) · [Raw samples, memory, input and binary hashes](large.json) · [File hashes](SHA256SUMS)

Ten alternating eight-notch wheel pairs in each debug build. [Base 1106d2c](https://github.com/stokaro/arcforge/commit/1106d2c4791f419b27187d34ae30fa0b817fdcfe) and [verification 80b3aa4](https://github.com/stokaro/arcforge/commit/80b3aa4d700b27b5d9a9eb96787f630be761c3c3) ran on the same Windows Server 2025 Datacenter X64 desktop at 96 DPI. Both used the same ZIP. The verification branch uses the PR's UI code and a separate measurement driver. The extra steps below run after the original UI Automation timing and captures.

| Build | Direction | Median first change, ms | First change range, ms | Median last change, ms | Matches original top after 900 ms |
| --- | --- | ---: | ---: | ---: | ---: |
| baseline | Down | 64 | 48–80 | 412 | 0/10 |
| baseline | Up | 103 | 82–143 | 404 | 10/10 |
| candidate | Down | 71.5 | 49–80 | 397.5 | 0/10 |
| candidate | Up | 111 | 96–128 | 403 | 10/10 |

The original stopwatch includes pointer placement, a 60 ms pause, event delivery and polling the whole visible list through UI Automation with 100 ms sleeps. In the repeated measurements, the stopwatch for the table starts when the wheel helper returns. The script reads 156 × 41 pixels from the top two rows, away from the pointer. A change requires at least 20 pixels that differ by more than 32 in green. The probe sleeps 6 ms between reads. Windows scheduling and screen readback limit its precision. It checks the visible row names after the sampling interval and verifies the archive digest after browsing. The results describe this display and these two processes.

The original desktop frames show the first pass, before the repeated measurements.

| Stage | Base | PR application |
| --- | --- | --- |
| Open | [Window](baseline-open.png) | [Window](candidate-open.png) |
| Down | [Window](baseline-down.png) | [Window](candidate-down.png) |
| Up | [Window](baseline-up.png) | [Window](candidate-up.png) |
| Last and first records | No binding | [End](candidate-End.png) · [Home](candidate-Home.png) |
