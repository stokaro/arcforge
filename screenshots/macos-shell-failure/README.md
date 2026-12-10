# macOS window after a failed AppKit attach

When the AppKit shell cannot attach to the window (#664), ArcForge keeps
the window. It shows one warning alert with **OK** and **Quit ArcForge**,
draws the same menu bar and toolbar that Windows and Linux use below the
title bar, paints the side panes itself, and adds a line with the reason
to Copy Diagnostics.

| Desktop | Alert | After OK | Help menu | Original evidence |
| --- | --- | --- | --- | --- |
| macOS 15.8.2 ARM64, light, 1× | [Alert](macos-15/01-alert.png) | [Drawn menu bar](macos-15/02-drawn-menu-bar.png) | [Help](macos-15/03-help-menu.png) | [Artifact](https://github.com/stokaro/arcforge/actions/runs/48567730467/artifacts/16416178518) |
| macOS 26.7.2 ARM64, light, 1× | [Alert](macos-26/01-alert.png) | [Drawn menu bar](macos-26/02-drawn-menu-bar.png) | [Help](macos-26/03-help-menu.png) | [Artifact](https://github.com/stokaro/arcforge/actions/runs/48567730467/artifacts/16416447338) |

Each frame is the ArcForge window with its native title bar and the
native alert, cut from the display with 8 points of margin: 1024 × 697
pixels on macOS 15 and 1024 × 690 on macOS 26. The alert is the AppKit
alert; macOS 26 stacks its buttons.

The capture build reads `ARCFORGE_CAPTURE_SHELL_FAILURE` and reports the
attach as failed with the reason the shell gives when it cannot find its
window. [`scripts/probe_macos_shell_failure.swift`](../../scripts/probe_macos_shell_failure.swift)
opens `ShellFailure.zip`, which the job writes with Python's `zipfile`
(`Documents/readme.txt` and `notes.txt`), waits for the alert, answers OK,
opens Help in the drawn menu bar, chooses Copy Diagnostics and reads the
clipboard. It answers OK with the pointer, which also brings the
unbundled binary forward. When text recognition misses the two-letter
label, as in an earlier macOS 26 run, it presses OK through
accessibility instead. Both copied reports contain:

```text
Menus: drawn
Native shell: unavailable (the AppKit window containing the desktop view was not found)
```

Run 48567730467 built probe commit
[`4e3c76a2`](https://github.com/stokaro/arcforge/commit/4e3c76a2fd284593441734a1302270609b15f96c) with
`cargo build --locked -p arcforge --features native-capture --target aarch64-apple-darwin`
on the GitHub-hosted `macos-15` and `macos-26` images. The probe branch
was deleted after the run. The unit test
`a_failed_native_shell_attach_is_reported_once_and_keeps_drawn_menus`
checks the single alert, both answers, the menu bar below the title bar,
the painted panes and the diagnostics line without a desktop.

Review at native size: the alert text and both buttons are crisp and
complete, the drawn menu bar is readable below the traffic lights, and
the Files pane, Inspector and checksum strip are painted in the light
colors. The drawn toolbar keeps its macOS layout but no longer reserves
space for the window controls. Earlier runs of the same probe showed the
two defects fixed on this branch: the title bar covered the drawn menu
bar, and the side panes stayed transparent and showed black.

The failure is macOS-only. Windows and Linux always use the drawn menu
bar, so there is nothing to capture there.

Not verified: a failure that happens on its own rather than by
injection, and what VoiceOver says for the alert.
