# macOS Inspector typography

Open the fixture with the Inspector set to 296 points, app zoom at 100%, and
no file selected. The archive overview displays the complete byte count in
both Size and Compressed, and the hint fits on one line. The baseline
`4a6142b5556d4f19c4e411d891d4ccbf6ce57ce2` truncated Compressed at the
same width. The regression test also checks the rendered font sizes and
the contents list's 13-point filename.

[Light appearance](01-archive-info-light.png) ·
[Dark appearance](01-archive-info-dark.png)

Product source: `6d2b03ee4aeef1302e1693ac96a517c744ecfc71`. The two
images are 592 × 720 pixel crops of real 2080 × 1240 ArcForge client-area
frames on macOS 27.2.1 (26B131), ARM64, Metal, at 2× display scale.
System window chrome and the native segmented control are outside the crop.
OS window capture was unavailable with the current screen-recording
permissions. For the typography crop, the development build painted a solid
background behind the Inspector in place of its native material. The product
build uses the native material. No fresh native Windows or Linux capture was
taken for this macOS-specific change.

Build command: `cargo build --locked -p arcforge --features native-capture`.
The capture adaptation to `type_capture.rs` opens at 1040 × 620 points,
loads a portable profile with Files hidden and a 296-point Inspector,
and waits for the `Guide.txt` row and the pane animation to settle. It uses
the app's `request_screenshot` callback in both appearances. The crop starts
at (1488, 216). The flat Inspector frame fill was RGB (236, 236, 235) in light
appearance and (44, 44, 46) in dark appearance. These capture adjustments
are local to the development specimen.

Fixture:

```python
from zipfile import ZipFile, ZipInfo

with ZipFile("Inspector typography.zip", "x") as archive:
    entry = ZipInfo("Guide.txt", (2026, 12, 5, 12, 0, 0))
    content = (b"ArcForge Inspector type specimen.\n" * 100_000)[:3_008_827]
    archive.writestr(entry, content)
```
