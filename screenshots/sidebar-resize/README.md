# Side pane collapse and macOS Files scrollbar

## macOS 26 ARM64

The [native run](https://github.com/stokaro/arcforge/actions/runs/46881498047) built ArcForge with the normal Glow backend and the production source from `19032f0daa8649579daff9619f58ef69b5186ff1`. The checkout `315813424b0eb06b34cd8f6548441a3a45c21b06` adds the isolated [fixture and capture workflow](https://github.com/stokaro/arcforge/blob/315813424b0eb06b34cd8f6548441a3a45c21b06/.github/workflows/macos-sidebar-visual.yml). The 944 × 628 composed images are macOS 26.7.2 (25G332), 1×, light appearance, with native toolbar and caption buttons. There is no open archive.

1. Use a fresh portable settings directory with Files at 230 pt, Inspector at 300 pt, and 32 synthetic pinned folders named `Saved folder 01` through `Saved folder 32`.
2. Move the pointer across the Files rows without touching the scrollbar. Capture the idle thumb. Move onto the thumb and capture once hover settles.
3. Place the pointer on the Files divider at x = 230 pt and drag it to x = 120 pt. Hold the button while the pane finishes closing. Capture before mouse-up. The Inspector divider remains in place.

The [measurement report](macos-26/sidebar.json) records the hover and rest widths and the pointer position at collapse. The [full CI artifact](https://github.com/stokaro/arcforge/actions/runs/46881498047/artifacts/15601619987) contains the original files.

| Composed frame | Visible state | PNG SHA-256 |
| --- | --- | --- |
| [Idle](macos-26/01-idle.png) | Neutral 6 pt thumb with a transparent track. | `ae16dd9e4bb7b8104fb1cdfafc9e6d6bdbb5541b17f7e44af8ba43ed9f5f23ad` |
| [Hovered](macos-26/02-hovered.png) | An 11 pt thumb over the translucent track. | `59eeb2ef3f07b8fe01cc2d565e45b903e85c3ed53445af4f59b3ff51a2863421` |
| [Collapsed while held](macos-26/03-collapsed-while-held.png) | Files is closed while the pointer is still 120 pt from the window edge. | `13be41787aa8f44a1eb8307e7df116c50553f7e088bd32e7b7826436ebcdbc6e` |

The workspace regression exercises both pane dividers at ordinary and compact widths, including reopening. Native Windows and Linux captures of the divider gesture remain unverified.
