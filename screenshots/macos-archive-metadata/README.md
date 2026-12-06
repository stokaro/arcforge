# macOS metadata in archives

The File menu's **macOS Metadata in Archives…** dialog selects how extraction
handles AppleDouble members. The File tab in the Inspector shows the metadata
stored in a Finder-created ZIP and links the ordinary entry to its AppleDouble
member. See the [extraction and inspection contract](../../docs/apple-double.md).

## Captures

| Scene | macOS 26 ARM64 | Windows Server 2025 x64 | Ubuntu 24.04 X11 x64 |
| --- | --- | --- | --- |
| 98. Review extraction metadata | [AppKit sheet](aarch64-apple-darwin/98-appledouble-review.png) | [Win32 dialog](x86_64-pc-windows-msvc/98-appledouble-review.png) | [GTK/libadwaita dialog](x86_64-unknown-linux-gnu/98-appledouble-review.png) |
| 99. Extraction report | [AppKit sheet](aarch64-apple-darwin/99-appledouble-native-report.png) | [Win32 TaskDialog](x86_64-pc-windows-msvc/99-appledouble-native-report.png) | [GTK/libadwaita dialog](x86_64-unknown-linux-gnu/99-appledouble-native-report.png) |
| 100. Metadata choice | [AppKit sheet](aarch64-apple-darwin/100-macos-metadata-choice.png) | [Win32 dialog](x86_64-pc-windows-msvc/100-macos-metadata-choice.png) | [GTK/libadwaita dialog](x86_64-unknown-linux-gnu/100-macos-metadata-choice.png) |
| 101. Metadata for an archive entry | [Workspace](aarch64-apple-darwin/101-macos-metadata-item.png) | [Client area](x86_64-pc-windows-msvc/101-macos-metadata-item.png) | [Client area](x86_64-unknown-linux-gnu/101-macos-metadata-item.png) |
| 102. Narrow Inspector in dark appearance | [Workspace](aarch64-apple-darwin/102-macos-metadata-narrow-dark.png) | [Client area](x86_64-pc-windows-msvc/102-macos-metadata-narrow-dark.png) | [Client area](x86_64-unknown-linux-gnu/102-macos-metadata-narrow-dark.png) |
| 103. AppleDouble member for an existing file | [Workspace](aarch64-apple-darwin/103-appledouble-file.png) | [Client area](x86_64-pc-windows-msvc/103-appledouble-file.png) | [Client area](x86_64-unknown-linux-gnu/103-appledouble-file.png) |
| 104. AppleDouble member without a matching file | [Workspace](aarch64-apple-darwin/104-appledouble-orphan.png) | [Client area](x86_64-pc-windows-msvc/104-appledouble-orphan.png) | [Client area](x86_64-unknown-linux-gnu/104-appledouble-orphan.png) |

Scene 98 reviews `Notes from macOS.tar.gz` before writing any files. Scene 99
reports three extracted files and four restored modification times on each
platform. macOS restores four permission settings and applies four
AppleDouble members, leaving one out. Linux restores four permission settings
and leaves all five members out. Windows marks the permission settings as
unsupported and leaves all five members out. The driver verified the file
contents and the original archive bytes.

Scene 100 opens the same settings command in front of `Field Notes.tar.gz` and
cancels. Apply to Files is active and is the default action on macOS. Leave
Out is active and is the default action on Windows and Linux. Each system
also offers Keep as ._ Files and Cancel, using its own menu and dialog casing.

Scenes 101–104 open `Notes from Finder.zip`. Selecting `a.txt` shows the stored
member path, Finder info, and the attribute count. At 280 points wide, the
dark Inspector keeps the metadata heading and three-attribute summary visible.
Attribute details continue below the visible area. Selecting `._a.txt` offers
**Show “a.txt”**. Its Kind is AppleDouble file, the same as its siblings
whose bytes have not been read (#580). Selecting `._lonely.txt` shows **No matching item** and explains
that extraction treats the member as an ordinary file. The driver verified
that the ZIP stayed byte-identical.

## Reproduction and provenance

### Native extraction report

[CI run 47646968675](https://github.com/stokaro/arcforge/actions/runs/47646968675)
built the clean source commit `4ca8944c38e91173b9e96fda7c87c295fc1893ec` with
`cargo build --locked -p arcforge --features native-capture --target <target>`.
The Linux capture also built `arcforge-alert-gtk`. Run the scene sequence with
`cargo xtask gui-capture --target <target> --directory <new-directory>` on the
corresponding desktop. The sequence opens the synthetic bsdtar fixture, confirms
the metadata review, captures the owned system report, and chooses **Done** before
opening the Finder ZIP. It verifies the extracted file contents and checks that
the fixture archive keeps its bytes. All three PNGs use the light appearance,
1× app zoom, and 1× native scale. They match the original capture artifacts
byte for byte. The [Plasma extraction replay](../kde-alerts/README.md#extraction-results-on-plasma-wayland)
uses the installed KDE companion on Wayland in both appearances.

| Desktop | Dialog size | Source artifact |
| --- | --- | --- |
| macOS 26.7.2 (25G332) ARM64, Metal | 260 × 380 px | [AppKit capture](https://github.com/stokaro/arcforge/actions/runs/47646968675/artifacts/15986419525) |
| Windows Server 2025 x64, 96 DPI, Mesa llvmpipe | 352 × 254 px | [Win32 capture](https://github.com/stokaro/arcforge/actions/runs/47646968675/artifacts/15986554239) |
| Ubuntu 24.04 x64, Xvfb X11 and Openbox, Mesa software OpenGL | 389 × 306 px | [GTK capture](https://github.com/stokaro/arcforge/actions/runs/47646968675/artifacts/15986444349) |

### Earlier workspace captures

[CI run 47626948413](https://github.com/stokaro/arcforge/actions/runs/47626948413)
built the clean PR merge snapshot `7dc256273e65b5139bcbe56cd4170923697684b3`
with Rust 1.100.1 and the `native-capture` feature. The application, fixtures,
and capture code match merged `34db4c7f`. The `evidence.json` records and
`99-appledouble-report.png` images preserve the earlier in-window report for this snapshot.

Scenes 103 and 104 were retaken for #580 in
[CI run 47636239150](https://github.com/stokaro/arcforge/actions/runs/47636239150),
which built the PR merge snapshot `c23ee501cdc9d23cd4a711da1ff6aef9a46d0dca`
of #581: [macOS](https://github.com/stokaro/arcforge/actions/runs/47636239150/artifacts/15982217370),
[Windows](https://github.com/stokaro/arcforge/actions/runs/47636239150/artifacts/15982394281) and
[Linux](https://github.com/stokaro/arcforge/actions/runs/47636239150/artifacts/15983645305)
artifacts. Their records in the evidence files name that run, with the
same desktops and settings as below. The earlier captures showed the Kind
"macOS metadata (AppleDouble)" for the selected file only. Run
`cargo xtask gui-capture --target <target> --directory <new-directory>` on
the corresponding desktop. The
[native sequence](../../docs/native-captures.md#run-and-inspect) explains how
scenes 98–104 use the bsdtar and Finder fixtures.

| Desktop | Capture environment | Original manifest and scene records | Gallery evidence |
| --- | --- | --- | --- |
| macOS | macOS 26.7.2 (25G332), 1×, Metal | [Artifact](https://github.com/stokaro/arcforge/actions/runs/47626948413/artifacts/15978435847) | [Dimensions and results](aarch64-apple-darwin/evidence.json) |
| Windows | Windows Server 2025 (10.0.26100.33828), 96 DPI, Mesa llvmpipe | [Artifact](https://github.com/stokaro/arcforge/actions/runs/47626948413/artifacts/15979450212) | [Dimensions and results](x86_64-pc-windows-msvc/evidence.json) |
| Linux | Ubuntu 24.04, Xvfb X11 and Openbox at 1×, Mesa software OpenGL | [Artifact](https://github.com/stokaro/arcforge/actions/runs/47626948413/artifacts/15979161428) | [Dimensions and results](x86_64-unknown-linux-gnu/evidence.json) |

The original PNGs match their CI manifest digests. All scenes use 1× app zoom.
Scene 102 is dark. The other scenes use light appearance.
