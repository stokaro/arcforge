# Zstandard level and dictionary

[Zstandard streams](../../docs/streams.md#zstandard-dictionaries) · [#929](https://github.com/stokaro/arcforge/issues/929)

| Desktop | 01 · Choose a compression level | 02 · A frame needs a dictionary |
| --- | --- | --- |
| macOS | [![AppKit offers three levels](macos/01-level.png)](macos/01-level.png) | [![Choose File is the default in the sheet](macos/02-dictionary.png)](macos/02-dictionary.png) |
| Windows | [![TaskDialog offers three levels](windows/01-level.png)](windows/01-level.png) | [![Choose file has keyboard focus](windows/02-dictionary.png)](windows/02-dictionary.png) |
| Linux | [![Level 1 is the suggested GTK action](linux/01-level.png)](linux/01-level.png) | [![GTK offers Choose File and Show in Folder](linux/02-dictionary.png)](linux/02-dictionary.png) |

### What the checks establish

1. The New Archive flow offers levels 1, 2 and 3. Return selected Level 1 on
   all three desktops. The second presentation ended with Escape and Cancel.
2. Opening `Meeting notes.txt.zst` without its dictionary requests dictionary
   1067990964. The number identifies the required data. Return chose
   the file picker action. Escape on the next presentation canceled the
   request. The test stops at that action. The separate workspace test
   supplies a wrong file, retries and supplies the matching dictionary.

The labels fit in all six captures. Each desktop places the default where
its standard dialog puts it. The Mac sheet uses a vertical button stack,
Windows uses a horizontal row and GTK shows the suggested action on the
right. The workspace behind
the dialog is a separate synthetic document. Its selected row varies
with platform spacing.

### Source and desktops

The [build](https://github.com/stokaro/arcforge/actions/runs/50921216783)
at `b090e4dec523041c5f777d348c5c10680ef00ab7` used application sources from
`d0a859a991165499ccd706813ddb3e8e3b49de11`. The only additional build input was the probe
workflow. Each replay reused that binary and its matching test inventory.
The images are the unmodified PNGs from the light desktop, including the
native window frame.

| System and backend | Surface | Replay |
| --- | --- | --- |
| macOS 26.7.3 ARM64, AppKit | 1×, 1024 × 674 window on a 1024 × 768 display, screen rectangle from Accessibility | [macOS](https://github.com/stokaro/arcforge/actions/runs/50922855215/job/157195636813) |
| Windows 11 Enterprise 10.0.26200 ARM64, TaskDialog | 100%, 994 × 697 extended frame bounds, desktop pixels | [Windows](https://github.com/stokaro/arcforge/actions/runs/50926623211/job/157208234644) |
| Ubuntu 24.04.5 x86-64, GTK 4.14.5 and libadwaita 1.5.0, Openbox on X11 | 96 DPI, 1280 × 800 client, full 1600 × 1000 Xvfb screen | [Linux](https://github.com/stokaro/arcforge/actions/runs/50922855215/job/157195636543) |

### Reproduce

Use a fresh `stage` on a disposable desktop. Set `ARCFORGE_ALERT_INVENTORY`
to its absolute `alerts.jsonl` path while running the tests. The
[build steps](https://github.com/stokaro/arcforge/blob/b090e4dec523041c5f777d348c5c10680ef00ab7/.github/workflows/probe-zstd-alerts.yml)
record the target-specific prerequisites and binary locations.

```sh
cargo test --locked --target "$TARGET" -p arcforge-ui-egui --lib -- zstd_native_ --test-threads=1
cargo build --locked --target "$TARGET" -p arcforge --features native-capture
```

On Linux add `-p arcforge-alert-gtk` and qualify the feature as
`arcforge/native-capture`. Put the desktop binary and any platform helper
in `stage`. Run `python3 scripts/check_zstd_dialogs.py prepare stage`.
The [fixture script](../../scripts/check_zstd_dialogs.py) checks the real
alert records and creates `Workshop.zip` with twelve short text files.
It never invents an alert. The development presenter opens the ZIP, waits
for selection and presents each question twice.

- [Mac](../../scripts/capture_macos_zstd.swift) waits for the sheet and
  checks visible button names before capturing the workspace.
- [Windows](../../scripts/capture_windows_zstd.ps1) runs only on a disposable
  GitHub-hosted desktop. It waits for the archive window, selects a row and
  captures the foreground dialog owned by ArcForge.
- [Linux](../../scripts/capture_linux_zstd.py) waits for an accessible row
  and the active GTK alert, then checks the exposed actions.

The [Mac and Linux replay](https://github.com/stokaro/arcforge/blob/15907c7769efab0a22ad4c36d5afdf4552a4acc6/.github/workflows/probe-zstd-alerts.yml)
and [Windows replay](https://github.com/stokaro/arcforge/blob/2281f933b68366086f8c8888cebc0b017d206136/.github/workflows/probe-zstd-alerts.yml)
include the exact driver commands. Run
`python3 scripts/check_zstd_dialogs.py check stage` after the driver to
verify both default responses, both cancellations, both frames and the
original archive digest.
