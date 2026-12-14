# Preparing large previews on macOS

The replay uses a solid 7z with a 768 MiB predecessor and a 96 MiB target in
one block, plus a gzip file whose 192 MiB decoded length is initially unknown.
Both archives contain synthetic text. The replay verifies the byte prefix,
prepared length, checksum status, and scratch-file removal.

| Scene | Original window capture |
| --- | --- |
| 7z decodes earlier data while the target spool is empty | [Predecessor progress](01-solid-predecessor.png) |
| Stop reports cancellation and returns to the preparation action | [After Stop](02-solid-stopped.png) |
| A second preparation opens the verified target | [Verified 7z page](03-solid-retry.png) |
| The gzip shows Unknown size and waits for explicit preparation | [Initial gzip](04-gzip-unknown-size.png) |
| The gzip reports bytes without a total | [Gzip byte progress](05-gzip-byte-progress.png) |
| The gzip opens its verified page | [Verified gzip page](06-gzip-verified.png) |
| Replacing the 7z during predecessor decoding closes the preview and offers Reopen | [Changed archive](07-source-replaced.png) |
| Selecting the earlier row during decoding closes the obsolete preview | [Changed selection](08-selection-changed.png) |

These are unaltered window captures with native chrome. The preview windows
are 780 × 572 pixels and the archive workspace is 1280 × 800 pixels. The
disposable Apple silicon desktop ran macOS 26.6.2 (25G83), light appearance,
at 1920 × 1080 and 1×. Both macOS 26.6.2 and macOS 15.7.7 (24G720) used the
debug native-capture application built from
[`3380261f`](https://github.com/stokaro/arcforge/tree/3380261f500ba3639a89c385eb5b8fb32294a4f9).

Stop returned the preparation action and cancellation status on both systems.
The observer saw the scratch copy disappear by 218 ms on macOS 26 and
250 ms on macOS 15 after posting the button release. The values include
input delivery and polling. The source replacement used a byte-identical
new file at the original path. The app closed the stale preview and removed
the copy on both systems. The selection replay moved the detached window away
from the archive row before starting preparation. It then clicked
`Earlier.txt` while the target spool was still empty and verified the row was
selected, the preview closed, and the copy removed on both systems.

## Reproduce

1. Build the debug application with `cargo build --locked -p arcforge --all-features`.
   Place the executable in a development `ArcForge.app` bundle.
2. Run `python3 -B scripts/generate_native_large_preview_fixtures.py fixtures`,
   with the `7zz` reference CLI available. It verifies both solid members
   belong to the same block before writing the fixtures. Copy the fixtures
   and app bundle into a fresh working directory per mode.
3. Build the [Swift observer](../../scripts/probe_macos_large_preview.swift)
   with `swiftc -target arm64-apple-macos15.0 -o replay` followed by the
   Swift file. In a [disposable GUI runner](../../docs/development.md#macos-test-vms)
   with Accessibility, input posting, and screen capture enabled, run
   `GITHUB_ACTIONS=true RUNNER_ENVIRONMENT=github-hosted ./replay MODE`.
   The stream modes are `solid`, `gzip`, `replace`, and `switch`. The `pdf` mode
   is covered by the [Quick Look gallery](../macos-large-pdf-quick-look/README.md).

The replay uses local files. The [Windows and GNOME gallery](../native-stream-preview/README.md)
and the [blocked source tests](../../docs/decisions/large-preview-acquisition.md#cancellation-during-a-blocked-gzip-tar-read)
record separate runs.
