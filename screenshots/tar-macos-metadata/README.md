# macOS metadata in TAR

Scene 100 of the native capture sequence shows File > macOS Metadata in
TAR… (#494), the setting that decides what extracting a TAR made by macOS
tar does with its AppleDouble `._` members. The
[TAR contract](../../docs/tar.md#macos-metadata-appledouble) describes the
choices, and the
[capture documentation](../../docs/native-captures.md#run-and-inspect) lists
the scene's readiness record.

The scene runs in front of scene 88's `Field Notes.tar.gz`
([compressed TAR](../compressed-tar/README.md)), which stays open and
unchanged, in the light appearance at 1×. The native alert states the
system's default choice as active and makes it the default button:

| Platform | Buttons, left to right as the platform orders them | Default |
| --- | --- | --- |
| macOS | Apply to Files, Keep as ._ Files, Leave Out, Cancel | Apply to Files |
| Windows | Leave out, Keep as ._ files, Cancel (sentence case) | Leave out |
| Linux | Leave Out, Keep as ._ Files, Cancel | Leave Out |

The observer cancels the alert, so the choice stays, and the driver checks
that the TAR keeps its bytes.

## Status

Pending CI capture. No PNG is committed yet: the scene was added on branch
`feat/appledouble-setting-494`, and its captures come from the next
`native-capture` CI run on macOS, Windows and Linux. Until then every
platform is unverified. The expected files are:

| Platform | File |
| --- | --- |
| macOS 26 | `aarch64-apple-darwin/01-choice.png` |
| Windows | `x86_64-pc-windows-msvc/01-choice.png` |
| Linux | `x86_64-unknown-linux-gnu/01-choice.png` |
