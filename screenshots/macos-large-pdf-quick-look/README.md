# Large PDFs in macOS Quick Look

A Stored ZIP contains `Pages.pdf`, a generated three-page document of
100,664,395 bytes. Its pages are red, green, and blue. The middle page holds
the large bitmap. The replay samples red in the center of the first page, away from the
thumbnail column.

| System | Byte preview | System Quick Look |
| --- | --- | --- |
| macOS 15.7.7 (24G720), Apple silicon | [780 × 568](macos-15/01-byte-preview.png) | [989 × 901](macos-15/02-quick-look-pdf.png) |
| macOS 26.6.2 (25G83), Apple silicon | [780 × 572](macos-26/01-byte-preview.png) | [979 × 891](macos-26/02-quick-look-pdf.png) |

These are original window captures with native chrome from light 1920 × 1080
disposable macOS desktops at 1×. The native-capture debug executable was
built from [`3380261f`](https://github.com/stokaro/arcforge/tree/3380261f500ba3639a89c385eb5b8fb32294a4f9)
and run in an ad hoc signed development test bundle. The Quick Look action
is specific to macOS.

## Reproduce

1. Build the debug executable with `cargo build --locked -p arcforge --all-features`.
   Place it at `ArcForge.app/Contents/MacOS/arcforge` in a development app
   bundle. Use a fresh replay directory.
2. Generate `Pages.pdf` with `write_pdf` from the
   [synthetic PDF generator](../../scripts/probe_macos_pdf_ranges.py) and
   store it in `Pages.zip` at the replay directory root.
3. Compile the [Swift replay](../../scripts/probe_macos_pdf_quicklook.swift)
   with `swiftc -target arm64-apple-macos15.0 -o replay` followed by the
   Swift file. In a [disposable GUI runner](../../docs/development.md#macos-test-vms)
   with Accessibility, input posting, and screen capture enabled, run
   `GITHUB_ACTIONS=true RUNNER_ENVIRONMENT=github-hosted ./replay` from
   the fresh directory.

The replay selects the entry, presses Space, and requires focus in the
detached byte window. It clicks **Open in Quick Look**, checks that the
prepared file is owner-read-only, and waits for the system panel to render
the red first page. Escape must return to the byte window and the temporary
file must disappear. The archive worker's cancellation and source checks
have separate Rust regressions.

One macOS 15 run rendered the PDF and timed out waiting for Escape to
dismiss the panel and return focus. The same application passed six
subsequent replays. The observer now reports panel visibility, focus, and
whether the temporary file still exists if that check times out again.
