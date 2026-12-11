# Archive automation

Use the headless CLI for unattended archive work. It exposes the same archive
services as the desktop and runs without a display server or an embedded
language. Use [the CLI contract](zip-browser.md#cli-use) to discover supported
operations, pass native paths as individual arguments, and interpret results.
The typed job protocol below is a research specification for future
implementation.

```sh
arcforge-cli commands --json
arcforge-cli doctor --json
arcforge-cli list --json --filename-encoding utf-8 -- cards.zip
arcforge-cli extract --json --filename-encoding utf-8 \
  --metadata-revision "$revision" --entry "$entry" --output cards-out -- cards.zip
```

Take `revision` from `data.metadata_revision` and `entry` from the selected
record's `id` in the listing. Pass the same source and filename policy to both
commands. Never reconstruct a native path from the display path returned by
`list`. See [the executable example](../scripts/probe_automation.py) for a
caller that checks exit codes, parses the response envelopes, and verifies
output bytes.

## Work after an archive operation

A script that only waits for an archive to be finished can let the CLI do the
next step: `--after-run` starts a program with an argument array and gives it a
JSON document with the native paths of the archives and their sources.
`--after-trash-sources` and `--after-move-sources` move the sources once the
result is verified. Exit code 19 says that the archive is finished and something
after it was not done, so a caller does not repeat the archive work.
[Post-actions](post-actions.md) describes the options, the plan file and both JSON
documents.

## Proposed operation contract

The facade owns request validation, view and job identity, and terminal
records. Providers own archive interpretation, archive limits, CRC and
authentication checks, and safe placement through existing core services.
GUI and headless clients use the same outcomes.

| Request | Shared service or availability |
| --- | --- |
| Discover protocol, command and format capabilities | `COMMANDS`, `diagnostics`, `ArchiveSnapshot::capabilities` |
| Open, list, inspect, reinterpret | `open_archive`, snapshot metadata, `reinterpret` and the explicit profile model |
| Preview one entry | `preview_entry`, with the selected view and preview limits |
| Plan or run selected or whole-archive extraction | `preview_extraction`, `extract_archive_with`; explicit selection scope and options |
| Test or hash content | `test_archive`, `checksum_list` and `verify_checksums`; use the actual provider capability and structured integrity result |
| Publish an archive edit or filename conversion | Current staged edits, verified save transaction and UTF-8-copy APIs; publish only a supported variant |
| Create a new archive | `plan_new_archive_inputs` and `create_archive` stream confirmed disk inputs and publish a verified ZIP |
| Preset management | Implemented as the `preset` command, with `--preset` and `--preset-file` for `create` and `extract`. See [presets](presets.md) |
| Format conversion | Planned. Discovery and submission return that state without performing an archive operation |
| Poll, cancel or subscribe | Proposed terminal/job facade with the current `CancellationToken`, report and progress types; the experiment exercises the shared core |

### Paths, selections and options

Native arguments use `OsString`/`PathBuf`. A structured boundary represents a
path as a tagged sequence of Unix bytes or Windows UTF-16 code units. For
example, `{"encoding":"unix_bytes","units":[97,255]}` represents the two bytes
of a Unix path component. A decoder checks the tag, length and unit range,
rejects NUL and a foreign platform encoding, and creates the native path
without Unicode normalization. The display label is separate and safe to
escape. The experiment round-trips the lossless representation and opens
the reconstructed path. It accepts only its own generated fixture paths
through the runner and does not expose a general decoder to external input.

An exact entry reference contains a live view ID, metadata revision and entry
ID. The provider revalidates the source at execution. Two equal decoded names
can refer to different entries. A directory selection explicitly chooses
whether to include descendants. Reopening or reinterpreting yields a new
view. A stateless caller can use the CLI's reproducible metadata revision and
a frozen filename policy to remap an ordinal. That revision binds metadata.
It does not authenticate payloads or promise the same physical file across
processes. Use the live session for file-identity continuity and a separately
expected content digest when the batch requires content identity.

Resolve options once at submission. Explicit request values override an
explicitly selected, compatible preset revision, which overrides the schema's
documented defaults. Reject incompatible schema versions, unknown values and
contradictory choices before writing. Record the resolved options, provider
and schema versions, selection kind, filename policy, layout, conflict policy,
destination, and resource limits. Reloading a named preset or GUI history
mid-batch would change the request and is prohibited. The automation schema
must preserve the existing placement contract for failures and cancellation.

### Jobs and results

The first transport runs one foreground job per request process. It needs
one active request, zero queued requests and no service to start on login.
A future multi-job host assigns session-scoped IDs that it never reuses within
a session. Admit a bounded number of requests and bytes, reject overflow
with `busy`, and run disjoint work in submission order subject to worker
availability. Serialize conflicting writes or reject them with a typed
conflict. Only native interactive clients can suspend a job for input.
Headless requests fail with `input_required` when an explicit decision is
missing.

A job moves from queued to running, optionally through waiting for input or
cancellation requested, then records one terminal result. Coalesce progress
to the latest sample per live job, with a monotonic sequence and explicit
unknown totals. A slow or disconnected observer cannot block the worker.
Keep the terminal record separately from progress, including after a client
disconnect. Use a bounded, stated retention policy in hosts with job history.
Framed output contains request identity and sequence, and a final result
contains the operation status, typed cause, and details of created, skipped,
replaced and incomplete outputs. If the process disappears before delivery,
the client records an interrupted request with unknown outcome. It can
inspect the destination before deciding whether a retry is safe.

| Outcome | Meaning |
| --- | --- |
| Rejected | Request never wrote output. Example causes are `not_implemented`, `invalid_input`, `source_changed`, `destination_exists`, or `limit_exceeded` |
| Completed | Shared operation reached its completion boundary. A late cancel leaves this record intact |
| Canceled | The worker acknowledged cancellation and reports any retained output |
| Failed | Work stopped with a typed cause such as corruption or a deadline. Retained output is reported alongside that cause |

The existing serialized core status uses `cancelled`. A production protocol
must freeze its wire values, including that spelling if reusing the status.
A failed or canceled job with retained bytes has a partial-output result
whether or not its cause is recoverable. The report identifies which entry
was incomplete and which bytes were written. A byte count alone never
authenticates the result. Cancellation and deadlines are cooperative at
shared-operation boundaries and cannot interrupt an OS-blocked read. The
initial foreground transport has no job restart or automatic retry.

Resolve credentials only when a provider advertises the capability. An
explicit credential callback or a short-lived handle scoped to the provider,
source and job supplies it at use time. Return a typed missing/denied/expired
outcome, with no prompt in a headless process. Do not serialize secrets in
script literals, argv, profiles, presets, generic diagnostics or transcripts.
An explicitly run script has the client's authority over the operations it
invokes. Its archive inputs never authorize executable code, arbitrary
network access, processes or module imports.

## Decision

Use the existing CLI and evolve a versioned, bounded structured transport over
the shared operation facade. Keep stdout machine-framed and stderr available
for diagnostics and immediate command errors. Add live progress and explicit
cooperative cancellation in the versioned transport under
[#57](https://github.com/stokaro/arcforge/issues/57). Keep existing unversioned
CLI output compatible during that work. Discover protocol versions before
submitting requests, use additive fields within a major version, and require
a new major version for changes to named fields, operation semantics or
terminal guarantees.

The archive inventory and single-entry export contract belongs to
[#27](https://github.com/stokaro/arcforge/issues/27). Reuse it for typed entry
references and a lossless path wire format. Use
[#46](https://github.com/stokaro/arcforge/issues/46) for shared job identity,
scheduler limits and cancellation, and
[#147](https://github.com/stokaro/arcforge/issues/147) for bounded native
activity history when the jobs exist. The native Shortcuts deliverable stays
in [#73](https://github.com/stokaro/arcforge/issues/73). These implementation
stories have separate acceptance criteria and need no general scripting API
for their first delivery.

Defer an embedded interpreter, an IPC daemon and the AppleScript adapter.
Reconsider embedding only when a representative measured workload needs
in-process repeated host calls or a distribution requires a bundled script
language. Reconsider local IPC when a workflow must submit jobs to an already
running desktop and observe that process's job ownership. Reconsider AppleScript
when there is a concrete Script Editor workflow requiring incoming application
commands that the headless CLI and native Shortcuts cannot cover. Each route
would use the same typed operation and terminal records.

The [engine comparison](reference/automation-engines.md),
[AppleScript evaluation](reference/automation-applescript.md), and
[prototype and measurements](reference/automation-probe.md) support this
decision. They cover the research in
[#15](https://github.com/stokaro/arcforge/issues/15) and #68–#72. The example
and research job protocol have no installed command or compatibility promise.
