# winit source

ArcForge builds `winit` 0.30.13 from the
[`arcforge-0.30` branch of stokaro/winit](https://github.com/stokaro/winit/tree/arcforge-0.30),
a fork of [rust-windowing/winit](https://github.com/rust-windowing/winit).
The root `Cargo.toml` replaces the crates.io release through
`[patch.crates-io]` with a pinned commit of that branch.

| Item | Value |
| --- | --- |
| Upstream base | tag `v0.30.13`, commit `e9809ef` |
| Pinned commit | `94e21f06521732a94ce444f953e91e655894d316` |
| License | Apache-2.0, unchanged ([`LICENSE`](https://github.com/stokaro/winit/blob/arcforge-0.30/LICENSE)) |

## Modifications

1. `src/platform_impl/linux/x11/event_processor.rs`: an X11 input method
   preedit update with text starts the composition again, and an empty
   update ends it. IBus over XIM sends the preedit start once per input
   context, so after the first commit winit dropped every later preedit
   ([#686](https://github.com/stokaro/arcforge/issues/686)). The match moves
   into `ime_window_event` with a unit test. This is a backport of the
   change proposed upstream in
   [rust-windowing/winit#4887](https://github.com/rust-windowing/winit/pull/4887).
2. `src/platform_impl/linux/x11/event_processor.rs`: a key press that the
   input method passes on during a composition commits no control
   character. `Xutf8LookupString` returns U+001B for Escape, which winit
   committed into the text
   ([#694](https://github.com/stokaro/arcforge/issues/694)). GTK's XIM
   module does not commit control characters either. A unit test covers
   `committed_text`.
3. `src/platform_impl/linux/x11/event_processor.rs` and
   `src/platform_impl/linux/x11/util/input.rs`: an Escape that the input
   method returns unhandled during a composition resets the input context
   with `Xutf8ResetIC`, drops the returned text and ends the preedit. IBus
   over XIM leaves this cancel to the client, as GTK's text widgets reset
   the context on Escape; without it the reading stayed in the field (#694).
4. `Cargo.toml`: `dpi` comes from crates.io, as in the published 0.30.13,
   instead of the repository's older in-tree copy. The resolved `dpi` stays
   0.1.2.

The dependency set in `Cargo.lock` is otherwise identical to the crates.io
release. Drop the patch when a winit release contains the fix.
