# Archive actions and review before changing a ZIP

[Windows job](https://github.com/stokaro/arcforge/actions/runs/52581798933/job/162700337934) · [input script and fixtures](https://github.com/stokaro/arcforge/blob/04eff7a74bb5e362064c906f044aa412717b5a93/scripts/check_windows_archive_supplement.ps1)

Windows Server 2025 Datacenter 24H2 build 26100.34034 x64, 1920 × 1080. Light theme, 96 DPI, ArcForge 0.4.0-dev debug with native-capture. Revision 04eff7a has the same Rust sources and lockfile as bb6cfe2. Each case used separate disposable settings and inputs. All seven passed. The observer checked the ZIP digest at the end of each case.

- H06. Portable cleanup identified the AppleDouble resource fork for Notes.txt and retained a non-metadata file named .DS_Store. Stage one removal and undo it.
- H11 and H12. Open Set password on the encrypted repository fixture and an unprotected ZIP. Check the different prompts, cancel both, no password supplied or changed.
- H19. Move Alpine lake.png and Blue hour.png onto Photos with the first name occupied. The message names the path. Both rows stay selected and no change is staged. The member bodies are small placeholders for this path test.
- H20. Update keeps the Records folder, adds Incoming.txt and replaces Updated.txt. Freshen skips Incoming.txt and replaces Updated.txt. Escape leaves no pending changes.
- G02, archive-root variation. Synchronize maps the contents of Records to the root and lists both additions and three removals before any staging. Escape leaves the archive unchanged. This does not cover applying changes to a selected subfolder.

On this desktop Enter navigates into the chosen directory. The observer uses Select Folder when the picker remains open.

| Observation | Original Windows frames in order |
| --- | --- |
| [cleanup](cleanup.json) | [cleanup-start](cleanup-start.png) · [cleanup-menu](cleanup-menu.png) · [cleanup-review](cleanup-review.png) · [cleanup-staged](cleanup-staged.png) · [cleanup-return](cleanup-return.png) |
| [existing](existing.json) | [existing-start](existing-start.png) · [existing-menu](existing-menu.png) · [existing-choice](existing-choice.png) · [existing-return](existing-return.png) |
| [freshen](freshen.json) | [freshen-start](freshen-start.png) · [freshen-menu](freshen-menu.png) · [freshen-picker](freshen-picker.png) · [freshen-review](freshen-review.png) · [freshen-return](freshen-return.png) |
| [move](move.json) | [move-start](move-start.png) · [move-selected](move-selected.png) · [move-refused](move-refused.png) · [move-return](move-return.png) |
| [plain](plain.json) | [plain-start](plain-start.png) · [plain-menu](plain-menu.png) · [plain-choice](plain-choice.png) · [plain-return](plain-return.png) |
| [sync](sync.json) | [sync-start](sync-start.png) · [sync-menu](sync-menu.png) · [sync-picker](sync-picker.png) · [sync-review](sync-review.png) · [sync-return](sync-return.png) |
| [update](update.json) | [update-start](update-start.png) · [update-menu](update-menu.png) · [update-picker](update-picker.png) · [update-review](update-review.png) · [update-return](update-return.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
