# ArcForge actions in Shortcuts

`arcforge-shortcuts-macos` adds three actions to Shortcuts on the Mac (#73):
**Create Archive**, **Extract Archive** and **Test Archive**. They run in an
App Intents extension, `ArcForge.app/Contents/Extensions/ArcForgeShortcuts.appex`,
and do the work with ArcForge's shared core, so a shortcut gets the same
archives, checks and refusals as the desktop and the command line. How to use
them is in [Shortcuts on the Mac](../../docs/install-macos.md#shortcuts); why
they work this way is in the [decision record](../../docs/decisions/shortcuts.md).

## Layout

| Part | What it does |
| --- | --- |
| `swift/Intents.swift` | The actions, their parameters, choices and results, as Shortcuts shows them |
| `swift/Runner.swift` | Runs one request on a thread of its own, holds the files' access and an activity, reports progress and notices a cancel |
| `swift/Extension.swift` | The extension's entry point |
| `include/arcforge_shortcuts.h` | The C functions the Swift code calls |
| `src/abi.rs` | Those functions: the crate's only unsafe code |
| `src/lib.rs`, `src/create.rs`, `src/extract.rs`, `src/check.rs` | The request, the preset and settings, the work and its outcome |
| `src/watch.rs` | Decides from the extension's priority that Shortcuts stopped the run |

The Swift side passes a request as JSON and reads the outcome as JSON. Plain
`cargo build` and `cargo test` build and test the Rust part on any system;
`cargo xtask package` compiles the Swift files with the Xcode toolchain,
links them with the static library, and writes the metadata Shortcuts reads
with Apple's `appintentsmetadataprocessor`
([`xtask/src/package/shortcuts.rs`](../../xtask/src/package/shortcuts.rs)).
The metadata comes from a second compilation for macOS 26 with
`ARCFORGE_SHORTCUTS_METADATA`, which gives Format the empty default that
Shortcuts on macOS 26 needs; the extension is built for macOS 15
([decision](../../docs/decisions/shortcuts.md#actions)).

## Sandbox

The extension runs in the App Sandbox
([`ArcForgeShortcuts.entitlements`](ArcForgeShortcuts.entitlements)). Shortcuts
gives it access to each file and folder the shortcut passes, and to nothing
beside them. A temporary exception lets it read ArcForge's settings folder,
`~/Library/Application Support/ArcForge`, for presets and defaults; it writes
nothing there. It reads no saved password. The log lines carry the operation,
counts and error codes, never names or paths.
