# Failed replacement before the fix

[Run 52570990446](https://github.com/stokaro/arcforge/actions/runs/52570990446) · [Driver](https://github.com/stokaro/arcforge/blob/483f56e070edc0377e5a68b8ae3468a5afc7ba94/scripts/check_windows_open_supplement.ps1)

Windows Server 2025 x64 24H2 (26100.34034), light, 96 DPI, 1920 × 1080 desktop. The debug build with native capture used the Rust application sources from 967a9e8. These are unmodified frames of the running program. JSON observations contain the input and program hashes, window bounds, actual error text and selection timeout.

In each case start with Current.zip open and Keep.txt selected. Try to open another document. The application offered the correct explanation for the truncated ZIP, unsupported file, missing path and sharing violation. Press Escape. All four checks then timed out waiting for Keep.txt in Current.zip. The application had already dropped that document. The failed frames show the empty window. Distinct paths were present for the two Field notes.zip entries in Recent archives.

The independent Activity case passed. The driver extracted Keep.txt into the temporary fixture directory, canceled Clear log, confirmed it and checked both the original ZIP and extracted file after the decisions.

| Observation | Original Windows frames in order |
| --- | --- |
| [damaged](damaged.json) | [damaged-start](damaged-start.png) · [damaged-prompt](damaged-prompt.png) · [damaged-failed](damaged-failed.png) |
| [locked](locked.json) | [locked-start](locked-start.png) · [locked-recent](locked-recent.png) · [locked-prompt](locked-prompt.png) · [locked-failed](locked-failed.png) |
| [log](log.json) | [log-start](log-start.png) · [log-result](log-result.png) · [log-before](log-before.png) · [log-cancel](log-cancel.png) · [log-after-cancel](log-after-cancel.png) · [log-confirm](log-confirm.png) · [log-after-confirm](log-after-confirm.png) |
| [missing](missing.json) | [missing-start](missing-start.png) · [missing-recent](missing-recent.png) · [missing-prompt](missing-prompt.png) · [missing-failed](missing-failed.png) |
| [unsupported](unsupported.json) | [unsupported-start](unsupported-start.png) · [unsupported-prompt](unsupported-prompt.png) · [unsupported-failed](unsupported-failed.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
