# Preparing large previews on Windows and GNOME

Each replay opens a synthetic solid 7z whose 96 MiB target follows a
768 MiB member in the same compression block. It also opens a gzip with
192 MiB of decoded text whose length is unknown before preparation.
The observers check the original byte prefix and final length, the
integrity label, and removal of the temporary copy.

| Scene | Original capture |
| --- | --- |
| The Windows x64 preview can stop during solid predecessor decoding | [7z progress](windows-x64-solid-progress.png) |
| Stop leaves the action available for a retry | [Stopped preview](windows-x64-solid-stopped.png) |
| Windows x64 opens the verified gzip page after preparation | [Verified gzip](windows-x64-gzip-verified.png) |
| Windows ARM64 closes the preview after a byte-identical archive replacement | [Reopen after replacement](windows-arm64-source-replaced.png) |
| GNOME opens a verified page after stopping and retrying solid decoding | [Verified 7z](gnome-solid-retry.png) |
| GNOME reports gzip bytes as they arrive, without an estimated total | [Gzip progress](gnome-gzip-progress.png) |
| Clicking another archive row during preparation closes the old preview | [Changed selection](gnome-selection-changed.png) |

| Desktop | Source and run | Observed time from Stop to copy removal |
| --- | --- | --- |
| Windows Server 2025 x64, build 26100.33828 | [37c2f440](https://github.com/stokaro/arcforge/tree/37c2f4404766ef95f5437847c0961369a22a23b4) · [Windows replay](https://github.com/stokaro/arcforge/actions/runs/49172265658/job/151265567758) | ≤222 ms |
| Windows 11 ARM64 runner, 25H2 build 26200.9974 | [37c2f440](https://github.com/stokaro/arcforge/tree/37c2f4404766ef95f5437847c0961369a22a23b4) · [Windows replay](https://github.com/stokaro/arcforge/actions/runs/49172265658/job/151265567967) | ≤250 ms |
| GNOME Shell 46.0 Wayland on Ubuntu 24.04.5 x64 | [89660569](https://github.com/stokaro/arcforge/tree/89660569458a377463018a9ab554d6a1e619be8d) · [GNOME replay](https://github.com/stokaro/arcforge/actions/runs/49171990817/job/151264682624) | ≤321 ms |

The Windows frames include native window chrome at 96 DPI, light appearance,
with a 1024 × 768 desktop. The GNOME frames are unaltered 1600 × 1000
captures of the nested desktop with native window chrome, light appearance,
and default 1× scale. Each Stop value includes observer polling and input
delivery. The Windows observers checked the initial Unknown size label and
the verified result. Both runs completed gzip preparation between samples,
so intermediate gzip counters were observed on GNOME.

The product code on these replay commits matches
[2a3c2857](https://github.com/stokaro/arcforge/tree/2a3c285732cd7af9a2e2c2f0d61aeb70828b5e3e).
Use the [fixture generator](../../scripts/generate_native_large_preview_fixtures.py)
with `--stored-gzip` and the reference 7-Zip tool. The replay workflows
record build, runner, and invocation details for
[Windows](https://github.com/stokaro/arcforge/blob/37c2f4404766ef95f5437847c0961369a22a23b4/.github/workflows/probe-windows-large-preview.yml)
and [GNOME](https://github.com/stokaro/arcforge/blob/89660569458a377463018a9ab554d6a1e619be8d/.github/workflows/probe-gnome-large-preview.yml).
The [macOS replay](../macos-stream-preview/README.md) records the same workflow
on macOS 15 and 26.
