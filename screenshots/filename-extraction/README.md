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

## macOS

![The native AppKit report with the encoding choice on macOS](aarch64-apple-darwin/01-choose-encoding.png)

- [The macOS 26 ARM64 job](https://github.com/stokaro/arcforge/actions/runs/52159712492/job/161289551793)
  ran on clean commit `e80adafcb2394815876db6d0eb85b9993dc889ff`. It adds
  only the capture workflow to `13965b905`. The light desktop was 1600 × 1200
  at 1× and 100% UI zoom. The path is the hosted runner's fixture directory.
- On an isolated macOS desktop with screen recording access, run
  `cargo xtask gui-capture --target aarch64-apple-darwin --directory /tmp/Reports`.
  The debug build uses the `native-capture` feature.
- The system capture tool recorded the 260 × 318 AppKit sheet at its
  observed bounds, without the shadow. The heading and counts fit. The
  explanation names CP437 and wraps above the buttons. The default **Done**
  button is blue and **Choose Encoding…** fits on one line. The sheet
  excludes the toolbar, inspector and file rows. This run does not cover
  Retina displays or a packaged application.
- All scenes passed in the macOS job. The separate Windows job in the same
  run did not reach capture.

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

## Windows

![The native Windows report with the encoding choice](x86_64-pc-windows-msvc/01-choose-encoding.png)

- [The Windows Server 2025 x64 job](https://github.com/stokaro/arcforge/actions/runs/52162174890/job/161297430211)
  ran on clean commit `c45643ee84d5fe970a8f53d5e958759bc1b5a132`. Only
  the probe workflow differs from `3bf0c4279`. Light appearance, 96 dpi,
  1× and 100% UI zoom. The path belongs to the hosted test runner.
- On the isolated CI desktop, build with
  `cargo build --locked --target x86_64-pc-windows-msvc -p arcforge --features native-capture`,
  prepare the CI driver and run
  `./scripts/run_windows_native_desktop.ps1 -Check Capture -Output "$env:RUNNER_TEMP/Reports"`
  with `TARGET=x86_64-pc-windows-msvc`.
- The observer copied the complete 400 × 239 task dialog from the
  screen, including the native title bar. The counts fit, the description
  wraps above the buttons, and the encoding action fits between the other
  two controls. The main window, its toolbar, inspector and file rows are
  outside this frame.
- The first capture attempt rejected the third button. After the observer
  was updated to check all three controls, it verified IDs 100, 101 and 2,
  pressed **Done** and confirmed dismissal. The complete run passed.
