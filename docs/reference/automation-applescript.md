# Incoming AppleScript commands

A native AppleScript adapter would receive Apple events sent by Script Editor
or another authorized sender. The adapter needs an original scripting
definition (`.sdef`) in the application bundle, scriptable bundle metadata
and an AppKit command bridge. Cocoa's script suite registry can map the
definition's command codes to `NSScriptCommand` subclasses. `NSAppleScript`
loads and executes a script from text or a URL. Loading it would add an
evaluator to ArcForge without creating a dictionary for callers.
[Apple's scripting registry](https://developer.apple.com/documentation/foundation/nsscriptsuiteregistry?language=objc),
[command class](https://developer.apple.com/documentation/foundation/nsscriptcommand)
and [script evaluator](https://developer.apple.com/documentation/foundation/nsapplescript)
document those boundaries.

The original BetterZip reference shows script source declaring archive
paths, actions and queue or transcript visibility. It establishes that
these are relevant user concepts. It supplies no evidence on observable
results, completion ordering, cancellation or credential behavior.

| Proposed terminology | Shared meaning |
| --- | --- |
| `capabilities` | Discover version, operations and variants, independent of the current selection |
| `open archive` | Open a file URL or resolved alias using explicit filename policy and return an opaque view ID |
| `entries of archive view` | Query records with IDs scoped to that view, including duplicate names |
| `extract entries` | Submit exact IDs with a destination file URL and frozen options, returning a job ID |
| `result of job`, `cancel job` | Read the immutable terminal result or request cooperative cancellation of that job |
| `show activity` | Optional delivery through the native window and existing job history, independent of headless execution |

The bridge retains native file references until Rust accepts the operation.
Validate Apple event argument types before building a typed request. Avoid
using aliases as long-lived identity when they may resolve to a different
file. Preserve the view ID for selected entries and have core revalidate the
source. Map a rejected request to a structured Apple event error without
secrets or arbitrary underlying paths. A partial result can include a native
output reference and sanitized incomplete-entry data. Credentials use the
[shared proposal](../automation.md#jobs-and-results).

Keep Cocoa object lifetimes and event handling in `platform-macos`. Take
the typed inputs out before dispatching to a bounded operation worker.
Reply with a job ID promptly so Script Editor can use explicit wait and
cancellation. If a later version supports suspended command replies,
Apple's SDK requires matching suspension and resumption. Route AppKit work
back to the main thread and release the command after one reply. Do not
pin an AppKit command across arbitrary Rust worker execution.

## Bundle and consent evidence

A native adapter needs a stable bundle identity, the scripting definition
as a resource, `OSAScriptingDefinition` and `NSAppleScriptEnabled` in the
app bundle, registered command handlers, and packaged tests for both
supported macOS architectures. Retain AppKit's ordinary lifecycle and
the existing bundle ID. Apple documents the [scriptable key](https://developer.apple.com/documentation/bundleresources/information-property-list/nsapplescriptenabled?changes=_4)
and the archived [dictionary format and bundle placement](https://developer.apple.com/library/archive/documentation/LanguagesUtilities/Conceptual/MacAutomationScriptingGuide/AboutScriptingTerminology.html).

The sender's identity matters for Automation consent when it sends to
another application. Apple's [Apple Events entitlement](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.security.automation.apple-events)
and [usage description](https://developer.apple.com/documentation/bundleresources/information-property-list/nsappleeventsusagedescription)
describe the sending app. Receiving events alone does not justify adding
outgoing Apple Events authority to ArcForge. A future adapter should
test normal packaged launch and Script Editor discovery, consent granted
and denied, and cancellation from a clean user account without editing
TCC or security settings.

| Evidence | Result |
| --- | --- |
| macOS 27.2.1 arm64, Xcode macOS 27.2 SDK | SDK headers confirm the receiving and suspending APIs, and the evaluator is separate |
| `osascript -e 'return version of AppleScript'` | AppleScript 2.8 executed locally without an interprocess request |
| `sdef /System/Applications/TextEdit.app` in the shell sandbox | Dictionary lookup failed with `-10827`; this environment supplies no positive dictionary discovery evidence |
| Installed ArcForge dictionary, event delivery, denial, signing and app upgrade | Unverified on arm64 and Intel. ArcForge has no receiving adapter to exercise |

Defer the optional adapter until a user has a workflow that needs application
events. The first slice would ship capability discovery and a read-only
listing through the real core, with typed file references, a stable bundle
and default-denied behavior tested in normal Script Editor and
`osascript`. Add extraction and explicit jobs only after that path proves
normal consent, lifetime, and results. That limits ongoing maintenance to
dictionary compatibility, Cocoa event conversion, bundle tests and native
policy reviews. [Architecture decision](../automation.md#decision)
