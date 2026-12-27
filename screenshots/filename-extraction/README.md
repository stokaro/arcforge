# Choosing an encoding after extraction

When a ZIP does not declare the encoding of a filename, ArcForge can finish
extracting the files before asking the user to review that name. **Choose
Encoding…** opens the filename review for the archive. **Done** dismisses the
report. The files already on disk keep their names.

## Reproduce the report

Scene `191-extract-guessed-name` uses
[`python-cp850.hex`](../../tests/fixtures/python-cp850.hex). The
[fixture builder](../../xtask/src/gui_capture/storage.rs) sets the origin of
the first entry to DOS in the central directory and writes `Postcards.zip`.
On Linux a Unix ZIP would preserve the original bytes instead. The second
name has a UTF-8 declaration.

The native driver extracts both files into a new folder. It checks the
contents of `S¢ren.txt` and `café.txt`, the reported choice of CP437 for
one name, the default button, and both actions. It then dismisses the
report and checks that the ZIP has not changed. The capture shows the
report. The UI test `an_extraction_asks_nothing_about_names_and_offers_another_encoding`
also checks that the button opens the filename review.

## Linux

![The native extraction report with the encoding choice on Linux](x86_64-unknown-linux-gnu/01-choose-encoding.png)

- [Clean source 2c2a4a33f](https://github.com/stokaro/arcforge/commit/2c2a4a33f75d353e877d09ca6c6db5ef2967b677), Debian trixie x86-64, light appearance at 1× and 100% UI zoom.
- Xvfb 1600 × 1000, Openbox, GTK and libadwaita. The PNG is the entire
  focused 310 × 400 window including client-side decorations. X11 captured
  it after its bounds stabilized.
- The explanation wraps within the dialog. The counts, CP437 label and
  three actions are legible, with a separate row for each button. The
  screenshot excludes the main toolbar, file rows and inspector.
- The complete run passed. The driver closed the report with **Done**.

```sh
GSK_RENDERER=cairo bash scripts/run_linux_gui_capture.sh \
  --target x86_64-unknown-linux-gnu --directory /tmp/Reports
```

## macOS and Windows

The native reports and their visual review are pending.
