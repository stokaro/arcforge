# CAB in New Archive

New Archive opens the native destination panel for the synthetic `Agenda.txt`
fixture. The images show the default ZIP choice with the format control closed.
Each readiness record lists `CAB archive` with the `.cab` extension. On macOS
the AppKit observer also reads `CAB archive (.cab)` from the actual pop-up.

These are unmodified native window captures from commit
`8829f407faf21cf505d3c90f6578f9c4b71f651f`, run
[48963151725](https://github.com/stokaro/arcforge/actions/runs/48963151725).
The [provenance](capture-provenance.json) records the source scene, frame hashes
and scale. All captures use light appearance at 1×.

| Platform | Native window | Capture and packaged CAB evidence |
| --- | --- | --- |
| macOS 26.7.3 ARM64 | [AppKit Save sheet over its owner](macos-26-aarch64-apple-darwin/01-create-archive.png) | [Scene 56 and AppKit control record](https://github.com/stokaro/arcforge/actions/runs/48963151725/artifacts/16612855943) |
| Windows 11 ARM64 (build 26200.9974) | [IFileSaveDialog](aarch64-pc-windows-msvc/01-create-archive.png) | [Scene 56](https://github.com/stokaro/arcforge/actions/runs/48963151725/artifacts/16613575674), [packaged CAB output read by 7-Zip](https://github.com/stokaro/arcforge/actions/runs/48963151725/artifacts/16613455491) |
| Ubuntu 24.04 x64 (Openbox/Xvfb) | [GTK portal dialog](x86_64-unknown-linux-gnu/01-create-archive.png) | [Scene 56](https://github.com/stokaro/arcforge/actions/runs/48963151725/artifacts/16612369047), [packaged CAB output read by 7-Zip](https://github.com/stokaro/arcforge/actions/runs/48963151725/artifacts/16612683930) |

Run `cargo xtask gui-capture --target TARGET --directory NEW_DIRECTORY` in
the matching native session and inspect `56-new-archive-format`. On Linux,
use the [owned X11 capture launcher](../../docs/native-captures.md). The capture
cancels the native panel. The separate `cab/packaged-inputs/create` case
checks CAB creation and payload readback with an independent reader.
