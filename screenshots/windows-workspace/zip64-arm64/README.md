# Save and reopen 100,000 ZIP64 entries on Windows 11 ARM64

[ARM64 client job](https://github.com/stokaro/arcforge/actions/runs/52576179918/job/162680850786) · [driver](https://github.com/stokaro/arcforge/blob/cd1e322223503d33096e9465136d533e62c9b12c/scripts/capture_field_notes.ps1) · [build](BUILD-INFO.json) · [package SHA-256](package.sha256) · [Linux comparison](linux.json)

Windows 11 Enterprise 25H2 build 26200.10251, Windows 11 ARM64 hosted image, 1024 × 768. The registry product string still says Windows 10. The image and build identify Windows 11. The application, crates, workspace manifest, lock file and xtask match bb6cfe2. Built with cargo xtask package --variant full, version 0.4.0-dev. Checked the ZIP hash and build metadata before adding the CI OpenGL driver to a disposable unpacked copy. No capture feature. The 24 dark window captures are at 96 DPI.

Generated Field notes.zip with the 12 fixture entries and 99,988 additional Records/Note-NNNNNN.txt entries. Filter by .png, select three rows, expand options, cancel and retry, check three decoded images. Cancel with one of two decisions outstanding, retry with neither decision set, keep both for two paths and then for a third that arrived late. Check originals and copies. Visit Info, Hex and Preview. Rename Alpine lake.png to Braies.png, sort, undo, redo, undo, rename to Dolomites.png, save as Dolomites.zip and verify the clean reopened title and member.

The foreground list exposed Illustrations after 3,229 ms. Ctrl+Shift+S through the reopened clean list took 12,053 ms including the native picker, screenshot and typing. Peak working set was 494.1 MiB. Single observations with the driver running.

Independent Linux check using Python zipfile regenerated the input, compared its SHA-256 and the three extracted image digests, decoded every member of Dolomites.zip and compared its complete name-to-SHA-256 mapping to the input with only the requested rename. Both architectures produced byte-identical ZIP64 files. The digest of the mapping uses UTF-8 encoded json.dumps with sort_keys=True and ensure_ascii=True.

| Observation | Original Windows frames in order |
| --- | --- |
| [field-notes](field-notes.json) | [dark-open](dark-open.png) · [keys-search](keys-search.png) · [dark-preview](dark-preview.png) · [dark-three](dark-three.png) · [dark-output](dark-output.png) · [dark-options](dark-options.png) · [dark-cancel](dark-cancel.png) · [dark-complete](dark-complete.png) · [conflicts-cancel-plan](conflicts-cancel-plan.png) · [conflicts-partial](conflicts-partial.png) · [conflicts-resolve-plan](conflicts-resolve-plan.png) · [conflicts-ready-2](conflicts-ready-2.png) · [conflicts-late](conflicts-late.png) · [conflicts-ready-1](conflicts-ready-1.png) · [conflicts-complete](conflicts-complete.png) · [keys-Info](keys-Info.png) · [keys-Hex](keys-Hex.png) · [keys-Preview](keys-Preview.png) · [keys-sorted](keys-sorted.png) · [keys-undo](keys-undo.png) · [keys-redo](keys-redo.png) · [keys-another](keys-another.png) · [keys-zip64-picker](keys-zip64-picker.png) · [keys-reopened](keys-reopened.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
