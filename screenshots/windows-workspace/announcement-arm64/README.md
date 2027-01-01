# Extraction reports with Narrator on Windows 11 Enterprise ARM64

[Speech excerpts, binary and file hashes, frame sizes](observations.json) · [Application change](https://github.com/stokaro/arcforge/commit/b65d51ccb385bb1eeba2e5f293830669ab133f2c)

Native arm64, build 26200.10251, 1024 × 768 isolated desktop, contrast theme, 96 DPI, Mesa driver. The Windows registry still returns Windows 10 Enterprise in ProductName on this Windows 11 build. The runner image and build identify Windows 11. The images are the original framed window captures from the first run. Verify them with `sha256sum -c SHA256SUMS`.

Build the debug application with `cargo build --locked --target aarch64-pc-windows-msvc -p arcforge --features native-capture`. Run `./scripts/run_windows_native_desktop.ps1 -Check NarratorReading -Output "$env:RUNNER_TEMP/evidence/speech"`. The UI crate and Narrator observer match the application change linked above.

Open Field notes.zip, search for .png and extract the first three images. Repeat after cancelling conflict review and choosing Keep both on retry. Rename Alpine lake.png to Braies.png, sort, undo, redo, save a copy and reopen it.

| Run | Matched checkpoints | First summary | Summary after conflicts |
| --- | ---: | ---: | ---: |
| [a9b9c8d](https://github.com/stokaro/arcforge/actions/runs/52793357582) | 9/9 | 1 | 2 |
| [1592616](https://github.com/stokaro/arcforge/actions/runs/52795766663/attempts/1) | stopped at conflicts-late | 1 | unavailable |
| [1592616](https://github.com/stokaro/arcforge/actions/runs/52795766663/attempts/2) | 8/9 | 0 | 2 |

The first repeat stopped when Speech recap provided no text twice at the late conflict. The second attempt completed the keyboard replay but missed the first spoken result. Neither attempt counts as a pass.

The last two columns count “Extracted 3 files · 7.6 MiB · Source archive unchanged” in the text added to Narrator Speech recap since the preceding checkpoint. Both summaries preceded Done in the first run. The second extraction still produced a repeated announcement. In the first run the three extracted hashes matched the source entries. The saved ZIP retained all twelve payloads with the expected name change.

![First extraction, three files and one directory](dark-complete.png)

![Keep both, three new names and one merged directory](conflicts-complete.png)

![Reopened ZIP after the keyboard rename](keys-reopened.png)
