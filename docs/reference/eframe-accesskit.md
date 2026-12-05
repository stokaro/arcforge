# AccessKit for secondary windows

ArcForge uses eframe's Metal integration with the native shell on macOS
11 and later, and Glow on older macOS, Windows, and Linux. The published
eframe 0.37.0 crate registers AccessKit for the root window.
Settings and detached previews run in their own native viewports, so each
needs an adapter for its own window and event routing.

The local copy under [vendor/eframe](../../vendor/eframe) comes from the
[eframe 0.37.0 package](https://crates.io/crates/eframe/0.37.0) at upstream
revision [`3c6eb826`](https://github.com/emilk/egui/tree/3c6eb8261c3293ad9c7ea1ed58487e038860ebef/crates/eframe).
The original registry package SHA-256 is
`9c5642501a65ca657d05f00c643a5c14ff2346cb3818032bfe23d58e1f8e5f84`.
ArcForge retains the package source, data, manifests, provenance, and full
[upstream MIT terms](../../vendor/eframe/LICENSE-MIT).

The local changes are in
[`src/native/glow_integration.rs`](../../vendor/eframe/src/native/glow_integration.rs)
and [`src/native/wgpu_integration.rs`](../../vendor/eframe/src/native/wgpu_integration.rs).
Both attach the adapter while the child window is hidden when it can be shown
without changing the requested focus behavior. Events route by the live native
window ID. Tracking active adapters keeps egui's shared accessibility switch
enabled while any window still has an accessibility client.

The macOS main window presents with AppKit transactions for the lifetime of
each Metal surface. This keeps the native sidebar materials and archive
content in the same transaction. The renderer applies that preference at
surface creation and again if a lost surface is replaced. Changing the mode
on a live surface during the slide could leave the main thread waiting for a
drawable for about one second on physical Retina. [Physical timing and samples](../../screenshots/macos-transactional-workspace/README.md#physical-retina-pane-toggles)

The local renderer copy uses the published [egui-wgpu 0.37.0 package](https://crates.io/crates/egui-wgpu/0.37.0).
Its registry metadata records revision `7c0b40402271e8d40cda69f87cf3c2617c2e4382`.
The original package had SHA-256 `0309cbe1febed48af5b974e4bcc424b35e9664863a4d402697147b57a488c864`.
The [shared MIT text](../../vendor/egui-wgpu/LICENSE-MIT) comes from the
pinned 0.37.0 release in the source notice inventory. The sole source change
is the root surface policy and reapplication on surface creation in
[`src/winit.rs`](../../vendor/egui-wgpu/src/winit.rs). The auxiliary windows
keep the original live-resize lifecycle. The web integration and the Glow
fallback retain their existing renderers.
The [native drag and auxiliary-window replay](../../screenshots/macos-transactional-workspace/README.md)
records the actual release-profile macOS behavior.

The [before replay](https://github.com/stokaro/arcforge/actions/runs/47216327448)
shows the Windows root window exposing controls while the secondary Settings
window reports zero descendants. This work belongs to
[#41](https://github.com/stokaro/arcforge/issues/41).
The [native Settings replays](../../screenshots/secondary-window-accessibility/README.md)
record the exposed controls and actions.
The [detached Preview replays](../../screenshots/wayland-detached-preview/README.md)
verify that AT-SPI can activate its Text and Hex toggle buttons on GNOME and
Plasma Wayland, with keyboard focus returning to the archive after Escape.

## Wayland immediate viewport redraws

An immediate child's UI runs in its parent's egui pass. A Wayland child that
fully covers the parent can still receive input and compositor redraws while
Wayland withholds the parent's frame callback. The patched Glow integration
runs the parent pass directly when such a live Wayland child needs a frame.
The child requests its own compositor frame callback when presenting, so
continuous repaint requests keep the normal Wayland pacing. The
[Wayland child window replay](../../screenshots/wayland-child-redraw/README.md)
records Settings and the detached preview in both appearances.

The Glow backend keeps the initial size configured by the Wayland compositor.
The viewport builder gives Winit an initial logical size that already includes
application zoom. Reapplying that requested size after the first configuration
would undo the compositor's work-area bounds. Separate size limits and later
resize commands use the existing paths.
