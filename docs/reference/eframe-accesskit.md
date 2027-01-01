# AccessKit for secondary windows

ArcForge uses eframe's Metal integration with the native shell on macOS
11 and later, and Glow on older macOS, Windows, and Linux. The published
eframe 0.38.1 crate registers AccessKit for the root window.
Settings and detached previews run in their own native viewports, so each
needs an adapter for its own window and event routing.

The local copy under [vendor/eframe](../../vendor/eframe) comes from the
[eframe 0.38.1 package](https://crates.io/crates/eframe/0.38.1) at upstream
revision [`4c9460b6`](https://github.com/emilk/egui/tree/4c9460b644b27168d16fdadf646f4390aab2250f/crates/eframe).
The original registry package SHA-256 is
`a824764eaf4d7d9752c4642a54c105f0cbe35068823520b0120604b1b15f03fe`.
ArcForge retains the package source, data, manifests, provenance, and full
[upstream MIT terms](../../vendor/eframe/LICENSE-MIT).

The local changes are in
[`src/native/glow_integration.rs`](../../vendor/eframe/src/native/glow_integration.rs)
and [`src/native/wgpu_integration.rs`](../../vendor/eframe/src/native/wgpu_integration.rs).
Both attach the adapter while the child window is hidden when it can be shown
without changing the requested focus behavior. Events route by the live native
window ID. Tracking active adapters keeps egui's shared accessibility switch
enabled while any window still has an accessibility client.

In [`src/native/epi_integration.rs`](../../vendor/eframe/src/native/epi_integration.rs)
a key pressed with Super, the Windows key, is not passed to egui on Windows and
Linux. egui has no flag for that key and would act on the key alone
([#729](https://github.com/stokaro/arcforge/issues/729)).

In the same file a focus event on macOS gets the state that AppKit reports for
the window. winit 0.30.13 sends a "focus lost" for each new window, and that
event can come after the window got the keyboard (winit issue 4371).
egui-winit asks the window itself, but passes the event to AccessKit as it is.
ArcForge then had no focused element after 4 of 24 starts on macOS 26, until
the user went to another app and back
([#752](https://github.com/stokaro/arcforge/issues/752)). Run the unit tests
of both changes with `cargo test --lib --no-default-features --features
accesskit,default_fonts,glow` in a copy of the directory outside the workspace.

The local [`App::uses_app_callbacks`](../../vendor/eframe/src/epi.rs)
lets an application own state for a deferred native viewport on the main
thread. During a UI pass, both renderers associate `Frame` with that
window and send activation tokens back to the window that requested them.
Input collected while the root is hidden waits for its next UI pass.
Non-painting logic stays with the root. This is a prerequisite for the
independent document windows in [#50](https://github.com/stokaro/arcforge/issues/50).

Both renderers also answer the repaint request of a deferred window that is
minimized or covered. egui passes on no further request for a window before it
has answered the last one, and eframe skipped such windows. A window in the Dock
then never got the pass that `ViewportCommand::RequestPaintWhileHidden` asks
for ([#969](https://github.com/stokaro/arcforge/issues/969)). The
[macOS check](../../scripts/check_macos_minimized_windows.py) covers it.

Both renderers also lend the live immediate viewport's window, or its handle,
during its UI callback (`src/native/immediate_window.rs`). The scoped window is
tied to the viewport ID and is cleared when that callback ends. ArcForge uses it
to install the AppKit Quick Look view into the detached preview without taking
ownership of eframe's window or looking it up by title. On Linux the questions
of New Archive belong to its window this way
([#1124](https://github.com/stokaro/arcforge/issues/1124)).

The macOS main window presents with AppKit transactions for the lifetime of
each Metal surface. This keeps the native sidebar materials and archive
content in the same transaction. The feature `macos-transactional-present` of
the local eframe turns it on with egui-wgpu's `set_present_with_transaction`
right after the surface of the window exists, and keeps it on for each frame.
egui-wgpu sets it again when it replaces a lost surface. Changing the mode
on a live surface during the slide could leave the main thread waiting for a
drawable for about one second on physical Retina. [Physical timing and samples](../../screenshots/macos-transactional-workspace/README.md#physical-retina-pane-toggles)

Until egui 0.38 ArcForge had its own copy of egui-wgpu for this
([#959](https://github.com/stokaro/arcforge/issues/959)). The auxiliary windows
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

## Outline rows and panes on macOS

A row of an `NSOutlineView` reports whether it is open, its level and its
index. VoiceOver speaks them. accesskit_macos 0.27.3, the newest release on
2026-12-24, passes none of the three on ([#715](https://github.com/stokaro/arcforge/issues/715)).

It also gives a pane the role `AXUnknown`. The VoiceOver cursor passes over
such an element and everything inside, so it reached neither the archive list
nor Files ([#717](https://github.com/stokaro/arcforge/issues/717)).

The local copy under [vendor/accesskit_macos](../../vendor/accesskit_macos)
comes from the [accesskit_macos 0.27.3 package](https://crates.io/crates/accesskit_macos/0.27.3)
at upstream revision [`6d0a5fef`](https://github.com/AccessKit/accesskit/tree/6d0a5fef47a2b4a4395b8689eb6db9d35874f7f8/adapters/macos).
The original registry package SHA-256 is
`1b39619ee890fc2143aea1eb3463c27a7bbf345c8d26d3e95ccb7493f1fa70e8`.
The crate is **MIT OR Apache-2.0**, and its accessibility abstraction derives
from Chromium under a BSD license. The package holds no license files, so
[LICENSE-MIT](../../vendor/accesskit_macos/LICENSE-MIT),
[LICENSE-APACHE](../../vendor/accesskit_macos/LICENSE-APACHE) and
[LICENSE.chromium](../../vendor/accesskit_macos/LICENSE.chromium) come from
the repository at the same revision.

The local changes:

- [`src/node.rs`](../../vendor/accesskit_macos/src/node.rs): a tree item
  answers `isAccessibilityDisclosed`, `setAccessibilityDisclosed:`,
  `accessibilityDisclosureLevel` and `accessibilityIndex`. Level and index
  count from zero, as AppKit counts them. Each is offered only when the
  application sets it, so a file has no open or closed state. With a state of
  "not open", VoiceOver called every file collapsed. Opening or closing sends
  the Expand or Collapse action, and the row reports the new state at once, up
  to one second before the application confirms it. VoiceOver reads the state
  back right after its request. While it was the old one, VoiceOver asked
  again, and the second request closed the folder
  ([#767](https://github.com/stokaro/arcforge/issues/767)).
  [`src/context.rs`](../../vendor/accesskit_macos/src/context.rs) keeps the
  request. An open row with a number of items also
  answers `accessibilityDisclosedRows`, and for that array
  `accessibilityArrayAttributeCount:` and
  `accessibilityArrayAttributeValues:index:maxCount:`. A pane is an `AXGroup`.
  A tree answers `accessibilityColumns` and `accessibilityVisibleColumns` with
  one column. `setAccessibilityFocused:` makes the view the first responder of
  its window before it sends the Focus action, as an AppKit view does, and
  `isAccessibilityFocused` is true only while the view is the first responder.
  ArcForge has AppKit controls beside the view, and they kept the keyboard
  ([#761](https://github.com/stokaro/arcforge/issues/761)).
  A splitter answers `accessibilityPreviousContents` and
  `accessibilityNextContents` with the element next to it on each side.
  VoiceOver called every divider "collapsed on left" without them. A closed
  pane has no element, so its divider is still called collapsed. A list box
  option is static text on macOS, and VoiceOver reads neither the selected
  state nor the role description of one. The option now has both as its title,
  which VoiceOver reads after the name: "Documents selected, folder". The name
  stays the value of the element.
- [`src/outline_column.rs`](../../vendor/accesskit_macos/src/outline_column.rs):
  that column, an `AXColumn` without a name that covers the tree.
  [`src/context.rs`](../../vendor/accesskit_macos/src/context.rs) tells
  clients that the column is gone when its tree is.
- [`src/filters.rs`](../../vendor/accesskit_macos/src/filters.rs): a pane
  without a name is left out and its contents take its place, because a group
  without a name is an empty stop for VoiceOver. A tooltip is left out with its
  contents: macOS has no element for it, and as a child of its control it made
  VoiceOver call the control a group
  ([#747](https://github.com/stokaro/arcforge/issues/747)). The reason why a
  command is off is also the description of its button, which is `AXHelp`.
- [`src/event.rs`](../../vendor/accesskit_macos/src/event.rs): a tree item
  posts `NSAccessibilityRowExpandedNotification` or
  `NSAccessibilityRowCollapsedNotification` when its state changes.
- [`tests/integration/outline_rows.rs`](../../vendor/accesskit_macos/tests/integration/outline_rows.rs):
  tests of the row's answers and actions and of the column. They do not cover
  the notifications.
- [`tests/integration/panes.rs`](../../vendor/accesskit_macos/tests/integration/panes.rs):
  tests of both kinds of pane and of their frames. An element without bounds
  has an empty frame, so ArcForge gives its panes bounds.
- [`tests/integration/splitters.rs`](../../vendor/accesskit_macos/tests/integration/splitters.rs)
  and [`tests/integration/options.rs`](../../vendor/accesskit_macos/tests/integration/options.rs):
  tests of what a splitter has beside it and of what an option says.
- [`tests/integration/focus.rs`](../../vendor/accesskit_macos/tests/integration/focus.rs):
  a test of the keyboard between an AppKit button and the view.
- [`tests/integration/tooltips.rs`](../../vendor/accesskit_macos/tests/integration/tooltips.rs):
  a button is the same element with and without its tooltip. Run the tests with
  `cargo test` in a copy of the directory outside the workspace.

The rows that an open row discloses are not complete: a virtualized list has no
elements for the rows outside its viewport. The array has the elements that
exist, and its count is the number of items directly in the folder, which the
application sets as the size of the row's set. In an AppKit window without
ArcForge, VoiceOver on macOS 15.8 and 26.7 said that count ("40 items
enclosed") for a folder with three rows. Without the third method, a client
that read the array in parts got an error, because the array is shorter than
its count.

VoiceOver enters an outline without a selected row only if the outline has a
column, its rows have cells, or a row has the keyboard. Otherwise it says "No
selection." and stays on the outline
([#746](https://github.com/stokaro/arcforge/issues/746)). This was measured on
macOS 15.8 and 26.7 in an AppKit window without ArcForge, with one of these
parts at a time. With a column the cursor goes to the row, so VoiceOver still
says its state and its number of items. With a cell it goes to the cell and
says only the name. In the archive list VoiceOver then selects the row with a
click, as it selects a row of a native outline, and the list takes the keyboard
([#753](https://github.com/stokaro/arcforge/issues/753)). The rows of Files
offer no selection, and the local copy adds no setter for `AXSelectedRows`:
with one, VoiceOver selected each row that its cursor reached, and in Files
that opens the folder or the archive.

A native row also reports the row that discloses it. ArcForge leaves that out:
the row can be outside the viewport, and VoiceOver said the same without it. A
native row has no `AXExpanded` attribute, so ArcForge adds none. Remove the copy
when a release of accesskit_macos reports the same state, the same number and
the same groups.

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
