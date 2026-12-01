# System file icons on macOS

Open the synthetic archive in Outline view. `Documents`
has a subfolder and shows the system icon with a white insert. `Data`
contains a file, and `Empty` contains nothing. Both use the plain system
folder icon. The PNG, text, and unknown-extension rows show system
artwork for their types. Files on disk use the AppKit path lookup,
which preserves per-item artwork.


The [macOS 26 window captures](../macos-archive-table/README.md) show ArcForge's
system file and folder icons in a full window. Recreate the icon-specific
fixture with
`python3 scripts/generate_ui_fixture.py folder-demo.zip --utc-only --file-types`.
Open it and wait for the folder, PNG, text, and generic icon lookups. The earlier
light and dark macOS 27.2.1 client frames lacked the rendered Inspector backing.
Full-window captures of the icon-specific fixture remain pending.

On the same display, user-provided native screenshots showed the folder
artwork and active selection converging after declaring the workspace's
sRGB window color space. Those screenshots include personal filenames
and are kept out of the repository. The shell lacked Screen Recording
access. The diagnostic command saved both frames before exiting with an
AppKit exception. The same shutdown exception reproduced at the untouched
baseline `9a4e9b6`. Windows and Linux captures are unverified for this change.
