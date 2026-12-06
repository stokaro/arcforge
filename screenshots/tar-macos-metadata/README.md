# macOS metadata in archives

The [current native gallery](../macos-archive-metadata/README.md) shows
File > macOS Metadata in Archives… (#553), the setting that decides what
extracting an archive of any format does with its AppleDouble `._` files.
The replays below show the original TAR-specific setting from #494.
The
[macOS metadata contract](../../docs/apple-double.md) describes the
choices, and the
[capture documentation](../../docs/native-captures.md#run-and-inspect) lists
the scene's readiness record.

The scene runs in front of scene 88's `Field Notes.tar.gz`
([compressed TAR](../compressed-tar/README.md)), which stays open and
unchanged, in the light appearance at 1×. The native alert states the
system's default choice as active and makes it the default button:

| Platform | Available buttons | Default |
| --- | --- | --- |
| macOS | Apply to Files, Keep as ._ Files, Leave Out, Cancel | Apply to Files |
| Windows | Leave out, Keep as ._ files, Cancel (sentence case) | Leave out |
| Linux | Leave Out, Keep as ._ Files, Cancel | Leave Out |

The observer cancels the alert, so the choice stays, and the driver checks
that the TAR keeps its bytes.

## Native replays

The focused native replay built clean source `34ba69dc731ddf3084dfd0cf9ca46c25266db692` with Rust 1.100.1.
The manifest records the native dialog and the unchanged TAR snapshot.
[CI run](https://github.com/stokaro/arcforge/actions/runs/47568322442)
[Desktop and scale details](../split-zip-appledouble/README.md#native-replays)

| Platform | Capture | Size | What to verify |
| --- | --- | --- | --- |
| macOS 26 ARM64 | [AppKit sheet](aarch64-apple-darwin/01-choice.png) | 542 × 320 | All three choices are visible. Apply to Files is selected by default. |
| Windows Server 2025 x64 | [Win32 TaskDialog](x86_64-pc-windows-msvc/01-choice.png) | 352 × 284 | Leave out is the default action. Keep as ._ files and Cancel are visible. |
| Ubuntu 24.04 x64 | [GTK/libadwaita alert](x86_64-unknown-linux-gnu/01-choice.png) | 444 × 394 | Leave Out is the default action. Keep as ._ Files and Cancel are visible. |
