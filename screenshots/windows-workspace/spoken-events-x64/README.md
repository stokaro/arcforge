# Native events and spoken summaries on Windows Server 2025 x64

[Event times, excerpts and hashes](events.json) · [UI Automation only](https://github.com/stokaro/arcforge/actions/runs/52796867758) · [Publisher and receiver together](https://github.com/stokaro/arcforge/actions/runs/52798734463)

Build 26100.34034, native x64, 1024 × 768 isolated desktop at 96 DPI, contrast theme, Mesa driver. The diagnostic build uses Field notes.zip. Select three images, extract them, review two conflicts, cancel, then retry with a third conflict and choose Keep both. Verify the original PNGs with `sha256sum -c SHA256SUMS`.

The [diagnostic build](https://github.com/stokaro/arcforge/blob/c3f24c4bb2cbc6ce87bb574f1f3757587b0b5dce/scripts/count_live_calls.py) logs each queued live status and each call to UiaRaiseAutomationEvent in a temporary copy of accesskit_windows 0.35.2. The [observer](https://github.com/stokaro/arcforge/blob/c3f24c4bb2cbc6ce87bb574f1f3757587b0b5dce/crates/platform-windows/examples/observe_extraction.rs) subscribes once to LiveRegionChanged on the Field notes window. It records the cached name and checks the process ID. Neither change ships with ArcForge.

The temporary publisher logged 25 queued live notifications and 25 calls across the replay. These are the only two queues containing the detailed extraction summary, each followed by one call.

```text
UIA queue FullNodeId(TreeIndex(0), #17446755292380086532) Some("Extracted 3 files · 7.6 MiB · Source archive unchanged")  →  UIA raise
UIA queue FullNodeId(TreeIndex(0), #11155232373696953617) Some("Extracted 3 files · 7.6 MiB · Source archive unchanged")  →  UIA raise
```

| Step | Publisher | Observer time in ms | Speech recap |
| --- | ---: | --- | ---: |
| First result | 1 | 38137 | 1 |
| After conflicts | 1 | 108600, 108607 | 2 |

The observer received the second summary twice, 7 ms apart. This localizes the duplicate to delivery after the producer call. The test does not identify which part of the Windows accessibility stack repeats it. On x64 both runs matched the nine speech intervals. In the diagnostic build with both counters, all nine spoken checkpoints, three extracted file hashes and twelve saved names and payloads matched.

![First extraction, publisher and receiver](adapter10-dark-complete.png)

![Keep both, publisher and receiver](adapter10-conflicts-complete.png)

![First extraction, receiver only](events10-dark-complete.png)

![Keep both, receiver only](events10-conflicts-complete.png)
