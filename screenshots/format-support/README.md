# Format support records in the inspector

`Download.zip` is the demo archive cut off before its central directory.
Scan for Entries lists it read-only from its local headers. The inspector's Info
tab then shows the format support record for the open variant
(`zip-recovered`). The Implementation card gives the provider's route,
"Native Rust, bundled". Below it, the record explains why saving is off. Both
come from `arcforge_core::archive::support`, the same records that
`arcforge formats`, `doctor` and `docs/formats.md` use (#42).

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| A scanned archive's Info tab with its implementation and the reason saving is off | [PNG](macos-26-aarch64-apple-darwin/01-scanned-archive-info.png) | [PNG](x86_64-pc-windows-msvc/01-scanned-archive-info.png) | [PNG](x86_64-unknown-linux-gnu/01-scanned-archive-info.png) |

![The scanned archive's Info tab on macOS 26](macos-26-aarch64-apple-darwin/01-scanned-archive-info.png)

## Capture details

The images come from
[native CI run 46978972885](https://github.com/stokaro/arcforge/actions/runs/46978972885),
attempt 1. That run built `077b20eb2f7e`, GitHub's merge checkout of PR #368 head
[`ffc2c703c24c`](https://github.com/stokaro/arcforge/tree/ffc2c703c24c01f788d1a06a58f38251f5cf9c4d)
into `main` at `6debea0a428e`. Every leg of the run passed. The capture
build uses the production Glow renderer with the development-only
`native-capture` feature. Each image is in light mode at scale 1.

| Platform | Rendered area | Provenance |
| --- | --- | --- |
| macOS 26 ARM64 | 1280 × 800, the AppKit window with its titlebar, toolbar and inspector tabs | [JSON](macos-26-aarch64-apple-darwin/capture-provenance.json) |
| Windows x64 | 960 × 671 client area | [JSON](x86_64-pc-windows-msvc/capture-provenance.json) |
| Linux x64 | 1280 × 800 X11 client area | [JSON](x86_64-unknown-linux-gnu/capture-provenance.json) |

Scene 65 follows scene 45, whose open-failure alert the harness cancels. It
runs the scan that the alert's Scan for Entries runs on the same file and
chooses the inspector's Info tab. Its validator requires the `zip-scan` provider,
the `zip-recovered` format, the Implementation value "Native Rust, bundled" and
a reason saying that saving is not supported. The fixture is cut from the
generated demo archive; its SHA-256 is in each provenance record.

## Review

Each image was inspected at native size.

- The Info tab keeps its five-row metadata card. The Implementation card sits
  below it. For a selected file, the checksum bar comes between the two, so
  a short inspector still shows CRC32 without scrolling.
- The reason text repeats the card's "Save copy: Unavailable" and adds why:
  a recovered listing has unconfirmed metadata.
- Known differences, all from before this change:
  - The scan's recovery notice uses the error color in the status bar, and
    the inspector repeats it.
  - The Windows window is narrower, so the inspector text wraps more.
  - The Linux Files pane lists the runner's home folders.

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/format-support` in a
[supported desktop session](../../docs/native-captures.md). Scene 65 of the full
sequence produces these images.
