# Reproduce the archive automation experiment

Build the disposable example and the CLI from the same checkout using
Rust 1.100.1 and the platform's native linker. The runner uses Python 3.10
or later with its standard library. It generates small original ZIPs in a
new evidence directory, compares verified output bytes, and leaves its
results there for inspection. It does not use existing archives or
destinations.

```sh
cargo build --locked -p arcforge-cli
cargo build --locked -p arcforge-core --example automation_probe
python3 -B scripts/probe_automation.py \
  --probe target/debug/examples/automation_probe \
  --cli target/debug/arcforge-cli \
  --directory target/automation-research --repeat 5
```

On Windows, use `python` and append `.exe` to both executable paths. For
an explicit `--target` build, insert the triple before `debug` in the
paths. Use a new directory on each run. Add `--rss` on macOS or Linux to
record peak child RSS through the system's `/usr/bin/time`. The script
writes the transcript to `typed.jsonl` and the measurements to
`metrics.json`. The transcript includes native fixture paths. CI retains
only the path-free metrics artifact for each target.

## Observed outcomes

| Scenario | Verification |
| --- | --- |
| Supported capabilities and two inventories | The provider's real capability lists and separate archive snapshots, including raw name evidence |
| Duplicate record and non-ASCII path | Both route through native argv and explicit UTF-8 fallback. Duplicate ID 1 writes `second` even though ID 0 has the same name. The other archive writes only `é.txt`. CLI output matches typed output |
| Cancellation during a real write | The first entry survives; 16,384 bytes of the next 100,000-byte entry remain, and the third entry is absent. The terminal report identifies the incomplete entry and size |
| CRC failure | The first entry survives; the corrupt entry's 100,000 bytes are retained as incomplete. The third entry is absent, and the terminal result is failed |
| Client disconnects after first write | One nonblocking progress slot loses its reader during extraction. Delivery fails without blocking. The independent terminal observer receives a completed result and verified bytes |
| Rejected requests | Changed source identity, existing destination, entry-size limit and already expired deadline preserve the original inputs and create no new destination |
| ZIP-to-PAX-TAR conversion | Discovery lists conversion as implemented and a call without arguments returns usage with exit 2. Typed and CLI reviews agree on the providers, entry IDs and effects. Both refuse to publish before comment loss is approved. Python tarfile verifies the two completed archives member by member |
| Late cancel | Cancel is requested after the terminal record is constructed. The observer still reads the actual result |

The terminal observer reads the same record that the transcript serializes.
A native GUI can consume the typed record without rerunning the operation.
The experiment does not launch a GUI. It demonstrates cooperative core
cancellation and result ownership within a live process. Forcibly killing the
process still risks undelivered results and retained output. An unrelated
native scheduler race or an uninterruptible filesystem call requires
separate verification.

The Unix fixture on Linux contains a non-UTF-8 byte, backslash, quote,
dollar sign and newline. macOS uses a Unicode and newline filename to avoid
depending on how an Apple filesystem treats invalid byte sequences. Windows
uses a native wide-character filename. The runner checks the exact encoded
path units in the transcript and the Rust probe opens the decoded path.
Each source ZIP's bytes are compared after both runs.

## Baseline measurements

The base tree is `fb0e01ea2e9861f77d89080fad454eb32f857ef4`. The measured
source includes this study's probe and planned-command error change. Local
run on macOS 27.2.1 arm64 using Rust 1.100.1 and Python 3.15.2.
Debug profile, with debug information and incremental compilation disabled.
Times are five-run medians with fresh processes and an already warm file
cache. The matched happy path does capability discovery, two lists and
two exact extracts. CLI dispatch uses five sequential subprocesses. The
typed batch runs in one process. The package dimension below reports
development executable bytes, excluding installer/container overhead.

| Measure | CLI | Typed probe |
| --- | ---: | ---: |
| Startup (`version`) | 3.91 ms | 3.30 ms |
| Matched two-archive batch | 33.27 ms | 13.85 ms |
| Peak native RSS, largest child in batch | 5,488,640 bytes | 4,374,528 bytes |
| Executable size | 10,963,056 bytes | 6,891,120 bytes |
| Build into separate empty target directories | 7.96 s | 9.89 s |

The full typed scenario set took 40.75 ms. The build samples are single
measurements with the dependency source cache already populated. Use
`CARGO_NET_OFFLINE=true CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0` and
an empty `CARGO_TARGET_DIR` for each build to repeat them. The typed binary
does not include the full CLI command surface, so its size is not a
package-size estimate for a future embedded engine. No engine's overhead
can be inferred from these numbers.

CI exercises the same CLI and typed commands on six native release targets.
The per-target artifact records runtime only from the successful probe step
on that checkout. The portability table in the
[engine comparison](automation-engines.md#portability-evidence) separates
compiled and runtime measurements from unverified engine candidates. The
[decision](../automation.md#decision) explains which work belongs in the
production CLI and job architecture.
