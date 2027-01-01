# Speech after restoring focus on Windows Server 2025 x64

[Source and binary identity, speech excerpts and output hashes](observations.json) · [Application revision](https://github.com/stokaro/arcforge/commit/70dd0a1da2a00e3ce775ec30204a7fcc02d861c0) · [Original frames](https://github.com/stokaro/arcforge/actions/runs/52800265340/attempts/2)

Native x64, build 26100.34034, 1024 × 768 isolated desktop at 96 DPI, contrast theme, Mesa driver. Check the native window images with `sha256sum -c SHA256SUMS`.

Build with `cargo build --locked --target x86_64-pc-windows-msvc -p arcforge --features native-capture`. The [diagnostic workflow](https://github.com/stokaro/arcforge/blob/93ebfbde8a00f6d6c02e4a0f50aaaf6bc2c027bb/.github/workflows/windows-type-scale.yml) sets the contrast and Field notes flags before running `./scripts/run_windows_native_desktop.ps1 -Check NarratorReading -Output "$env:RUNNER_TEMP/evidence/speech"`. The UI crate matches the application revision above.

Select the first three images from the four .png matches in Field notes.zip. Extract, cancel a partial conflict review, then retry with a late third collision. Choose Keep both. Rename Alpine lake.png to Braies.png, sort, undo, redo, save and reopen the ZIP.

| Diagnostic revision | Speech checks | First summary | After conflicts | Observation |
| --- | ---: | ---: | ---: | --- |
| [93ebfbd](https://github.com/stokaro/arcforge/actions/runs/52800265340/attempts/1) | interrupted | — | — | The replayed application lost the foreground before a key press: ShellUXFrameWindowClass · Narrator updates |
| [93ebfbd](https://github.com/stokaro/arcforge/actions/runs/52800265340/attempts/2) | 9/9 | 1 | 2 | UI Automation |

The two counts measure occurrences of “Extracted 3 files · 7.6 MiB · Source archive unchanged” in new Speech recap text since the preceding checkpoint. Each completed check uses the same nine required phrases. The original observation script at 93ebfbd stops when both UI Automation reads return no text. The observer was unchanged for both hosts.

![First extraction, three images](dark-complete.png)

![New names after Keep both](conflicts-complete.png)

![Reopened ZIP after the keyboard rename](keys-reopened.png)
