# Preview integrity wording

Select `Documents/Guide.txt` in the synthetic `workspace-demo.zip` fixture.
The preview reports **170 bytes · Data verified** after the entry passes its
recorded checksum. The wording applies regardless of the checksum algorithm.
The XZ regression covers CRC64, SHA-256, entries with no checksum, and a
concatenation with both checked and unchecked data. A separate Inspector
regression checks that **Not recorded** has no CRC32 verification badge.

The native GUI capture ran scene `01-text-preview` using `cargo xtask gui-capture`
and the pinned Rust toolchain on clean source `6cbd2f1b7852d5312fc345374bcbda3a07454168`.
The capture manifests record the selected entry and successful verification and
confirm that the fixture stayed byte-identical. [CI run](https://github.com/stokaro/arcforge/actions/runs/49079030720).

| Desktop | Capture |
| --- | --- |
| macOS 26.7.3 ARM64, light appearance, 1× at 1280 × 800 | [AppKit window](macos-arm64/01-text-preview.png) |
| Windows Server 2025 x64, light appearance, 1× at 962 × 641 | [Composited window](windows-x64/01-text-preview.png) |
| Ubuntu 24.04 x64 with Openbox on X11, light appearance, 1× at 1280 × 800 | [Client area](linux-x64/01-text-preview.png) |
