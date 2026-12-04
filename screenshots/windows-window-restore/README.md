# Restore the Windows workspace size

The [before replay](https://github.com/stokaro/arcforge/actions/runs/47216327448)
used product source `5a3b6b365af8184ee7182e9a671bf16663bcc7b6`. Relaunching
without a resize grew the composed window from 922 × 642 to 922 × 673 pixels
on both Windows targets. The standard frame adds its top inset before the
integrated caption extends the client into it.

The [after replay](https://github.com/stokaro/arcforge/actions/runs/47217989122)
builds the ordinary application at product source
`93fb14659963b2bcf84bf209121147d2cf0180d2` with
`cargo build --locked --target <target> -p arcforge`. The
[pinned replay](https://github.com/stokaro/arcforge/blob/2e3f5dd4368b3a2eb8bffb5d935bb8628fabfbd7/scripts/check_windows_toolbar_settings.ps1)
uses an isolated Windows input desktop, software OpenGL, light appearance
and 96 DPI. These windows have no archive open.

1. Start with a portable profile containing the existing `window` settings
   shape and a saved 920 × 610 client. Launch ArcForge and measure its native
   client and DWM frame.
2. Grow the native frame by 40 × 30 pixels, wait for the settings worker to save
   960 × 640, close with Alt+F4, then launch twice from the same profile.
3. Close the app and set the profile's maximized flag. Relaunch, wait for the
   maximized window, and restore it through the system. Compare both dimensions
   with those measured before the normal relaunches.

| Observed state | Windows 11 ARM64, build 26200 | Windows Server 2025 x64, build 26100 |
| --- | --- | --- |
| Existing settings open a 920 × 610 client in a 922 × 611 visible frame | [Measured geometry](windows-11-arm64/replay.json) | [Startup](windows-server-2025-x64/01-default-toolbar.png) |
| The 960 × 640 resized client and 962 × 641 frame survive two normal relaunches | [Second relaunch](windows-11-arm64/04-after-relaunch.png) | [Second relaunch](windows-server-2025-x64/04-after-relaunch.png) |
| The saved maximized state is applied on launch | [Maximized](windows-11-arm64/05-maximized-relaunch.png) | [Maximized](windows-server-2025-x64/05-maximized-relaunch.png) |
| Restore returns the same 960 × 640 client and 962 × 641 frame | [Measured geometry](windows-11-arm64/replay.json) | [Restored](windows-server-2025-x64/06-restored-from-maximized.png) |

The frames include the Windows caption buttons and menu headings. The toolbar
labels, pane borders, and empty Inspector message are legible in the retained
frames. The script moves normal relaunched windows inside the virtual display
without resizing them. The original run contains all six observations per
target. The ARM64 startup capture clipped the right edge, and its restore
capture landed during the DWM transition. Both have measured native geometry
in the report. Other DPI settings and mixed-scale monitors still need
qualification.

[ARM64 replay results](windows-11-arm64/replay.json) ·
[x64 replay results](windows-server-2025-x64/replay.json)
