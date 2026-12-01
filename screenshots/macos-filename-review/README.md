# Native filename review on macOS

ArcForge opens filename encoding and UTF-8 conversion in an AppKit sheet attached to the archive window. The table shows current and proposed paths. Selecting a row reveals its full paths and available evidence. Apply uses the same worker preview and destination checks as the portable review.

- Select the Group folder, open Filename Encoding, then choose CP850. The first legacy path changes and the declared Unicode path keeps its spelling. [01 — Filename encoding](macos-26/01-encoding-sheet.png)
- Review the stored Group choices and stage the conversion. The sheet reports how many entries will change. [02 — UTF-8 conversion](macos-26/02-conversion-sheet.png)
- Review a synthetic archive whose names differ only by case. The conflict summary is visible and Apply is disabled. [03 — Path conflict](macos-26/03-collision-sheet.png)
- The key window shows its toolbar separator, a selected text entry, expanded and collapsed folder chevrons, and the text preview in the inspector. [04 — Archive outline](macos-26/04-archive-outline.png)

## Capture

The macOS 26 native GUI job ran `cargo xtask gui-capture --target aarch64-apple-darwin` on macOS 26.7.2 ARM64 at 1× in light appearance. The AppKit shell used the production Glow renderer. The clean CI source was `45afb06ced8a47ef47b22ecfadd9e443cecd88ff` and the implementation head was `aa010f7ffed9c2b8a90f7542498f41322ca2b907`. [CI run](https://github.com/stokaro/arcforge/actions/runs/46706778067/job/142855123973)

Each PNG is 1280 × 800 pixels. AppKit reported a 584 × 464-point sheet. The macOS capture selected the sheet by its window ID and returned it together with the dimmed archive window. The outline PNG shows the archive window with its actual chrome. All paths in these scenes come from synthetic repository fixtures. The title tint comparison and long-name fade at another window scale remain separate visual checks. [Workspace fixture](../../scripts/generate_ui_fixture.py), [filename workflow fixtures](../../scripts/generate_filename_workflow_fixture.py)

The earlier gallery documents Windows and Linux at its recorded source revision. [Portable review screenshots](../zip-filename-workflow/README.md)
