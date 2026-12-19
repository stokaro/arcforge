# Links in a new archive's review

Scene 155 (`155-created-links-review`) shows how New Archive reviews a folder
that holds symbolic links (#867). The harness writes the folder `Linked Notes`
next to the other capture fixtures:

- `readme.txt`, 32 bytes of synthetic text;
- `latest`, a link to `readme.txt`;
- `hosts`, a link to the absolute path `/etc/hosts` on macOS and Linux, and
  to `C:\Windows\win.ini` on Windows, which the archive stores as
  `C:/Windows/win.ini`.

A link that cannot be made stops the run before the first scene, so the
scene never shows a review without links. On Windows, creating a symbolic
link needs an administrator or Developer Mode; GitHub's runners run as
administrator.

The scene starts from the clean `Agenda.txt.xz` that scene 94's Cancel
leaves. New Archive plans `Linked Notes` with the default ZIP settings. The
native warning dialog Review New ZIP Archive (Review new ZIP archive on
Windows) lists `Linked Notes/latest · Link to readme.txt` without a warning
and `Linked Notes/hosts · Link to /etc/hosts · absolute target`, and its
text says in full that the absolute link is stored as tar stores it and
that ArcForge's extraction does not create it. The actions are Choose
Destination, Add More Inputs, Options and Cancel. The observer cancels, so
nothing is written. The driver checks that no `Linked Notes.zip` exists,
that the folder still holds its file and links, and then removes the
folder, so that no link stays in the capture folder and Files in scene 79
lists that folder as before.

These are unmodified native window captures from commit
`5652b0a083c5a5ddad6a5a0263eb3d96cbaee3db`, run
[50432811720](https://github.com/stokaro/arcforge/actions/runs/50432811720).
The [provenance](capture-provenance.json) records the source scene, frame
hashes and scale. All captures use light appearance at 1×.

| Platform | Native window | Capture |
| --- | --- | --- |
| macOS 15.8.3 ARM64 | [NSAlert with its scrolling list of entries](aarch64-apple-darwin/01-links-review.png) | [Scene 155](https://github.com/stokaro/arcforge/actions/runs/50432811720/artifacts/17289562029) |
| Windows Server 2025 x64 (10.0.26100) | [Task dialog](x86_64-pc-windows-msvc/01-links-review.png) | [Scene 155](https://github.com/stokaro/arcforge/actions/runs/50432811720/artifacts/17290160704) |
| Ubuntu 24.04.5 x64 (Openbox/Xvfb) | [GTK alert](x86_64-unknown-linux-gnu/01-links-review.png) | [Scene 155](https://github.com/stokaro/arcforge/actions/runs/50432811720/artifacts/17288659801) |

Each image shows `latest` with its target and no warning, `hosts` with its
absolute target marked, and the full warning text above the list. The GTK
alert is the same narrow, tall layout as the other New Archive reviews on
Linux.
