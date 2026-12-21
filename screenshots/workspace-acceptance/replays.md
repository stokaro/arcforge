# Desktop input and decoder memory

Three checks answer different questions. Can a user reach the controls
in an ordinary package? After a refusal, does the native question lead
to the expected file? How does the packaged CLI handle the exact same
bytes at a one-byte boundary?

## Input in packaged desktops

The product revision was `fb377c55294f7cd486f99a645ea2763cf60ae58f` in
all three replays. The Windows and Linux packages came from the
[product build](https://github.com/stokaro/arcforge/actions/runs/50803109132).
The [full macOS package](https://github.com/stokaro/arcforge/actions/runs/50810158161)
was built from that revision for the keyboard replay. Each driver runs
on its own desktop with a synthetic ZIP. See the linked workflow notes
for the fixture and reproduction steps.

| Packaged desktop | Observation |
| --- | --- |
| [Mac](../macos-keyboard-workflow/README.md) · [15.8.3 and 26.7.3, arm64](https://github.com/stokaro/arcforge/actions/runs/50822016407) | 30 steps on each. Use the Open panel, search, rename, extract, save and close. Tab reaches the column table once. Arrow keys move between rows. Space toggled and restored all 13 optional columns, with each value checked against its starting state. |
| [Windows](../windows-keyboard-workflow/README.md) · [Server 2025 x64](https://github.com/stokaro/arcforge/actions/runs/50812203245) | 23 steps at 96 dpi. SendInput exercised Ctrl+F, F10 and the File, Edit, View, Go and Help access keys. UI Automation set focus on archive rows and a menu heading. The driver also moved the pointer without clicking. |
| [Linux](../linux-keyboard-workflow/README.md) · [Ubuntu 24.04 x64](https://github.com/stokaro/arcforge/actions/runs/50811963519) | 224 recorded steps and no contract findings. XTEST sent keys. The driver identifies AT-SPI focus requests and pointer clicks separately. It compared extracted bytes and checked the saved copy and unchanged source. |

The drivers check focus, command names, shortcuts and unavailable actions
through platform accessibility interfaces. Passing the workflow does
not certify a screen reader session. In the macOS 26 replay the first
workspace audit counted 54 interactive elements and no findings. The Info
panel audit counted 62 and flagged two static values, 1 and 0, as unnamed.
The heuristic excludes checkbox values as labels. Empty text after a
trailing newline can also appear in the underlying window.
See the [accessibility tree notes](../macos-accessibility-tree/README.md).

In the [first Mac run](https://github.com/stokaro/arcforge/actions/runs/50810158161)
a blank system popup covered an extraction sheet and took Return. The
same package later accepted the first Return on both systems. The
driver still requires that keystroke to work. A separate failure came
from expecting 13 individual Tab stops in a single native table. The
current replay exercises the table's actual selection and switch behavior.

## A refusal, another request and completed extraction

Use [the last three rows of the gallery](README.md) with the
[long-window fixture](../../tests/fixtures/long-window-zstd.hex).
The 65-byte Zstandard stream declares a 512 MiB window. Its full
decoder requirement is 539,230,209 bytes, shown as 514 MiB in the alert.
The same input and output digests apply to the CLI below.

1. With the capture feature enabled, open a fresh copy at a reported
   64 GiB available. Change the reported amount to 64 MiB before the
   extraction without metadata. The first question names the need and
   the available amount. Activate Cancel. The destination contains only
   the untouched input.
2. Repeat in the same document. The second question establishes that
   Cancel granted nothing. Activate Continue. Wait for the finished
   report and the expected allowance on that document.
3. Check that the only new file is `Long Window`. Compare its full contents
   with the expected 52 bytes, including the final newline. Dismiss
   the report and check both copies of the input and the result again.

The [normal packages](../../docs/decisions/decoder-memory.md) always
measure the operating system's available memory. Only the development
capture binary supplies those two controlled readings. No runner was
forced into memory pressure.

The [extraction regression tests](../../crates/ui-egui/src/tests/extraction_sheet/memory.rs)
exercise the lifetime beyond the visible result. A repeated operation
in this document can reuse that amount. Opening another starts without
it. Automatic previews keep their background budget. A pending metadata
review still needs a separate write confirmation. Sending a reviewed
write to the background keeps its decisions. A missing native alert
reports failure. Work that has already written files cannot restart
itself through this question.

## CLI in release packages

Run the following from the source root, passing the absolute path to the
unpacked `afc` or `afc.exe`. The interpreter needs only the standard library.

```sh
python3 screenshots/workspace-acceptance/check_memory.py /path/to/afc
```

[Five packaged executables](https://github.com/stokaro/arcforge/actions/runs/50813849680)
produced the [recorded results](memory.json) on macOS arm64, Windows
x64 and arm64, and Linux x64 and arm64. Three invocations use fresh
destinations and the same original stream.

| Requested bytes | Exit | Verified result |
| ---: | ---: | --- |
| 539,230,208 | 4 | `memory_needed` includes the exact need. No destination. |
| 539,230,209 | 0 | A single regular file with exactly the expected bytes. |
| 539,230,208 | 4 | Same refusal. No implicit exception carried over. |

The CLI uses `afc extract --json --max-memory-bytes N --output DEST -- SOURCE`.
The driver's byte check is independent of the progress report. Every step
also verifies the input. The [opening and testing scenes](../../docs/native-captures.md)
cover Open Anyway and Test Archive on the same stream family.
