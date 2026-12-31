# Narrator with the full release ZIP on Windows 11 Enterprise ARM64

[Windows run](https://github.com/stokaro/arcforge/actions/runs/52883392072) · [packaged revision](https://github.com/stokaro/arcforge/commit/7ed088d790a2d4078b2974ec72a055d859a49896) · [speech observer](https://github.com/stokaro/arcforge/blob/10559262f2742882048dd53210ea319b3643b8f1/scripts/check_windows_narrator_reading.ps1) · [nine excerpts, offsets and digests](observations.json)

Build 26200.10251, native arm64, 96 DPI, contrast theme, 1024 × 768 isolated desktop. These are original captures with native frames. The disposable copy used the CI Mesa driver. The executable came from the full release ZIP without capture features. The product and the observer have separate revisions.

Select three photos in Field notes.zip. Review the scope and extract, cancel after one of two conflict decisions, then retry with a late third collision. Sort a renamed image, undo, redo, save Braies.zip and reopen it. Each of four Speech recap reads extended the previous text. Each recorded phrase occurred in order in the new text for that interval. Both three-file completion reports and the final Saved Braies.zip were present. The excerpts preserve the observed characters and their offsets in each cumulative read.

The [first ARM64 run](https://github.com/stokaro/arcforge/actions/runs/52882430615/job/163714180606) reached [this partial conflict](first-partial.png) but returned [empty Speech recap text on both reads](first-partial.json). The successful repeat used the same executable SHA-256 and observer. The cause of the missed read remains unknown.

Independent Python ZIP reads verified the three written hashes against the source, then all twelve names and decoded contents in the saved copy, with only Illustrations/Alpine lake.png renamed to Illustrations/Braies.png. The two hosts produced the same ZIP digest. The archive data and full speech logs are in the workflow artifacts. This passing run does not explain the earlier incomplete debug observations.

![conflicts cancel plan](conflicts-cancel-plan.png)

![conflicts complete](conflicts-complete.png)

![conflicts late](conflicts-late.png)

![conflicts partial](conflicts-partial.png)

![conflicts ready 1](conflicts-ready-1.png)

![conflicts ready 2](conflicts-ready-2.png)

![conflicts resolve plan](conflicts-resolve-plan.png)

![dark cancel](dark-cancel.png)

![dark complete](dark-complete.png)

![dark open](dark-open.png)

![dark options](dark-options.png)

![dark output](dark-output.png)

![dark preview](dark-preview.png)

![dark three](dark-three.png)

![keys Hex](keys-Hex.png)

![keys Info](keys-Info.png)

![keys Preview](keys-Preview.png)

![keys redo](keys-redo.png)

![keys reopened](keys-reopened.png)

![keys saved](keys-saved.png)

![keys search](keys-search.png)

![keys sorted](keys-sorted.png)

![keys undo](keys-undo.png)
