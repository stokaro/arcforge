# winit source

ArcForge builds `winit` 0.30.13 from the
[`arcforge/document-launch-activation` branch of stokaro/winit](https://github.com/stokaro/winit/tree/arcforge/document-launch-activation),
a fork of [rust-windowing/winit](https://github.com/rust-windowing/winit).
The root `Cargo.toml` replaces the crates.io release through
`[patch.crates-io]` with a pinned commit of that branch.

| Item | Value |
| --- | --- |
| Upstream base | tag `v0.30.13`, commit `e9809ef` |
| Pinned commit | `081b92fceb706d173281f8488f537de16d11c7c1` |
| License | Apache-2.0, unchanged ([`LICENSE`](https://github.com/stokaro/winit/blob/081b92fceb706d173281f8488f537de16d11c7c1/LICENSE)) |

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
   input method passes on during a composition commits no text that starts
   with a control character. `Xutf8LookupString` returns U+001B for Escape,
   which winit committed into the text
   ([#694](https://github.com/stokaro/arcforge/issues/694)). GTK's XIM
   module has the same rule. A line break inside a longer commit stays. A
   unit test covers `committed_text`.
3. `src/platform_impl/linux/x11/event_processor.rs` and
   `src/platform_impl/linux/x11/util/input.rs`: an Escape that the input
   method returns unhandled during a composition resets the input context
   with `Xutf8ResetIC`, drops the returned text and ends the preedit. IBus
   over XIM leaves this cancel to the client, as GTK's text widgets reset
   the context on Escape; without it the reading stayed in the field (#694).
   Items 2 and 3 are proposed upstream in
   [rust-windowing/winit#4900](https://github.com/rust-windowing/winit/pull/4900),
   for the bug report
   [rust-windowing/winit#4899](https://github.com/rust-windowing/winit/issues/4899).
4. `src/platform_impl/windows/event_loop.rs`: a press right after
   `SetCursorPos` starts a click or drag where the cursor is
   ([#731](https://github.com/stokaro/arcforge/issues/731)). A button message
   now reports the cursor position it carries, because it can arrive before
   the `WM_MOUSEMOVE` of that position. A `WM_MOUSELEAVE` is dropped when the
   cursor is over the window again: while a button captures the mouse, Windows
   holds the message back, and it could come right after the next press and
   make egui give up the drag. "Over the window" means that the window
   answers `WM_NCHITTEST` with `HTCLIENT`: the title band that ArcForge draws
   inside the client rectangle answers `HTCAPTION`, and a tooltip stayed open
   when the pointer went there
   ([#745](https://github.com/stokaro/arcforge/issues/745)). winit's master
   branch carries the position in its button event.
5. `Cargo.toml`: `dpi` comes from crates.io, as in the published 0.30.13,
   instead of the repository's older in-tree copy. The resolved `dpi` stays
   0.1.2.

6. `src/platform/wayland.rs` and `src/platform_impl/linux/wayland/`: the
   active primary-button press can be claimed once for a drag from the main
   window surface. This exposes the compositor-issued serial, seat, and
   connection to ArcForge's Wayland data source. Releasing the button or
   losing pointer focus clears an unclaimed press. This is a downstream
   addition for the native drag-out workflow ([#62](https://github.com/stokaro/arcforge/issues/62)).
7. `src/platform/startup_notify.rs` and the Linux Wayland and X11 window
   implementations let a running window consume the launcher's startup
   notification ([#50](https://github.com/stokaro/arcforge/issues/50)).
   Wayland receives an activation request for that window's surface.
   X11 completes the startup notification for the chosen window.

The dependency set in `Cargo.lock` is otherwise identical to the crates.io
release. Drop the patch when an upstream release supplies the required input,
drag, and launch behavior and passes
`scripts/check_windows_marquee.ps1` and the step "pin folders" of
`scripts/check_windows_keyboard_workflow.ps1`, which cover item 4.
