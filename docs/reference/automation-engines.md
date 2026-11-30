# Portable scripting engine comparison

For the observed two-archive batch, a client can discover capabilities,
list, retain exact IDs and extract with a frozen policy through the CLI.
Python is a concise external client when available. Shell users can invoke
the same operations, but need a JSON reader and must preserve every argument
as a separate value. External JavaScript can spawn the CLI using a native
runtime, but JavaScript strings alone are insufficient for arbitrary Unix
bytes or Windows path units. Use a lossless native value at the boundary.
None of these external runtimes is required to install or use ArcForge.

An in-process language would simplify batching without repeated process
startup. It would also add distribution, cancellation and trust boundaries.
A VM instruction or memory limit does not bound blocking Rust/C host
calls or contain a native failure. A host must apply independent ArcForge
resource limits, route archive I/O to workers, and treat the VM's main thread
affinity, ownership and panic policy as part of the design.

| Candidate configuration | Fit and cost |
| --- | --- |
| Current CLI and versioned extension | Native argv, separate stdout/stderr, exit status and offline use. Several child launches for a batch. Current commands return structured terminal results, with varying schemas. Cooperative process cancellation and framed progress are future transport work. |
| mlua 0.12.3 with `lua54,vendored,async` | Lua tables and errors suit compact loops. The Rust binding uses Lua's C API, native compilation and scoped host objects. The count hook and allocator budget apply to VM work. Async host functions yield only when host code cooperates. |
| mlua 0.12.3 with `luajit,vendored,async` | Same binding and an older Lua language lineage. Disable JIT when relying on instruction hooks, since compiled code can skip those hooks. Native build and executable memory policy are extra conditions. |
| mlua 0.12.3 with `luau,async` | Luau uses separate C++ sources and interrupt/sandbox controls. Keep JIT and native modules off. Sandbox libraries and interrupts remain language-level controls. Luau's type tooling does not validate a Rust request. |
| Rhai 1.27.0 with `std,no_module` | Small Rust embedding API, script-position errors and registered Rust types. Operation, stack and container limits plus a progress callback can stop script execution. An explicit worker must schedule blocking operations. No JavaScript promise event loop. |
| Boa 0.22.0, default features off | Rust ECMAScript engine with callable typed bridges, exceptions and a host-controlled job executor. Bound loop, recursion and scheduler work, and choose the module loader explicitly. Promise processing and GC add cost. Measure host retention independently of runtime limits. |
| rquickjs 0.14.0 with `std,futures` | QuickJS C engine with Rust runtime/context lifetimes, interrupt hook, runtime allocator and stack limits, and opt-in async support. Keep loader and native module features off. Promises require driving pending jobs. Check supported bindings and C toolchain per target. |
| AppleScript | Optional macOS application adapter. A scripting dictionary helps discovery in Script Editor, but Apple events address a running app and have distinct consent and packaging requirements. [Native evaluation](automation-applescript.md) |

Rhai is the first candidate to revisit for straightforward loops and typed
job calls. Lua 5.4 is relevant if Lua interoperability becomes a requirement.
LuaJIT adds complexity when reliable interruption matters. Luau would need
evidence that its language or tooling offsets the separate runtime and
distribution cost. Familiar JavaScript syntax alone does not justify a
promise executor and another engine. Boa is the candidate when Rust-only
implementation matters, and QuickJS when a measured size or compatibility
requirement merits C FFI. There is no workload that justifies V8 in this
experiment. See the [mlua source](https://docs.rs/crate/mlua/0.12.3/source/),
[Rhai resource limits](https://rhai.rs/book/safety/),
[Boa source](https://docs.rs/crate/boa_engine/0.22.0/source/), and
[rquickjs source](https://docs.rs/crate/rquickjs/0.14.0/source/).

## Pins and license inputs

The [resolution record](automation-engine-audit.json) comes from standalone
manifests and Rust 1.100.1. It lists active macOS arm64 dependency versions
and declared licenses, including build inputs. It does not add dependencies
to ArcForge. These are inspected candidate manifests and a snapshot of
dependency resolution. Expected future package cost is not a measurement.

| Published crate and source revision | Manifest MSRV and license | Resolved inputs |
| --- | --- | --- |
| [mlua 0.12.3](https://github.com/mlua-rs/mlua/tree/cbd45a79ffdcf424314eaf43b51dcb6807ef5297) | Rust 1.88, MIT | `mlua-sys 0.14.0`, `lua-src 551.1.1` (Lua 5.4.9 with `lua54`), `luajit-src 210.7.5+63c8f1a` and `luau0-src 0.24.1+luau748`; all MIT. The shared vendored feature resolves both Lua source packages. The selected sys feature determines which implementation is built |
| [Rhai 1.27.0](https://github.com/rhaiscript/rhai/tree/aaf90906bfa7eae090fc236b8572a67528cab3ed) | Rust 1.66, MIT OR Apache-2.0 | Includes `smartstring 1.0.1` (MPL-2.0+) on the resolved graph |
| [Boa 0.22.0](https://github.com/boa-dev/boa/tree/337a3668a0dc86dd401ea20906e782249a64a228) | Rust 1.91, Unlicense OR MIT | Separate parser, GC, AST, string and interner components. Unicode-3.0 ICU data dependencies remain in the graph with default features off |
| [rquickjs 0.14.0](https://github.com/DelSkayn/rquickjs/tree/d7ef5eeae702fea24c03643064de454f1c1dd4b0) | Rust 1.87, MIT | `rquickjs-core` and `rquickjs-sys` 0.14.0 include the QuickJS source distribution. The build compiles C code with target-appropriate bindings |

For an adoption trial, resolve each variant in a separate Cargo package
using the exact version and feature list in the record. Run
`cargo metadata --locked --format-version 1 --filter-platform TARGET`
after generating the study lockfile. Compare any updated dependency
resolution and audit actual redistributed notices for the selected binary
and its native sources. Package sizes, clean build time, dependency
count, time to first batch and peak RSS should be compared with the
same release flags, provider operations and a fixed fixture before adopting
an engine. See the [measurement harness](automation-probe.md).

## Portability evidence

`Expected` below means the manifest MSRV fits Rust 1.100.1 and the named
toolchain should be able to attempt a build. No candidate engine was built
or run during this comparison. The published API, bindings and features
are source evidence. The CLI/typed prototype's six targets run through
the repository's [native CI](../../.github/workflows/ci.yml).

| Native target | Local prototype | Rhai and Boa prerequisites | Lua family prerequisites | QuickJS prerequisites |
| --- | --- | --- | --- | --- |
| macOS arm64 | Built and ran | Apple linker, Rust | Clang, SDK. LuaJIT executable memory policy pending | Clang, matching committed bindings or Clang bindgen |
| macOS x86_64 | CI runtime job | Apple linker, Rust | Clang, SDK, check LuaJIT memory layout constraints | Clang, matching bindings or bindgen |
| Windows x86_64 | CI runtime job | MSVC linker, Rust | MSVC, assembler/build tools for selected LuaJIT build | MSVC and target bindings or bindgen |
| Windows arm64 | CI runtime job | ARM64 MSVC linker, Rust | ARM64 native toolchain, LuaJIT build and runtime unknown | ARM64 MSVC and target bindings or bindgen, unverified |
| Linux x86_64 | CI runtime job | Rust and native linker | Compiler, assembler where used, C++ toolchain for Luau | C compiler and target bindings or bindgen |
| Linux arm64 | CI runtime job | Rust and native linker | ARM64 compiler, C++ for Luau, LuaJIT execution policy unverified | C compiler and target bindings or bindgen |

The typed and CLI paths exercise duplicate-ID selection, resource limits
and revalidation independently of the language. Adding an engine would
require repeating those scenarios with controlled imports, bounded
native calls and actual six-target build and runtime evidence. The
[decision](../automation.md#decision) defers embedding on the current
workload.
