# CP850 filename fallback

ArcForge opens a legacy ZIP and initially displays `S¢ren.txt` with
provisional CP437. In Settings, choose **CP850 (DOS Latin 1)** under
**Archive filename fallback**. The Info pane displays `Søren.txt` and the
preview verifies the entry's original payload. The other entry, `café.txt`,
has a UTF-8 declaration.

| Platform | Capture | Area | Provenance |
| --- | --- | --- | --- |
| macOS 26 ARM64 | [PNG](macos-26-aarch64-apple-darwin/01-cp850-fallback.png) | 1280 × 884 with AppKit titlebar and toolbar | [JSON](macos-26-aarch64-apple-darwin/capture-provenance.json) |
| Windows x64 | [PNG](x86_64-pc-windows-msvc/01-cp850-fallback.png) | 1024 × 768 client area | [JSON](x86_64-pc-windows-msvc/capture-provenance.json) |
| Linux x64 | [PNG](x86_64-unknown-linux-gnu/01-cp850-fallback.png) | 1280 × 800 X11 client area | [JSON](x86_64-unknown-linux-gnu/capture-provenance.json) |

![CP850 selected in ArcForge on macOS 26](macos-26-aarch64-apple-darwin/01-cp850-fallback.png)

The [native CI run](https://github.com/stokaro/arcforge/actions/runs/46164851240)
used the clean checkout `a8d1143681f18e8869764f03431fb7f3d6a24fd2` with the same
content tree as the [implementation commit](https://github.com/stokaro/arcforge/tree/03547d16b0b6cc75a70e0a70cd17805f1ae7de9f).
All three captures use light mode at scale 1 with the production Glow
renderer and the developer capture feature. Settings overlaps the Name
column during the capture. The chosen codec, resolved name and checked preview
are visible together. macOS shows inactive toolbar chrome and partial
Modified text. Windows clips Kind text at the recorded width. The
[reference inventory](../../docs/reference/betterzip-6.md) tracks workspace
typography, layout and remaining visual differences.

## Reproduce

Materialize the [committed fixture](../../tests/fixtures/python-cp850.hex)
and open it in ArcForge. Its two original entry payloads and names were
checked with Python `zipfile` using `metadata_encoding="cp850"`.

```sh
python3 -c 'from pathlib import Path; Path("workspace-cp850.zip").write_bytes(bytes.fromhex(Path("tests/fixtures/python-cp850.hex").read_text()))'
```

Open Settings, choose CP850, then select `Søren.txt`. To repeat the native
capture, run `cargo xtask gui-capture --directory target/native-gui/cp850-review`
in a [supported desktop session](../../docs/native-captures.md). The harness
opens the real Settings window and clicks the picker and its CP850 option.
It waits for the worker to resolve the filename and verify the preview,
then checks the original name bytes and source ZIP checksum.
