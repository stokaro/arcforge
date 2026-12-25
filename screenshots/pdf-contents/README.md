# The files in a PDF

A PDF opens in its own application. When someone opens one in ArcForge, the
alert now also offers **Open as PDF Contents**, which lists the attachments,
scripts, metadata, images and media in the document
([PDF documents](../../docs/pdf.md)).

| Scene | Linux ARM64 | macOS | Windows |
| --- | --- | --- | --- |
| The alert for a PDF | [PNG](aarch64-unknown-linux-gnu/01-alert.png) | Not captured | Not captured |
| The list after Open as PDF Contents | [PNG](aarch64-unknown-linux-gnu/02-list.png) | Not captured | Not captured |

![The GNOME message dialog on Linux](aarch64-unknown-linux-gnu/01-alert.png)

![The files of the document](aarch64-unknown-linux-gnu/02-list.png)

The list was reached with a pointer click on the button. On macOS and Windows,
the same action uses the alert sheet and the TaskDialog of the platform. CI
captures them as [scene 169](../../docs/native-captures.md).

## How to repeat it

- Source: commit `fbd5e3ddb`, debug build of `arcforge` and
  `arcforge-alert-gtk`.
- Fixture: `tests/fixtures/pdf/files.pdf`, copied to `Report.pdf` and given to
  `arcforge` on the command line.
- System: Debian 13.8 ARM64 in a container, Xvfb with 1400 × 900 pixels at
  100%, Openbox 3.6.1, GTK 4.18.6, libadwaita 1.7.6, light appearance.
- The pictures show the window with its Openbox frame.
