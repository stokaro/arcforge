# Different outcomes with the same Windows release binaries

[Package identities](../release-imports/README.md) · [Attempts, report hashes, build details and speech](observations.json) · [ARM64 success](../final-speech-arm64/README.md) · [x64 success](../final-speech-x64/README.md)

All trials used Field notes.zip on a disposable 1024 × 768 high contrast desktop with the CI Mesa driver. The captures below are unmodified. The Windows application came from merge 90f6244 for PR 04bcda0.

| Run | Windows 11 ARM64 | Server 2025 x64 |
| --- | --- | --- |
| [52673085098](https://github.com/stokaro/arcforge/actions/runs/52673085098) | Two attempts waited for the exact path in the Save ZIP As dialog. Neither submitted the unmatched path | 9 of 9 spoken checks |
| [52674325290](https://github.com/stokaro/arcforge/actions/runs/52674325290) | 9 of 9 spoken checks | 8 of 9 spoken checks |

The first ARM64 attempts stopped after Redo. In the second attempt, the visible filename lacks the leading B. The observer checks the name before pressing Enter. The successful ARM64 run also recorded “Waiting for application to respond” at Narrator startup, before the Narrator updates dialog and archive navigation.

![First Save As attempt](finalA-picker.png)

![Second Save As attempt](retryA-picker.png)

The x64 repeat spoke “Extraction complete” and “Done” but the first Speech recap interval lacked the three-file count and size below. That interval failed even though all three output hashes and the saved ZIP matched the successful x64 result. The subsequent conflict interval passed separately.

![First completion on the x64 repeat](repeatX-complete.png)
