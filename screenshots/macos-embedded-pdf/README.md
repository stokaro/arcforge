# Embedded document previews on macOS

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

## PDF above the inline size limit

A Stored ZIP member of 68,158,092 bytes opens to paged Hex. **Open in Quick
Look** prepares and verifies the whole member with progress and a Stop action
before displaying the system PDF in the same window. Revisiting Hex and then
PDF keeps the verified temporary file. The Hex page retains its own partial
verification status.

| System | System PDF | Paged Hex | Return to PDF |
| --- | --- | --- | --- |
| macOS 26.6.2 (25G83), Apple silicon | [PDF](paged-macos-26/01-system-pdf.png) | [Hex](paged-macos-26/02-hex.png) | [PDF again](paged-macos-26/03-return-to-pdf.png) |
| macOS 15.7.7 (24G720), Apple silicon | [PDF](paged-macos-15/01-system-pdf.png) | [Hex](paged-macos-15/02-hex.png) | [PDF again](paged-macos-15/03-return-to-pdf.png) |

These captures include the AppKit title bar and use the same OS, window size,
scale, appearance, build command, and SDK as above, with source
[`018532631`](https://github.com/stokaro/arcforge/tree/01853263138c1eefb5e27f7eb4915dd14f3e208f).
The replay verified the original bytes and read-only permissions of the
prepared file, PDF pixels before and after the Hex round trip, cleanup after
dismissal, and the unchanged ZIP on both systems.

For this replay, add `import re` to the Python snippet above and insert the
following after reading the PDF bytes and before writing the files. Then run
`ARCFORGE_VM_REPLAY=1 ./replay --large`.

```python
padding = b" " * (65 * 1024**2) + b"\n"
first_object = pdf.index(b"1 0 obj\n")
pdf = re.sub(rb"(?m)^(\d{10}) 00000 n ",
             lambda match: b"%010d 00000 n " % (int(match[1]) + len(padding)), pdf)
pdf = re.sub(rb"(startxref\n)(\d+)",
             lambda match: match[1] + str(int(match[2]) + len(padding)).encode(), pdf)
pdf = pdf[:first_object] + padding + pdf[first_object:]
```

## Rich text

The system viewer opens an eligible RTF member in the **Formatted** tab.
Hex and UTF-8 source are available beside it. The fixture is a 253-byte
[RTF note](../../tests/fixtures/embedded-preview-note.rtf) stored in a ZIP.

| System | Formatted | Original Hex | Return to Formatted |
| --- | --- | --- | --- |
| macOS 26.6.2 (25G83), Apple silicon | [RTF](rtf-macos-26/01-formatted-note.png) | [Hex](rtf-macos-26/02-hex.png) | [RTF again](rtf-macos-26/03-return-to-note.png) |
| macOS 15.7.7 (24G720), Apple silicon | [RTF](rtf-macos-15/01-formatted-note.png) | [Hex](rtf-macos-15/02-hex.png) | [RTF again](rtf-macos-15/03-return-to-note.png) |

These are light, 1× window captures with the AppKit title bar from source
[`c9eb0a99c`](https://github.com/stokaro/arcforge/tree/c9eb0a99c3069c916d9f09a6c1b596f5c631a427).
They use the same build command, SDK, display dimensions and window dimensions
as the PDF captures above. The replay verifies the read-only original and
the formatted content before and after the Hex round trip in the same window.
It closes the preview, checks that the private copy disappears, and compares
the source ZIP with its original bytes.

To replay, copy the fixture as `Note.rtf` and create `Note.zip` with `Note.rtf`
at its root. Follow the build and permission instructions below and run
`ARCFORGE_VM_REPLAY=1 ./replay --rtf`.

## Resize and return focus

The replay reduced the active preview window by 128 × 96 points. It verified
that the window kept the same identity, the document still rendered, and
the shared representation controls stayed available. Escape closed the
preview, removed the private copy, and returned focus to the original archive
window in all four cases.

| System | Initial size | Resized window | Result |
| --- | ---: | ---: | --- |
| macOS 15.7.7 (24G720), Apple silicon | 780 × 568 pt | 652 × 472 pt | PDF and RTF passed |
| macOS 26.6.2 (25G83), Apple silicon | 780 × 572 pt | 652 × 476 pt | [PDF](resize-macos-26/01-pdf.png) and [RTF](resize-macos-26/02-rtf.png) passed |

The light appearance captures include the AppKit title bar. Both disposable
VMs ran at 1920 × 1080 and 1×. The
[free Apple silicon package](https://github.com/stokaro/arcforge/actions/runs/49323775422/artifacts/16776065344)
was built from `8377de49e`, whose tree matches PR head `44fe40c11`. The two
fixtures and their expected text are the same as in the earlier tests above.
The [native desktop workflow](../../.github/workflows/probe-native-image-browser.yml)
runs both document types on macOS 15 and 26 and retains the replay captures.

## Choose the preview viewer

On macOS 15.7.7 and 26.6.2, the replay started with a fresh settings directory,
opened the synthetic PDF through Quick Look, then turned off **Use system
viewer for previews** in native Settings. **File > Quick Look** opened the
built-in PDF in the same process. A separate ArcForge invocation with the same
settings directory opened the built-in PDF again. Both built-in windows
displayed the original document and kept the PDF and Hex controls available.
Neither invocation made a Quick Look copy of the PDF.

The [native Settings switch](setting-macos-26/01-disable-system-viewer.png) and
[built-in viewer after relaunch](setting-macos-26/02-built-in-after-relaunch.png)
were captured on macOS 26.6.2 (25G83) in the light appearance at 1920 × 1080 and
1×. The Apple silicon developer build used source `a782d69ad` and
`cargo build --locked -p arcforge --features native-capture`.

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
   the PDF, shrinks the window, and checks that the document and its controls remain
   visible. Escape must dismiss the preview, release the private file, and return
   focus to the archive window. The replay compares the ZIP with its original bytes.

The native AppKit tests also use a [restricted fixture](../../tests/fixtures/embedded-preview-restricted.hex).
Apple PDFKit generated it from the same PDF with an owner password and an empty
user password. Core Graphics reports it as encrypted and already unlocked.
The platform adapter rejects it before passing a file to Quick Look. Keyboard
copy from the native PDF, macOS releases before 15, Retina, and dark mode
require separate interactive coverage.
