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

## Remaining platform checks

The same scene runs under `cargo xtask gui-capture` on macOS and the native
desktop capture job on Windows. The platform screenshots and their visual
review are pending.
