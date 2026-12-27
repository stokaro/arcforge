# Choosing the base of a delta WIM

Open `Update.wim` without its base. The document opens with two entries whose
contents are in another WIM. **Choose File…** opens the system file panel.
**Cancel** keeps the available entries open. Info offers the choice again.

The capture uses the `delta.wim` record in
[the everyday corpus](../../tests/fixtures/everyday-corpus.txt). The
[fixture builder](../../xtask/src/gui_capture/storage.rs) decodes the hex,
decompresses the zlib stream, and writes only `Update.wim`. Scene
`190-missing-base-wim` waits for the native alert. The check requires the
open document, the expected filename, the count of two files, the explanation
of how to return through Info, and the platform's file selection action.
The driver then dismisses the alert before continuing.

## macOS

![ArcForge with the native base WIM sheet on macOS](aarch64-apple-darwin/01-choose-base.png)

- [macOS 26 ARM64 job](https://github.com/stokaro/arcforge/actions/runs/52151646590/job/161263728575)
  on the clean PR merge commit `c8aa3dc2aaed1042dcdcdc9742796c4f863a9acf`,
  with head `0023b2d23`. Light appearance, 1600 × 1200 display, 1× and 100% UI zoom.
- The debug capture build uses the `native-capture` feature. Run
  `cargo xtask gui-capture --target aarch64-apple-darwin --directory /tmp/arcforge-wim-scenes`
  on an isolated macOS desktop with screen recording access.
- The 1280 × 800 window includes native chrome and the focused AppKit sheet.
  The capture uses `screencapture -x -o -l` without the shadow.
  The title wraps above a legible explanation. Cancel and the blue Choose
  File… button fit on one row. The dimmed toolbar, file list and inspector
  still identify the open WIM behind the sheet. No row or pane overlaps it.
  This scene covers the prompt at 1×. It does not check a Retina display,
  the packaged app or the contents of the system file panel.

## Linux

![Native Linux dialog offering to choose the base WIM](x86_64-unknown-linux-gnu/01-choose-base.png)

- Clean [source 0023b2d23](https://github.com/stokaro/arcforge/commit/0023b2d2319cc2fb3cc454f0ed083558d14e3833), Debian trixie x86-64, light appearance, 1× and 100% UI zoom.
- Xvfb 1600 × 1000 with Openbox, GTK and libadwaita. The workspace client was
  1280 × 800. The PNG is the entire focused 310 × 343 native alert with
  client-side decorations, captured with X11 after its bounds stabilized.
- The title and the explanation fit. The blue primary action and Cancel
  have separate full-width rows with complete labels. The dialog capture
  does not show the workspace toolbar, file rows or inspector.
- The entire native capture run passed. The driver closed the alert with
  the window manager. This picture does not demonstrate selecting a base.

```sh
GSK_RENDERER=cairo bash scripts/run_linux_gui_capture.sh \
  --target x86_64-unknown-linux-gnu --directory /tmp/arcforge-wim-scenes
```

## Windows

![The native Windows dialog for the base WIM](aarch64-pc-windows-msvc/01-choose-base.png)

- [Windows 11 ARM64 job](https://github.com/stokaro/arcforge/actions/runs/52153861599/job/161271863101)
  on the clean PR merge commit `ee98cbf999b31028fcd0a3452ab6555767d932ff`.
  Its tree matches head `2b185e973`. Light appearance, 96 dpi, 1× and 100% UI zoom.
- On the isolated CI desktop, build with
  `cargo build --locked --target aarch64-pc-windows-msvc -p arcforge --features native-capture`,
  prepare the CI driver and run
  `./scripts/run_windows_native_desktop.ps1 -Check Capture -Output "$env:RUNNER_TEMP/Reports"`
  with `TARGET=aarch64-pc-windows-msvc`.
- The observer copied the complete 352 × 194 task dialog from the
  screen, including the native title bar. The heading names the WIM
  document and the two files. The explanation wraps above the
  buttons. **Choose file…** has keyboard focus and both labels fit. This
  frame excludes the workspace toolbar, file rows and inspector.
- The capture step passed. The observer verified that the application
  owned the dialog, checked button IDs 100 and 2, pressed **Cancel** and
  confirmed dismissal. Choosing a file in the next panel is outside this scene.
