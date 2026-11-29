# Native unsaved-change alerts and destination paths

Six original ArcForge captures for
[#138](https://github.com/stokaro/arcforge/issues/138) and
[#159](https://github.com/stokaro/arcforge/issues/159), implemented with the
storage-full coverage in [PR #168](https://github.com/stokaro/arcforge/pull/168).
The [verification record](../../docs/verification/extraction-paths-and-native-alerts.md)
contains source-bound tests, native results and corrective history.

## Published coverage

| Platform | Native alert | Extraction options | Capture source |
| --- | --- | --- | --- |
| Windows x86-64 | 446 × 148, actual TaskDialog window | 1024 × 768 client frame, without OS chrome | `88678df1984f164bbde5ee792e536d5b86fe2f67` |
| Linux x86-64 | 560 × 253, native GTK window with client-side decoration | 1280 × 800 client frame, without OS chrome | `88678df1984f164bbde5ee792e536d5b86fe2f67` |
| macOS 26 ARM64 | 1280 × 884, AppKit sheet in the native application window | 1280 × 884, native application window | `9fa371bc1c14a06f9dee37c7cf949d01d1826344` |

Windows and Linux come from successful native jobs in
[run 46251841962, attempt 1](https://github.com/stokaro/arcforge/actions/runs/46251841962).
Their downloaded artifact digests match the reported SHA-256 values.
The macOS images retain their original source and
[run 46248758164, attempt 1](https://github.com/stokaro/arcforge/actions/runs/46248758164).
They are not relabelled as captures of the corrective build.

All six images were inspected at native size and copied unchanged. Image
hashes, dimensions and metadata match their producer manifests; downloaded
fixture bytes match the recorded hash. The latest workflow completed
successfully: all ten jobs passed, including all seven native capture jobs
and the complete release-bundle verification.

## Windows x86-64

### Unsaved changes

The actual Windows TaskDialog shows **Save**, **Don't Save** and **Cancel**.
The question and all buttons are legible without clipping. Capture uses
`CopyFromScreen` from the interactive desktop with verified ownership,
foreground state and bounds. The observed Button controls have IDs 0; the
helper verifies their three distinct owned handles, labels and process IDs.
`BM_CLICK` on the verified Cancel control closes the dialog.

![Native Windows unsaved-changes alert with Save, Don't Save and Cancel](x86_64-pc-windows-msvc/06-discard-prompt-native-window.png)

### Extraction destination

The **Where** row visibly uses single backslashes in
`\extract-into\Projects`, and **Directly in “Projects”** is selected.
An earlier CI-generated prefix contains forward separators; this image does
not claim that the path has been normalized to all backslashes. The left
ellipsis is intentional abbreviation of the long parent path. This is the
actual application client frame, excluding the Windows title bar and frame.

![Windows extraction options with single backslashes in the native destination suffix](x86_64-pc-windows-msvc/client/35-extract-options.png)

## Linux x86-64

### Unsaved changes

The native GTK question shows **Cancel**, **Save** and **Don't Save** without
clipping. It is the verified direct zenity question child of ArcForge. This
window has client-side decoration and no visible server frame: its recorded
client and captured frame bounds are equal, frame extents are zero, GTK
extents are absent and Motif hints disable server decorations. No border or
other platform's chrome was added. `WM_DELETE_WINDOW` cancellation was
followed by observed destruction of this window.

![Native Linux GTK unsaved-changes question with Cancel, Save and Don't Save](x86_64-unknown-linux-gnu/06-discard-prompt-native-window.png)

### Extraction destination

The native application's client frame shows the destination row, the
**Directly in “Projects”** choice and the extraction controls. The path and
controls are readable. This client image excludes the X11 window-manager
frame; the separate alert image above captures the actual GTK window.

![Linux extraction options with a readable destination and Directly in placement](x86_64-unknown-linux-gnu/client/35-extract-options.png)

## macOS 26 ARM64

### Unsaved changes

Close Archive with one staged rename and one staged deletion. The owned
AppKit sheet shows **Save**, **Don't Save** and **Cancel**, with readable text
and all actions visible. The native title bar, toolbar and dimmed workspace
remain visible. The harness selects Cancel; the next scene retains both edits.

![Native macOS unsaved-changes alert with Save, Don't Save and Cancel](macos-26-aarch64-apple-darwin/06-discard-prompt-native-window.png)

### Extraction destination

Select `Documents/`, open Extract and choose the existing `Projects` folder.
The existing extraction-options surface is shown inside the real native
application window. The **Where** row, **Directly in “Projects”** placement,
conflict choices and Cancel/Extract actions are readable. The long parent
path is intentionally abbreviated to fit the row.

![macOS extraction options showing the destination and Directly in placement](macos-26-aarch64-apple-darwin/35-extract-options-native-window.png)

## Provenance

All platforms use clean source, a debug `native-capture` build and the
production Glow backend, with light theme and scale 1.0. These images are
separate from release-bundle verification. The shared original fixture is
`workspace-demo.zip`, generated by `scripts/generate_ui_fixture.py --images`,
with SHA-256
`eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`.
Each producer confirms the fixture remained unchanged after capture.

| Platform | Recorded environment | Artifact |
| --- | --- | --- |
| Windows x86-64 | GitHub image `win25-vs2026`; NT build `10.0.26100.33828`; Mesa 26.3.1 llvmpipe CI WGL driver; 96 DPI | `15306074835`, run 46251841962 |
| Linux x86-64 | GitHub image `ubuntu24`; kernel `7.0.0-1020-azure`; Xvfb X11, Openbox, isolated D-Bus and Mesa software OpenGL | `15306606375`, run 46251841962 |
| macOS 26 ARM64 | macOS 26.7.2, build 25G332; GitHub-hosted native desktop; 1600 × 1200 display mode | `native-gui-macos-26-aarch64-apple-darwin`, run 46248758164 |

The Windows/Linux capture source has tree
`a7846fd3e5da7aedc86b0f0725ba6f08c6246c8b`. The exact build command, source,
runtime, binary hashes, image and metadata hashes, fixture checks, ownership
and post-cancel evidence are retained by platform:

| Platform | Publication provenance | Original producer manifest |
| --- | --- | --- |
| Windows | [capture-provenance.json](x86_64-pc-windows-msvc/capture-provenance.json) | [capture-run.json](x86_64-pc-windows-msvc/capture-run.json) |
| Linux | [capture-provenance.json](x86_64-unknown-linux-gnu/capture-provenance.json) | [capture-run.json](x86_64-unknown-linux-gnu/capture-run.json) |
| macOS | [capture-provenance.json](macos-26-aarch64-apple-darwin/capture-provenance.json) | [capture-run.json](macos-26-aarch64-apple-darwin/capture-run.json) |

Producer manifests are copied unchanged and also describe scenes available
only in the full artifacts. Metadata for the published scenes is retained
under each platform's `client/` directory. After Cancel, the macOS Save-panel
scene and the Windows/Linux Save-collision scene retain the same archive
snapshot with one rename and one deletion staged. The intentional
Save-collision error leaves those edits intact.

| Original image | SHA-256 |
| --- | --- |
| Windows `06-discard-prompt-native-window.png` | `003c85b4b3d2c147e5563b47cb1e89922251a291c357cabaf812cd5b19d7ec0f` |
| Windows `client/35-extract-options.png` | `4f68b63e6a2314e86acc8dba3161ef140044e6fbe8739454c7a7fef99ccca192` |
| Linux `06-discard-prompt-native-window.png` | `276903873f76e50b3370c0f68d50724fdc4461814a5d915321ea2da76cc4f8f4` |
| Linux `client/35-extract-options.png` | `f3f07d566942e4470205a2a21b0336dc06d4bc4f9ff280f026cf0d2f5dc625ec` |
| macOS `06-discard-prompt-native-window.png` | `1c535e4a803aaf4be1379daa5bc3567a76a8139170a7164248ccd7457bc53685` |
| macOS `35-extract-options-native-window.png` | `a120e8ea0a5f8e8feeb7ebcae8c1b3d8634b461e0fa9ecd1dc3120902c8eaf6c` |

### Retained failure diagnostics

Small original [Windows stderr](diagnostics/windows-x86_64-scene06.stderr.log)
and [Linux stderr](diagnostics/linux-x86_64-scene06.stderr.log) from diagnostic
run 46249790058 retain the button-discovery failure and native-dialog type
rejection. The Windows log records the labels and ID 0 values; the Linux
stderr does not itself enumerate EWMH types. Both came from clean source
`10f4916787c900dac1e249d759d7058e7b97bd05`.
Their [provenance](diagnostics/capture-provenance.json) preserves artifact IDs,
available artifact digests and exact log hashes. Original bytes and line
endings are preserved; full artifact ZIPs are not committed.

## Reproduce

Use the pinned toolchain on each native desktop and follow
[native capture setup](../../docs/native-captures.md). Choose a new output
directory, adding `--target TARGET` when required:

```sh
cargo xtask gui-capture --directory target/native-gui/alerts-and-paths
```

Scene 06 waits for the owned native alert, captures it and cancels it. The
subsequent scene verifies retained edits. Scene 35 waits for extraction
options with the chosen destination. The recorded native runner builds are
the tested OS scope; these captures do not establish Windows 10 consumer
compatibility or a Wayland desktop session.
