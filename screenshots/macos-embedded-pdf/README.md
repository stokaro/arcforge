# Embedded PDF preview on macOS

ArcForge uses the system PDF renderer inside the detached Preview window. The
window still owns the PDF and Hex controls. The test archives contain only the
synthetic one-page [PDF fixture](../../tests/fixtures/embedded-preview-page.hex).

| System | System PDF | Original Hex |
| --- | --- | --- |
| macOS 26.6.2 (25G83), Apple silicon | [PDF](macos-26/01-system-pdf.png) | [Hex](macos-26/02-hex.png) |
| macOS 15.7.7 (24G720), Apple silicon | [PDF](macos-15/01-system-pdf.png) | [Hex](macos-15/02-hex.png) |

These are window captures from disposable VMs at a 1920 × 1080 desktop
resolution and 1× scale in the light appearance. Each PNG includes the AppKit
title bar. The preview measures 780 × 572 pixels on macOS 26 and 780 × 568 pixels
on macOS 15. The app was built from [`8ac7548a0`](https://github.com/stokaro/arcforge/tree/8ac7548a0a57a43a2deec94a344b9004e3ecd734) using
`cargo build --locked -p arcforge --features native-capture`. The app uses
eframe's Metal renderer for the shell and AppKit's Quick Look view for the PDF.
The binary was linked with the macOS 27.2 SDK.

## Replay

1. Build the developer binary and copy it as `arcforge` to an isolated macOS
   desktop with Accessibility, synthetic input, and Screen Recording enabled.
   Copy [the Swift replay](../../scripts/probe_macos_embedded_pdf.swift) and the
   synthetic PDF hex fixture into the same empty directory.
2. Run the following in that directory.

   ```sh
   python3 - <<'PYTHON'
   from pathlib import Path
   from zipfile import ZipFile

   pdf = bytes.fromhex(Path("embedded-preview-page.hex").read_text())
   Path("Pages.pdf").write_bytes(pdf)
   with ZipFile("Pages.zip", "w") as archive:
       archive.writestr("Pages.pdf", pdf)
   PYTHON
   swiftc probe_macos_embedded_pdf.swift -o replay
   ARCFORGE_VM_REPLAY=1 ./replay
   ```

3. The probe opens the ZIP, selects the PDF, and presses Space. It checks the
   read-only temporary copy against the fixture, waits for the red page inside
   the ArcForge window, and captures it. It then clicks Hex, checks that the
   same window shows the raw view, and captures that state. It switches back to
   the PDF, closes the window with Escape, and checks that the private file
   disappeared and the ZIP's bytes are unchanged.

The native AppKit tests also use a [restricted fixture](../../tests/fixtures/embedded-preview-restricted.hex).
Apple PDFKit generated it from the same PDF with an owner password and an empty
user password. Core Graphics reports it as encrypted and already unlocked.
The platform adapter rejects it before passing a file to Quick Look. Keyboard
copy from the native PDF, settings changes, older macOS, Retina, and dark mode
require separate interactive coverage.
