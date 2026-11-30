# Extraction metadata review

These captures show the running ArcForge desktop at source commit `1a9a4b9c8f742e37f95ad3bcaf8640f8c3fa426c`. Linux x86-64 ran in a Debian 12 container with a 1400 × 900 Xvfb display at 1×, Openbox 3.6.1, software OpenGL, GTK 4.8.3 and libadwaita 1.2.2. The PNGs are unaltered X11 display captures with the window manager frame and system dialogs. ArcForge used the light appearance. The macOS and Windows screenshots remain pending.

| Scene | What to verify |
| --- | --- |
| [01 Choice](x86_64-unknown-linux-gnu/01-extraction-choice.png) | The libadwaita dialog shows the destination, **Extract**, **Review Metadata…**, and **Cancel**. The three archive rows remain visible behind the dialog. |
| [02 Metadata review](x86_64-unknown-linux-gnu/02-metadata-review.png) | The native dialog shows both UTC times, the permission change from `0664` to `0644`, and the unknown time zone for Notes.txt. The destination is still empty. |
| [03 Result](x86_64-unknown-linux-gnu/03-extraction-result.png) | The existing ArcForge result view reports three files, two modification times restored, and three permission settings applied. |

The metadata dialogs keep the archive outline, toolbar, and inspector in place. At the captured size the default buttons and all three rows fit without clipping. The frames cover the light appearance at this size.

## Reproduce

Build with `cargo build --locked -p arcforge -p arcforge-alert-gtk` and launch `target/debug/arcforge` with the helper next to the executable. The fixture below uses Python's ZIP writer and contains three synthetic files.

```python
import pathlib
import struct
import zipfile

root = pathlib.Path("/tmp/metadata-demo")
(root / "Extracted").mkdir(parents=True, exist_ok=True)
with zipfile.ZipFile(root / "Metadata Demo.zip", "w") as archive:
    for index, (name, mode) in enumerate([
        ("Guide.txt", 0o100664),
        ("Launch.sh", 0o100755),
        ("Notes.txt", 0o100644),
    ]):
        entry = zipfile.ZipInfo(name, (2020, 9, 13, 12, 26, 40))
        entry.create_system = 3
        entry.external_attr = mode << 16
        if index < 2:
            entry.extra = struct.pack("<HHBI", 0x5455, 5, 1, 1600000000 + index * 60)
        archive.writestr(entry, f"Synthetic archive entry {index + 1}\n")
```

1. Open the ZIP, choose **Extract All…** and select the empty `Extracted` folder. Accept the proposed new folder name and click **Continue…**.
2. Capture the native choice. Click **Review Metadata…** and wait for the visible list. Confirm that `Extracted` is empty.
3. Cancel and confirm the folder remains empty. Repeat the review and choose **Extract with Metadata**.
4. Verify unchanged source bytes, all three output contents, Guide.txt at Unix second `1600000000` with mode `0644`, Launch.sh at `1600000060` with mode `0755`, and Notes.txt with mode `0644` and its filesystem-assigned time.

The initial source build without the libadwaita helper reproduced a Zenity 3.44.0 failure when the child inherited the C locale. The extraction form offered ordinary extraction after the unavailable dialog. A separate run with the UTF-8 locale fix confirmed that Zenity opened the Unicode-labeled choice, accepted **Review Metadata…**, and restored both timestamps and modes after **Extract with Metadata**. An isolated Zenity 4.0.1 smoke test returned the expected labels from both keyboard shortcuts. The frames above show the libadwaita helper. [#238](https://github.com/stokaro/arcforge/issues/238)
