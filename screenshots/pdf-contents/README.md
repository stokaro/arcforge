# The files in a PDF

A PDF is a document and opens in its own application. When someone opens one in
ArcForge, the alert says that it is not an archive, but that ArcForge can look
inside. **Look Inside** lists the attachments, scripts, metadata, images and
media in the document ([PDF contents](../../docs/pdf.md)). The alert asks a
question, so Windows shows it without the error icon.

| Scene | macOS | Windows | Linux ARM64 |
| --- | --- | --- | --- |
| The alert for a PDF | [PNG](aarch64-apple-darwin/01-alert.png) | [PNG](x86_64-pc-windows-msvc/01-alert.png) | [PNG](aarch64-unknown-linux-gnu/01-alert.png) |
| The list after Look Inside | Not captured | Not captured | [PNG](aarch64-unknown-linux-gnu/02-list.png) |

![The alert sheet on macOS](aarch64-apple-darwin/01-alert.png)

![The task dialog on Windows](x86_64-pc-windows-msvc/01-alert.png)

![The GNOME message dialog on Linux](aarch64-unknown-linux-gnu/01-alert.png)

![The files of the document](aarch64-unknown-linux-gnu/02-list.png)

## How to repeat it

- Fixture: `tests/fixtures/pdf/files.pdf`, copied to `Report.pdf`.
- The alerts are [scene 169](../../docs/native-captures.md) of the native
  capture suite, in the light appearance at 100%. macOS and Windows are from
  the [CI run](https://github.com/stokaro/arcforge/actions/runs/51846363829) of
  commit `1d909a41d`. Linux is from the same suite at `c6bd4fa57` in a Debian
  13.8 ARM64 container with GTK 4.18.6 and libadwaita 1.7.6.
- The list was reached with a pointer click on the button of the alert, in a
  debug build of commit `fbd5e3ddb`. The alert had an older text then, and the
  list is unchanged. The system was the same container with Xvfb, 1400 × 900
  pixels at 100%, and Openbox 3.6.1, whose frame is in the picture.
