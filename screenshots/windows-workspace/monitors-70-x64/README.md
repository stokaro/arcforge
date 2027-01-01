# Moving the Windows frame between two virtual displays

[Workflow run](https://github.com/stokaro/arcforge/actions/runs/53180676281) · [workflow at the tested revision](https://github.com/stokaro/arcforge/blob/ad583b8a78bf6143a186f933117dba4bf4035cb2/.github/workflows/windows-caption.yml) · [artifact](https://github.com/stokaro/arcforge/actions/runs/53180676281/artifacts/18418721623) · [extracted measurements](observations.json) · [original PNG digests](SHA256SUMS)

Windows Server 2025 x64 build 26100.34034, two 1920 × 1080 virtual monitors, light theme, CI Mesa driver. The workflow built a debug application directly from the PR test merge ad583b8a with Rust 1.100.1. The standalone product commit field in the report is empty. The workflow checkout and driver revision identify the build. Both replays report the same executable SHA-256.

Pointer input moved an empty ArcForge window from the 96 DPI primary display to the 144 DPI secondary, near the bottom edge there and back to the primary. The popup DPI matched the window at all four stops. At the edge the popup opened above the heading. For this stop the report has window and popup bounds without an image. The three complete frames below include the Edit popup. The primary frame returned to 902 × 521 with a 900 × 520 client. This check is separate from changing scale on one monitor and scrolling a large archive.

The same job used Narrator with the New archive dialog. Its Speech recap included the prefilled Field notes.txt.zip and More options. The last two images show the corresponding short and expanded forms. The archive speech replay for the release ZIPs is separate.

![edit-primary](edit-primary.png)

![edit-second](edit-second.png)

![edit-back](edit-back.png)

![short](short.png)

![full](full.png)
