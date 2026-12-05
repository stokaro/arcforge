# Open an archive inside another file

Scene 82 of the native capture sequence opens `Cover.png`, a file that starts
as a PNG image and holds a ZIP archive from byte 1,024. Detection finds the
ZIP, but the file does not start with an archive ArcForge would open by
default, so ArcForge does not choose (#53). The native alert asks a question
rather than reporting an error. Its text names the ZIP and the byte where it
starts, its details hold the interpretation `zip@1024`, and it offers Open as
ZIP first, then Open in Default App, because the platform lists an application
for the image. Nothing opens until the user chooses. The [contract](../../docs/zip-browser.md#open-as)
describes the alert and File > Open As….

The harness writes `Cover.png` as a PNG signature, zeros up to byte 1,024 and
then the bytes of `workspace-demo.zip`, which
`scripts/generate_ui_fixture.py --images` generates (SHA-256
`eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`).
`Cover.png` has SHA-256
`73387a20c4b22a6f5f02a9f612a2e4f38d339746e3e1fdc0d2efade990f94acc` on every
platform. Scene 82 starts from the empty window of scene 03. Its readiness
record holds the alert as the window received it: the question, the detail,
the two actions and the attached technical reason, with no document open and
no error bar.
The harness captures the alert and answers Cancel, which leaves the window
empty for scene 86. The
[capture documentation](../../docs/native-captures.md#run-and-inspect) lists
the readiness record of each scene.

All three platforms come from one CI run, 47432192990, on PR merge snapshot
`88a279419088650331df1a1ff7c5f8e48a6a61bc` at head `85169a5`, with no local
changes, built with the pinned Rust 1.100.1 toolchain, locked dependencies and
the `native-capture` debug build. That head differs from the PR #488 head
`32a3831` only in a Windows CI script and in the text of the alert for private
folders that a crashed session left, which no scene here shows. The scene is
in the light appearance at 1×. The PNGs are the unaltered artifact files;
their SHA-256 values match the run's `capture-run.json`.

| Scene | Capture | File |
| --- | --- | --- |
| 82 | Open As alert | `01-open-as-alert.png` |

## macOS 26

Apple Silicon with macOS 26.7.2 (25G332), GitHub image macos-26-arm64
20261130.0538.1. The helper set the runner desktop to 1600 × 1200 for the
session. The PNG is a 1280 × 800 capture of the native window by its
CoreGraphics window ID, with the window frame, the AppKit toolbar and the
attached 260 × 286 sheet, without the shadow. CoreGraphics identified the
sheet and its owner window.
[macOS 26 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15894986203)

| Scene | What to verify |
| --- | --- |
| [01 Open As](aarch64-apple-darwin/01-open-as-alert.png) | The window is titled Untitled and holds ArcForge's `NSAlert` sheet “Cover.png” has an archive inside it. The detail reads It can be read as the ZIP archive at byte 1,024. ArcForge does not choose, because the file does not start with an archive it would open by default. Open it as the one you expect. Open as ZIP is the default with the accent fill, followed by Open in Default App and Cancel, stacked. All text fits. The close button is dimmed while the sheet is open. Behind the dimmed window there is no error bar and no status bar. |

Reproduce in an interactive macOS desktop with `cargo xtask gui-capture --target aarch64-apple-darwin`.

## Windows Server 2025 x64

Build 26100.33828, GitHub image win25-vs2026 20261129.326.1, 96 DPI at 1×
scale, with Mesa 26.3.1 llvmpipe software OpenGL. The PNG is a 459 × 189
desktop copy (`CopyFromScreen`) of the foreground TaskDialog with its native
frame. UI Automation read each button's label and ID, and the observer pressed
the verified Cancel button.
[Windows x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895578754)

| Scene | What to verify |
| --- | --- |
| [01 Open As](x86_64-pc-windows-msvc/01-open-as-alert.png) | The caption reads ArcForge. The main instruction “Cover.png” has an archive inside it. has no icon, as a question, and the same detail follows. A collapsed See details holds the technical reason with `zip@1024`. Open as ZIP (with the default outline), Open in default app and Cancel share one row. |

Reproduce in an interactive Windows CI desktop with `cargo xtask gui-capture --target x86_64-pc-windows-msvc`.

## Linux x64

Ubuntu 24.04 x86-64, GitHub image ubuntu24 20261129.29.1, with Xvfb, Openbox
3.6.1, an isolated D-Bus, Mesa software OpenGL and the libadwaita 1.5 dialogs
of `arcforge-alert-gtk` (GTK 4.14). The PNG is a 549 × 214 X11 capture of the
dialog window. libadwaita draws its own decorations, so it has no Openbox
frame. The observer checked that the dialog was transient for the ArcForge
window and closed it with `WM_DELETE_WINDOW`, which ArcForge reads as Cancel.
[Linux x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895190646)

| Scene | What to verify |
| --- | --- |
| [01 Open As](x86_64-unknown-linux-gnu/01-open-as-alert.png) | The heading “Cover.png” has an archive inside it. sits over the centered detail and a collapsed Details expander, which holds the technical reason with `zip@1024`. Cancel, Open in Default App and Open as ZIP read from left to right, the last in the suggested style. |

```sh
scripts/run_linux_gui_capture.sh --gui-capture \
  --target x86_64-unknown-linux-gnu --directory /tmp/arcforge-open-as
```

Use a new output directory.

## Other targets in the same run

The Windows 11 ARM64 job captured the same dialog, but it was not in the
foreground, so its observer rendered the window with `PrintWindow`. That
image has a classic frame and access-key underlines and is not committed. The
Linux ARM64 dialog differs from x64 only in 13 antialiased pixels. The macOS
15 jobs on ARM64 and x86-64 also passed.
[Windows ARM64](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895121930) ·
[Linux ARM64](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15894056650) ·
[macOS 15 ARM64](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895022950) ·
[macOS 15 x86-64](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15894793916)

## Review against the design quality bar

Each platform shows its own alert: an AppKit sheet attached to the window, a
TaskDialog captioned ArcForge and a libadwaita message dialog transient for
the window. Open as ZIP is the default on macOS and Windows and the suggested
action on Linux, and Cancel is present everywhere. The text names the format
and the byte where it starts in words; the interpretation ID `zip@1024`, which
the CLI's `--open-as` takes, is under Details on Windows and Linux. The alert
is a question, so Windows shows no error icon and macOS draws no error bar
behind the sheet. Text is crisp at 1× and nothing is clipped. macOS uses title
case for the buttons, Windows sentence case and Linux the GNOME labels.

## Known gaps and defects

- The AppKit sheet has no icon and no Details control: the macOS alert path
  in `apps/arcforge/src/platform.rs` does not pass the alert's details to
  `show_alert`. Since the error bar no longer repeats the alert, the
  interpretation ID `zip@1024` and the technical reason are not visible
  anywhere on macOS. The ID matters for `arcforge-cli --open-as`; the
  buttons name each choice. Showing details in an accessory view is #504.
- Windows covers Windows Server 2025 at 96 DPI only, and Linux covers Openbox
  on X11 only.
