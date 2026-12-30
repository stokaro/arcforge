# Inspector headings on Windows Server 2025 x64

[Native run](https://github.com/stokaro/arcforge/actions/runs/52702580766) · [diagnostic revision](https://github.com/stokaro/arcforge/commit/f719c5ab0b4f85588b0392261df42523a0869603) · [executable, window dimensions and input hash](observations.json) · [same step before the change](https://github.com/stokaro/arcforge/blob/7cc73b447c06e2f61da46999eda9dfd8d7565ac6/screenshots/windows-workspace/current-speech-x64/dark-options.png)

Build 26100.34034, native x64, 1024 × 768 isolated desktop, contrast theme, 96 DPI, Mesa driver. Original window captures include the native frame. The diagnostic run built the debug application with native-capture. The production renderer matches [1298542](https://github.com/stokaro/arcforge/commit/1298542097a1a7c43a7cbcdb69095f55759bcfc8). The earlier capture came from the release ZIP at 82f3870. Both opened the same Field notes.zip.

Start Narrator under the contrast theme, filter for .png and select Alpine lake.png, Blue hour.png and First light.png. Open Extract selection and expand More options. Compare Destination, After extraction and Output preview against the pane background and the highlighted rows. Verify the copies with `sha256sum -c SHA256SUMS`.

Eight of nine Narrator checks passed. The first report shows the count and size on screen. Speech recap had “Extraction complete” and “Done” but lacked the detailed live status. The later extraction included the expected full phrase.

![dark options](dark-options.png)

![dark complete](dark-complete.png)

![conflicts partial](conflicts-partial.png)

![keys reopened](keys-reopened.png)
