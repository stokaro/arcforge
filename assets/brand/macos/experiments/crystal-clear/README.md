# Crystal Clear

[Crystal Clear](Crystal-Clear.png) is the macOS running-app icon
with a transparent ice-blue shell, two offset paper layers, and the cobalt
ArcForge mark centered on the front sheet. The editable artwork is in
[`source`](source).

The compiled Icon Composer prototype exposed translucency and refraction
settings. Its shell appeared opaque in the user's Dock. The subsequent
comparison passed an RGBA image to AppKit at startup, and the user observed
the Dock background through the shell. The frame uses baked ice
highlights. The shell has 20% opacity, with opaque paper and a solid mark.

To recompose the PNG, render the four SVGs at 836 × 836 and resize
`Rim.png` to 860 × 860. Center the layers on a transparent 1024 × 1024
canvas. Composite Glass at 20% opacity, then Rim, Back Sheet, Front Sheet,
and ArcForge Mark at full layer opacity. The front sheet and mark share
the center `(487, 543)` in their 1024 × 1024 SVG view boxes.

[Thaw (D7)](../../ArcForge.icon/Assets/ArcForge-Thaw.png) is the Finder
bundle icon. The packager also copies the PNG above into the app's
resources for AppKit to load at runtime.
