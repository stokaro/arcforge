# Exact split ZIP sizes in the compact Inspector

The replay opened `Field.z01` from the complete set in
[`split-zip-sets.hex`](../../../tests/fixtures/split-zip-sets.hex) through the
desktop's file picker. It selected Info with the Inspector set to 300
logical points wide. The original workspace frame includes the window
caption and controls. The app ran in light appearance at 1× app zoom and
1× display scale in a nested Wayland session. The client was configured
at 1040 × 700. Both workspaces used a 1440 × 900 nested display within
a 1600 × 1000-pixel capture.

The replay checked the release archive checksum, the package source and
target, and the executable bytes before and after the replay. It also
checked that the complete and incomplete fixture sets kept their original
bytes. The package was built from `81c1fb039b30a335d2b93e9a5d581f4ad379a98f` for
`x86_64-unknown-linux-gnu`. [Package run](https://github.com/stokaro/arcforge/actions/runs/48102630267)

| Desktop | Original frame | Observed exact sizes in bytes |
| --- | --- | --- |
| GNOME Shell 46.0 on Ubuntu 24.04.5 | [Workspace](gnome-wayland.png) · [Capture and replay log](https://github.com/stokaro/arcforge/actions/runs/48115428091/artifacts/16193460434) | 65,536 · 65,512 · 1,046 · 132,094 total |
| KDE Plasma 6.6.7 on Ubuntu 26.04.1 | [Workspace](plasma-wayland.png) · [Capture and replay log](https://github.com/stokaro/arcforge/actions/runs/48115428091/artifacts/16192949946) | 65,536 · 65,512 · 1,046 · 132,094 total |

The two longest values continue on a second line. All three filenames,
their byte counts, and the total are visible together. The
[previous GNOME replay](https://github.com/stokaro/arcforge/blob/21f07ccd3055e8aa7760a85e784909efd897761b/screenshots/workspace-native-states/gnome-wayland/10-split-zip-read-only.png)
at the same width shows ellipses in place of the first and combined exact
byte counts.

## macOS native window

Scene 95 opened the same `Field.z01` and set the Inspector to 300 logical
points. The original 1280 × 800 frame has the AppKit toolbar and caption
controls at 1× app zoom and 1× display scale in Light appearance. The
first volume wraps to a second visual line. The four exact byte counts
are visible, and the read-only message appears once.
[Original frame](macos-26-arm64.png) · [Capture provenance](macos-26-arm64.json)

The capture build used `ab2798c3daf014a0636c0d6768998ea53c538ef2` on macOS
26.7.2 ARM64. The driver verified that the split fixture kept its original
bytes before starting the separate Outline scroll check. The compact scene
completed and its original hashes match the artifact. The job later failed
when the Outline scroll check did not report frame 10.
[Native artifact](https://github.com/stokaro/arcforge/actions/runs/48134995029/artifacts/16200399065)

### Inspector width restored between scenes

The integrated macOS 26.7.2 ARM64 run at `9b4ff3e9` recorded the same
300-point Split ZIP frame byte for byte. The later Finder metadata scene
returned to 422.40625 points. The narrow dark metadata scene reached 280
points, then the AppleDouble file scene returned to 422.40625 points.
The separate native Outline scroll check reported presentation for
all 19 scroll events in the same completed job.
[Narrow dark frame](macos-26-metadata-narrow-dark.png) ·
[Measured scene widths](macos-26-inspector-widths.json) ·
[Original native capture artifact](https://github.com/stokaro/arcforge/actions/runs/48143626493/artifacts/16207619624)

## Windows native windows

Scene 95 on Windows 11 ARM64 (build 26200.9974) measured the Inspector
at 300 logical points. The original 962 × 641 frame includes the native
window chrome at 96 DPI, 1× app zoom, and Light appearance. The first
volume wraps, and all four exact byte counts and the single read-only
message are visible. The composed frame and the client measurement
match the hashes from the completed capture.
[Original frame](windows-11-arm64.png) · [Capture provenance](windows-11-arm64.json) ·
[Native artifact](https://github.com/stokaro/arcforge/actions/runs/48134995029/artifacts/16205575544)

The Windows Server 2025 x64 replay (build 26100.33828) completed on the
same source. The original 962 × 641 frame shows the same four byte counts
with the Inspector measured at 300 logical points, at 96 DPI, 1× app
zoom, and Light appearance.
[Original frame](windows-server-2025-x64.png) · [Capture provenance](windows-server-2025-x64.json) ·
[Native artifact](https://github.com/stokaro/arcforge/actions/runs/48134995029/artifacts/16204462950)
