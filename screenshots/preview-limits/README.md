# Desktop preview size and PDF scrolling


See the [native replays of the complete preview and PDF scrolling](native-replay/README.md)
for full windows, exact bundle sources, and checked results.

## Earlier macOS diagnostics

The macOS 27.2.1 diagnostic captures showed a verified preview at 25 MiB,
the oversized notice one byte over the limit, the second PDF page, and the
end of a long text file. Those frames omitted the AppKit Inspector backing.

Generate the original fixture and build ArcForge from the repository root.

```sh
python3 screenshots/preview-limits/make-fixture.py /tmp/preview-scroll-demo.zip
cargo build --locked -p arcforge --features native-capture
```

Open the fixture with the Inspector visible. Select `At 25 MiB.txt` and
wait for CRC32 verification. Select `Over 25 MiB.txt` to see the file and
limit sizes in bytes. Select `PDF preview.pdf` and scroll over the page
until the green second page is visible. The test
`scrolling_the_pdf_viewport_reaches_the_fourth_page` now injects trackpad
events and checks the fourth page's texture.

macOS passed `cargo xtask check`.

## Complete text preview

The diagnostic run used source `b8dd193` with the synthetic `Words-demo.txt`
entry. It waited for CRC32 verification, scrolled the viewport to the bottom,
and showed entries 29995 through 29999 and the final line, `last café row`.

To reproduce the text itself, append an entry containing 30,000 lines of
`dictionary entry` followed by a five-digit sequence number starting at zero.
Append `last café row` on its own line. Open the ZIP, select that entry, and
drag the preview scroll thumb to the bottom.

The macOS `cargo xtask check` passed. Tests verify the trailing text beyond
the former 16,384-row ceiling, a CRC-checked on-demand read over 25 MiB, a
4032 × 3024 JPEG thumbnail, additional raster formats, and the tooltip's
clearance above Files search. The native menu uses AppKit's explicit image
visibility setting on macOS 27. The computer-use connection closed during
that submenu capture, and the shell Screen Recording preflight reported no
access. The menu's appearance remains unverified. Windows and Linux
desktop captures were not run for this change.
