# General Settings on native desktops

These runs used the verified development bundle from
[`77c4f90f`](https://github.com/stokaro/arcforge/commit/77c4f90f68252c473c5475193300f390337344fa).
Each launch used a fresh portable profile and a synthetic ZIP with
`Guide.txt`, a legacy name containing byte `0x9B`, and `ZFolder/Child.txt`.

1. Open Settings with Ctrl+, and select General. Open its filename
   fallback control and choose **CP850 (DOS Latin-1)**. The archive review
   shows the exact proposal `Legacy-Søren.txt`. Cancel the review.
2. Open Settings again. **Automatic** is still selected. Open
   **Command availability** and verify that the catalogue opens.
3. Choose **Reset Workspace Settings**. Press Escape in the native
   confirmation and confirm that the original archive regains focus and
   the profile still sorts folders first.
4. Open Reset again and confirm. The saved appearance and folders-first
   keys are removed, an unknown profile key survives, and the archive
   settles in ascending name order. The source ZIP retains its bytes.

## GNOME Shell 46 Wayland at 200%

ARM64 Ubuntu 24.04.5 ran a nested GNOME Shell session and the native GTK
alert helper. The 3000 × 1940 original composed frames include the desktop
and window controls. Light and Dark both passed. The driver verified
Settings and archive focus through Wayland, queried the review via AT-SPI,
and identified the GTK confirmation by its process and visible controls.

| Appearance | Filename proposal | Native Reset | Report |
| --- | --- | --- | --- |
| Light | [CP850](gnome-wayland-arm64/light-02-filename-review.png) | [Confirmation](gnome-wayland-arm64/light-04-reset-confirmation.png) | [JSON](gnome-wayland-arm64/light-replay.json) |
| Dark | [CP850](gnome-wayland-arm64/dark-02-filename-review.png) | [Confirmation](gnome-wayland-arm64/dark-04-reset-confirmation.png) | [JSON](gnome-wayland-arm64/dark-replay.json) |

[GNOME native replay and original captures](https://github.com/stokaro/arcforge/actions/runs/47926583274/artifacts/16109015053)

## Windows catalogue baseline

On Windows Server 2025 x64 at 96 DPI, the app opened Command availability
over a 900 × 660 archive client. The catalogue covered the caption,
continued below the window, and remained visible after the close control
was clicked. The same replay had already exercised the CP850 proposal,
Cancel, and restoration of the Automatic choice. The screenshot records
the catalogue defect.

[Composed baseline](windows-x64-baseline/03-command-availability.png) ·
[Replay report](windows-x64-baseline/replay.json) ·
[Windows baseline run](https://github.com/stokaro/arcforge/actions/runs/47926329639)
