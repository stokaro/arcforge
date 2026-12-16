# Counting files in a macOS drag

[Issue #842](https://github.com/stokaro/arcforge/issues/842) ·
[How a drag works](../../../docs/architecture.md) ·
[What the receiver gets](../../../docs/zip-browser.md) ·
[App drops on the other desktops](../README.md)

A ready copy lets one AppKit item offer both the Finder promise and the
file URL. When both files in the replay are ready, the badge reads **2**.
When the copies are still being prepared at the window edge, the session
can still use the separate lazy URL items and count each file twice.

## Why preparation starts with a drag

We tried preparing on selection on [macOS 15](https://github.com/stokaro/arcforge/actions/runs/49725946024/job/153180368142)
and [macOS 26](https://github.com/stokaro/arcforge/actions/runs/49725946024/job/153180367689).
The [experiment](https://github.com/stokaro/arcforge/tree/80a56978f871daf277a6df22c3ff6c24ff0d4968)
used an unoptimized ARM64 test build on each hosted runner. Its
`measure_eager_recovery_for_non_drag_selections` test created a stored ZIP
with synthetic text files, waited for recovery copies and discarded them.
These are single observations of the experiment, including cleanup.

| Selected input | macOS 15 | macOS 26 |
| --- | ---: | ---: |
| 1 × 1 KiB | 52 ms | 29 ms |
| 128 × 1 KiB | 1.454 s | 1.321 s |
| 512 × 1 KiB | 18.404 s | 18.873 s |
| 1 × 16 MiB | 909 ms | 921 ms |
| Time spent just removing the 512 copies on the calling thread | 263 ms | 157 ms |

With 33 ms sleeps between 32 simulated row changes, all 32 rows produced
copies on both systems. There was no drag. Clearing the 128-file selection
after the first 33 ms canceled its partial work on both systems. The
worker returned without a batch after 85 ms on 15 and 54 ms on 26.

In the app, ordinary selection changes start no such work. A gesture
inside the window can start one worker. It prepares up to 32 files
within separate 8 MiB packed and unpacked budgets and a two-second read
deadline. Passwords and solid streams cannot trigger speculative reads.
The drag never waits for the worker. Escape or an internal move discards
the pending batch on the worker. Finder retains its extraction progress
and Stop action. Recording an accepted app drop finishes before quit.

## Native drag replay

[Instrumented build](https://github.com/stokaro/arcforge/tree/1ff2c96d24549f0dfe76969eb008e4ce0093150e) ·
[Finder jobs](https://github.com/stokaro/arcforge/actions/runs/49733867686) ·
[Dock and app jobs](https://github.com/stokaro/arcforge/actions/runs/49733867767)

These are original light, 1024 × 768, 1× desktop frames from hosted
Apple silicon runners. The build used the
[reviewed sources](https://github.com/stokaro/arcforge/tree/4fdabb3eed71db0111146f85e4f5705987fdd16d)
with drag counts and callback tracing. The Finder observer sent one
additional stationary drag event and waited half a second over the target
before the first capture. This gave Finder time to acknowledge the drag
on macOS 15. The app observer ran without the optional Finder app icon
test.

| System | Two files over a Finder window | One file over an app window |
| --- | --- | --- |
| macOS 15.8.3 (24H241) | [Two items](macos-15-finder.png) | [One item](macos-15-app.png) |
| macOS 26.7.3 (25G342) | [Two items](macos-26-finder.png) | [One item](macos-26-app.png) |

1. [Drag into Finder](../../../scripts/probe_macos_archive_outbound_drop.swift).
   Select Guide.txt and Unused.txt in ArchiveDrop.zip. The trace recorded
   two ready URLs and two dragging items. Finder requested both promised
   files at the destination, returned Copy and left no recovery copy.
   The folder case used promises only. Cancel and conflict handling also
   ran on both releases.
2. [Drag onto an app](../../../scripts/probe_macos_archive_app_drop.swift).
   Drag Notes.txt from App Drop.zip. The receiver got the recorded URL.
   A separate drop on TextEdit's Dock icon opened the recorded document
   once. The Dock returned the generic operation with no temporary-folder
   promise request. Escape left no copy or document. Editing and saving
   the copy exercised the running, before-close and quit update questions.
   The observer checked the saved bytes and the copies retained across quit.

The [optional Finder app icon check](https://github.com/stokaro/arcforge/actions/runs/49723527625)
still failed with the earlier selection experiment. Finder wrote the
promised file next to the app instead of sending it to the app.
Use the receiving window or the Dock. This is the same limitation
as in the [original experiment](../README.md).
