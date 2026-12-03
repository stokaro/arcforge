# Open an archive by path on macOS

**File → Open by Path…** opens a sheet on the archive window and focuses the path field. The field scrolls horizontally when the path is wider than the sheet. Open is the default action and is disabled for an empty field. Escape preserves both the opened archive and the edited draft.

- The focused field shows the end of the long path on one line. The first archive is still visible behind the sheet. [01 — Open Archive by Path](01-path-sheet.png)
- Reopen the sheet and press Return. The title, rows, archive information, and path show the second archive. [02 — Second archive opened](02-second-archive.png)

## Capture

The clean application source was `7fc80294ceb2315ff5d7271d71baf6fe0ad266b0`. The probe built it with `cargo build --locked --target aarch64-apple-darwin -p arcforge` on macOS 26.7.2 (25G332) ARM64 in light appearance. The two 1024 × 718 captures are desktop pixels at 1× and include the actual AppKit toolbar and part of the Dock. The available display clips the right edge of the wide workspace. [Hosted run](https://github.com/stokaro/arcforge/actions/runs/47083459006)

Generate `First.zip` with `python3 scripts/generate_ui_fixture.py First.zip`. Generate the second ZIP with the same script and `"Second Archive.zip" --images`. The probe chose the real File menu item, cleared the focused field with Command-A and Delete, and verified that Open became disabled. It pasted the second path, pressed Escape, reopened the sheet, checked that the draft was retained, then pressed Return. The job checked that both fixture files were unchanged. [Probe source](https://github.com/stokaro/arcforge/blob/abc4770b231f074578f38475fadb911cbba5f47a/scripts/check_macos_open_by_path.swift), [keyboard results](appkit-open-by-path.json)

The local macOS ARM64 `cargo xtask check` passed with 1,177 tests passed and 2 ignored. Windows and Linux continue to use the portable prompt. No new desktop capture was taken on those platforms for the AppKit sheet.
