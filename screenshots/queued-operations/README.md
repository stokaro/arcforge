# Two operations at once

Since #46 testing, extracting, converting and writing a new archive run
beside the archive window, as queued operations with threads of their own. Scene 120 of the native
capture shows two of them running at once: an extraction of the demo
archive moved to the background and a test of the same archive. The status
bar has the spinner and **2 Operations…**, which opens Activity; its tooltip
lists each operation with its state. The window's own worker is free, so
the list, the inspector and the previews still answer.

The scene comes after scene 113. It extracts everything from
`workspace-demo.zip` into a new folder under `operations` beside the
fixture, moves that extraction to the background as extracting again does,
and starts Test Archive. A gate of the native-capture build holds both jobs
before they read anything, so they stay in the Running state with no
measured progress ("Running…"). Scene 37 stops both before it starts; the
held extraction writes nothing.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| Two operations | [PNG](macos-26-aarch64-apple-darwin/120-two-operations-native-window.png) | [PNG](x86_64-pc-windows-msvc/120-two-operations.png) | [PNG](x86_64-unknown-linux-gnu/120-two-operations.png) |

![Two operations in the status bar on macOS 26](macos-26-aarch64-apple-darwin/120-two-operations-native-window.png)

![Two operations in the status bar on Windows](x86_64-pc-windows-msvc/120-two-operations.png)

![Two operations in the status bar on Linux](x86_64-unknown-linux-gnu/120-two-operations.png)

## How they were taken

The native GUI jobs of CI run 49015193316 took them from commit
`5d15a7221`, with the `ci-screenshots` label, in light appearance at a
scale of 1. The later fixes of the pull request change how Stop and memory
questions reach an operation, not what this scene shows.

- macOS 26 ARM64 (`macos-26-aarch64-apple-darwin`): the window with its
  AppKit chrome, captured by window ID, 1280 x 800, eframe on Metal.
- Windows x64 (`x86_64-pc-windows-msvc`): the client area through
  `egui::Context::request_screenshot`, 960 x 640, eframe on Glow.
- Linux x64 (`x86_64-unknown-linux-gnu`): the client area through
  `egui::Context::request_screenshot`, 1280 x 800, eframe on Glow under
  Openbox.

Each capture's record holds the operations the status bar listed, the
button's text, the status line and that the worker was idle; the xtask
validator checked them before the picture was kept: "2 Operations…",
`Extract “workspace-demo.zip” · Running…` and
`Test “workspace-demo.zip” · Running…`, and "Testing “workspace-demo.zip”…".

## Review

The spinner, the button and the line sit at the left of the status bar,
before the counts of pending changes, in the system font at the status
bar's size, as the single operation's Stop and line do. The status bar is
the window's own content on every platform; no platform control shows
background work there, so it is drawn, as the rest of the status bar is.
The Activity window that the button opens is a native window; its list of
running operations has no capture yet, which is a known gap
([#833](https://github.com/stokaro/arcforge/issues/833)).
