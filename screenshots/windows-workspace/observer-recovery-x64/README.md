# Gallery replay on Windows Server 2025 x64

[Run 52619639496](https://github.com/stokaro/arcforge/actions/runs/52619639496) · [driver and build](https://github.com/stokaro/arcforge/tree/d4a63dcdc53396cbeaf3046569af813d6001f57f) · [observations](observations.json) · [checksums](SHA256SUMS)

Windows Server 2025 x64, Microsoft Windows [Version 10.0.26100.34034], 96 DPI. Standard native debug executable with native capture support, light theme, software OpenGL, isolated interactive desktop. The 175 gallery scenes completed. I verified the recorded SHA-256 values for 175 JSON records, 109 native window PNGs and 129 client PNGs. Some scenes have both. The five files here are original captures from that run, including a separate motion check.

- The real [password window](74-encrypted-open-alert-window.png) and the [retry after a wrong password](81-wrong-password-retry-window.png) both have an empty field. The runner canceled each prompt and checked that the original document token was retained. The next [staged RAR edit](75-rar-staged-edit-client.png) verified 368 preview bytes.
- [Indexing Large listing.zip](106-list-preparation-client.png) shows the first row and 1,024 of 40,000 entries after explicitly closing the previous archive. This and the staged edit are renderer client frames. Windows caption composition is absent.
- The [partially closed Inspector](inspector-close.png) is a desktop capture during movement. Measurements in pixels were 280 → 190 → 152 → 93 → 1 → 0. The original animation setting was restored.
