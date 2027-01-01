# Changing a native menu from a typed search on Windows 11 Enterprise ARM64

[Run](https://github.com/stokaro/arcforge/actions/runs/53191766018) · [input sequence](https://github.com/stokaro/arcforge/blob/dcc7119313b4c24f0e16aaea0b2161eb58fa4598/scripts/windows-document-commands.ps1) · [application](https://github.com/stokaro/arcforge/commit/ad583b8a78bf6143a186f933117dba4bf4035cb2) · [labels, focus and rows](measurement.json) · [PNG hashes](SHA256SUMS)

Build 26200.10251, 144 DPI at 150%, light theme, Field notes.zip, full release ZIP with the test Mesa driver. The executable and input hashes match the [comparison run](../portable-70-arm64/README.md). The original document frame measures 1536 × 936. The two View menu captures include its full popup and measure 1536 × 962.

Ctrl+F and notes produced one Notes.txt row. After returning from F11 and About, Alt and F10 each focused File. Down opened the native File popup. The observer moved the pointer to the center of the Edit heading located by UI Automation. With the pointer still in place, Right opened View and Left returned to Edit. The observer found exactly one popup with the expected labels at each of those four checkpoints. One Escape returned focus to Search archive and preserved the query. Typing x once yielded notesx with zero rows. The main Extract results button was disabled at both empty checkpoints. No Extract all button was exposed in its place. One Backspace restored notes and just the original row.

An [earlier replay](https://github.com/stokaro/arcforge/actions/runs/53191322892) on both hosts stopped after typing the x. The older data-item fallback in the test observer counted four column headers when there were no archive rows. This run records the four headers, verifies zero tree or list items and checks the disabled command. The executable and source ZIP stayed the same. In [attempt 1](https://github.com/stokaro/arcforge/actions/runs/53191766018/attempts/1), a WSL window took foreground on ARM64 before F10. The full ARM64 sequence passed in [attempt 2](https://github.com/stokaro/arcforge/actions/runs/53191766018/attempts/2) with the same observer. The x64 images are from the successful first attempt.

![Alt-start](Alt-start.png)

![Alt-File](Alt-File.png)

![Alt-Edit](Alt-Edit.png)

![Alt-View](Alt-View.png)

![Alt-Left](Alt-Left.png)

![Alt-escape](Alt-escape.png)

![Alt-empty](Alt-empty.png)

![Alt-returned](Alt-returned.png)

![F10-start](F10-start.png)

![F10-File](F10-File.png)

![F10-Edit](F10-Edit.png)

![F10-View](F10-View.png)

![F10-Left](F10-Left.png)

![F10-escape](F10-escape.png)

![F10-empty](F10-empty.png)

![F10-returned](F10-returned.png)
