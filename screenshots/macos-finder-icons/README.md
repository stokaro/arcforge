# System file icons on macOS

Both ArcForge frames show the synthetic archive in Outline view. `Documents`
has a subfolder and shows the system icon with a white insert. `Data`
contains a file, and `Empty` contains nothing. Both use the plain system
folder icon. The PNG, text, and unknown-extension rows show system
artwork for their types. Files on disk use the AppKit path lookup,
which preserves per-item artwork.

- [01 — Light appearance](macos-27/01-archive-icons-light.png)
- [02 — Dark appearance](macos-27/02-archive-icons-dark.png)

The captured implementation is `eca02a0`. Build with `cargo build --locked -p arcforge --features native-capture`.
Create the fixture with
`python3 scripts/generate_ui_fixture.py folder-demo.zip --utc-only --file-types`.
Run `arcforge --capture-type capture -- folder-demo.zip`. Wait for the
folder, PNG, text, and generic icon lookups to settle in each appearance.
The PNGs are original 2560 × 1600 client frames from the Glow renderer on
macOS 27.2.1 ARM64 at 2×. The native toolbar, material beneath the
transparent inspector, and display profile conversion are outside this
capture.

On the same display, user-provided native screenshots showed the folder
artwork and active selection converging after declaring the workspace's
sRGB window color space. Those screenshots include personal filenames
and are kept out of the repository. The shell lacked Screen Recording
access. The diagnostic command saved both frames before exiting with an
AppKit exception. The same shutdown exception reproduced at the untouched
baseline `9a4e9b6`. Windows and Linux captures are unverified for this change.
