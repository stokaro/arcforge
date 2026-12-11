# macOS baseline for issue #334

Recorded on 2026-12-02 against [`3717d2c5267229d702c22b034e3779f460f0e6f0`](https://github.com/stokaro/arcforge/commit/3717d2c5267229d702c22b034e3779f460f0e6f0), tree `a7b1cdddedba9fac6dbcbf6cf6c1d5f70c9bd982`. It includes [#329](https://github.com/stokaro/arcforge/pull/329) and [#332](https://github.com/stokaro/arcforge/pull/332). The #332 head `811d17ef9b9725ab50755695fb9586b63d597229` has the identical tree. Local `cargo xtask check` passed against that tree on macOS 27.2.1 ARM64, build `26B131`, AppKit `2775.20.133`. The locked stack is eframe/egui 0.37.0, winit 0.30.13, direct objc2-app-kit 0.3.2, and rfd 0.18.0. [Source lockfile](../../../../Cargo.lock)

The [#329 native matrix](https://github.com/stokaro/arcforge/actions/runs/46769770127) completed successfully. The [#332 native matrix](https://github.com/stokaro/arcforge/actions/runs/46773472701) was still running when the owner merged. It already reported failed format/layers/Clippy/tests/build steps on Linux ARM64 and Windows ARM64 and x64. Keep the exact checks and captured environments with each result. Earlier scene captures establish specific behavior at the revisions named in their galleries.

## Window and surfaces

| Behavior to preserve | Implementation and reason | Evidence |
| --- | --- | --- |
| Unified titlebar, traffic lights, archive proxy and title, active/inactive presentation, native window and toolbar commands | AppKit owns the chrome. `Shell`, `ShellTarget`, and `Action` install `NSToolbar` and `NSMenu`, pass typed commands, and update selected and unavailable states with the desktop host. Use `contentLayoutRect` to keep archive content aligned. [Native shell](../../../../crates/platform-macos/src/macos.rs) · [Host adapter](../../../../apps/arcforge/src/platform.rs) | Full WindowServer captures of normal, dark, empty, and compact workspaces. [Workspace gallery](../../../../screenshots/workspace-refinements/README.md) · [Appearance gallery](../../../../screenshots/system-appearance/README.md) |
| Toolbar visibility, Icons Only, Icons and Text, Text Only, customization and overflow. Search is recoverable through Find | AppKit’s toolbar identifier and autosave keep placement and label mode. Find restores a hidden toolbar or removed field. Use the standard Sidebar item and tracking separator. Move the same standard item to a leading position when the tracked space cannot fit it. [Native shell](../../../../crates/platform-macos/src/macos.rs) · [Design decisions](../../../../docs/reference/betterzip-6.md) | Source and gallery establish controls. Reopening a window after customizing it needs a fresh test on each relevant release. |
| Files and Inspector material extends through the chrome; active and inactive backgrounds respond to the scene and system appearance | An AppKit split view is a sibling of the Winit drawable. The system’s behind-window material and main-window state control blending. macOS 26 insets the floating sidebar; macOS 27 uses edge-to-edge backing and a semantic system window color overlay in the active state. Resolve the semantic color at draw time. [Surface implementation](../../../../crates/platform-macos/src/macos/sidebar_surface.rs) | The owner compared the real composited display over black and white, with a second application active for the inactive samples. A same-app panel may leave the document main. A client framebuffer omits the material behind the renderer. Use the [native window capture](../../../../docs/native-captures.md). |
| Pane widths remain stable through compact layouts and reopen. Toggles reverse in flight, finish in about 250 ms, and apply immediately with Reduce Motion | One transition controls rendered widths and native split geometry. Measure the arranged view’s trailing edge. On macOS 26 its width can be 8 pt smaller than the divider position. Preserve desired widths while applying display clamps to keep archive content usable. [Pane layout](../../../../crates/ui-egui/src/side_pane.rs) · [Native surface](../../../../crates/platform-macos/src/macos/sidebar_surface.rs) | Scene 63 covers both pane commands, restoration and text selection. Local Retina motion and hosted reduced motion are distinct records. [Workspace gallery](../../../../screenshots/workspace-refinements/README.md) |
| System fonts, tuned Retina coverage, semantic selection and disclosure, system file icons, quiet separators | Keep system regular and semibold faces. Use native-size row and icon metrics and raw macOS glyph coverage for the measured path. A folder with child folders gets the alternate system folder icon. Files clips or fades the visual name while preserving its underlying title. [Typography](../../../../crates/ui-egui/src/typography.rs) · [Icon bridge](../../../../crates/platform-macos/src/macos/file_icons.rs) | The 1× macOS 26 and 2× macOS 27 comparison uses actual AppKit list text and complete-word widths. Earlier gamma enhancement made edge pixels heavy. [Type comparisons](../../../../screenshots/native-type-metrics/README.md) · [Archive table](../../../../screenshots/macos-archive-table/README.md) |

## Workflow details that affect regressions

- **Files and archive navigation.** Files retains pinned locations, their order, and the intended folder through permission prompts and background refresh. Search and refresh belong to Files. A click on the current archive clears its entry selection and restores Archive Info. The archive path accepts a single click, and Back and Forward share the history. Keep selected row identity when sorting or changing presentation. Retain the full-path List alongside Flat List, Outline, Columns, and Icons. Preserve text focus when a table or pane changes. [Workspace](../../../../crates/ui-egui/src/lib.rs) · [Preferences](../../../../crates/ui-egui/src/preferences.rs) · [Archive table evidence](../../../../screenshots/macos-archive-table/README.md)
- **Selection and native menus.** Blank-space clicks clear entry selection. Dragging from blank space can select multiple items, and Shift-drag adds a rectangle to the current selection. Native macOS secondary click on a different row outlines the action target and preserves the existing selection. The menu dispatches against the target or existing selection according to the interaction. Native text editors own their edit operations. For Undo and Redo, require the actual `NSTextView` first responder before using the native editor chain. A dynamically subclassed Winit window can claim the selectors while workspace history is the intended target. [Row menus](../../../../crates/ui-egui/src/row_menu.rs) · [Native responder bridge](../../../../crates/platform-macos/src/macos.rs) · [Context menu captures](../../../../screenshots/archive-context-menu/README.md)
- **Preview.** The selected basename heads the Inspector. The preview gets roughly half the available height in the default tabbed presentation, then attributes and a collapsed metadata disclosure. Expanded details scroll. Info carries integrity details and Hex retains its own view. Separate preview opens from the heading or Space and focuses its own window. Selection and copy in text or hex stay inside that window. Shared CRC-checked payloads back the text, hex, image, and PDF views. The automatic limit is 25 MiB, and an explicit on-demand request is bounded at 64 MiB. Keep complete large text virtualized, preserve tabs while loads resolve, and provide hex access when a file has no renderer. [Inspector and preview](../../../../crates/ui-egui/src/lib.rs) · [Preview evidence](../../../../screenshots/preview-limits/README.md) · [Renderer provenance](../../../../docs/reference/pdfcraft-renderer.md)
- **Native overlay order.** Actual AppKit search, preview opener, and segment controls live above egui. Overlay geometry must use window/native coordinates and the right zoom. Reserve space for the matching native view only after confirming the AppKit shell owns it. Suppress overlays over workspace modals and outside clipped ranges. A visible custom button needs its own click and accessible name on the portable paths. Files tooltips need enough contrast and placement away from the native search field. [Shell synchronization](../../../../apps/arcforge/src/platform.rs) · [Inspector captures](../../../../screenshots/macos-inspector-preview/README.md)
- **Settings and filename review.** `Command-,` opens the AppKit Settings window, a modeless window with a list of pages. Filename fallback is a document-scoped draft on its Opening Files page. Review compares old and proposed paths before Apply and discards the draft on document change. Reset asks in an alert. The Help menu's search field finds commands. Filename interpretation and staged UTF-8 conversion share reviewed scope, collisions, diagnostics and the archive-specific remembered choice. Retain `NSTextView` editing and sheet focus on cancel. [Settings](../../../../crates/platform-macos/src/macos/form/host.rs) · [Filename sheet](../../../../crates/platform-macos/src/macos/filename_review.rs) · [Filename review gallery](../../../../screenshots/macos-filename-review/README.md)
- **Native file handling and document lifecycle.** Open, Save and destination panels are native. Open With uses Launch Services associations and system application icons. Verified bytes go to a temporary copy for the external application. Staged edits, source conflicts and pending extraction stay actionable. A nonblocking preview must not insert the idle status bar and move a row under a double-click. Save, Discard and Cancel preserve the transactional document workflow. [Open file evidence](../../../../screenshots/zip-file-open/README.md) · [Lifecycle evidence](../../../../screenshots/zip-document-lifecycle/README.md) · [Archive contract](../../../../docs/zip-browser.md)



## Packaged pane material on macOS 26

On the packaged `77c4f90f` workspace, the original side panes kept a stable tint
while the background and foreground app changed. In that session the plain
AppKit sidebar effect responded to the background.
[Original frames and measured control](../../../../screenshots/macos-sidebar-material/README.md)

The later `7c0beade` package used the native split-view background. On hosted
Retina at 2×, active, inactive, and reactivated samples in both panes matched
the AppKit control in both appearances. Both panes also restored their tint
after native toggles. The [P1 closeout replay](../../../../screenshots/parity-replay-2x/README.md)
repeats toggles, held dividers and marquee at virtual 2×. Physical Retina
compositor cadence is the manual check [#693](https://github.com/stokaro/arcforge/issues/693).
[Split-view backing replay and frames](../../../../screenshots/macos-sidebar-material/README.md#system-background-in-the-native-split-view)

## Packaged document replacement

On hosted macOS 26.7.2 at measured Retina 2×, both appearances of the clean
`77c4f90f` package preserved the scrolled Outline, selected entry, and exact
Preview text when the owned Open panel was canceled. After replacing the
archive in the same window, the first row returned to its original position,
Archive Info replaced the old preview, and keyboard navigation opened a
Preview with the new bytes. Escape returned focus to the archive after both
Preview sessions. [Native frames and results](../../../../screenshots/archive-open-scroll/README.md#macos-retina-with-a-selected-file)

The same path passed in Light and Dark with the packaged AppKit Settings
appearance correction. The Cancel and successful replacement checks measured
the same row positions as the earlier replay.
[Retina follow-up](../../../../screenshots/archive-open-scroll/README.md#retina-replay-after-the-appkit-appearance-fix)

## Packaged toolbar and workspace Settings persistence

On the `34d194ba` ARM64 package, native AppKit customization and workspace
Settings persisted after relaunch on hosted macOS 26.7.2. The Light 1× and
Dark 2× replays verified Search removal and Text Only after Quit, the restored
default set and Icons Only after another relaunch, and Folders First until
Reset. Cancel retained the saved preference. Confirming Reset kept settings
owned by newer versions, returned focus, and preserved the ZIP bytes.
[Composed frames and replay reports](../../../../screenshots/toolbar-settings/README.md#relaunch-and-workspace-settings-on-the-desktop-parity-package)

The follow-up 2× replay confirmed that the Settings panel and its Reset sheet
use Dark when the archive does. After Reset, both follow the system again.
[Settings appearance replay](../../../../screenshots/toolbar-settings/README.md#settings-and-reset-follow-the-archive-window)

## Limits of this evidence

- The committed galleries record fixtures, revisions, sessions, and capture coverage. Current local tests cover workspace behavior, including the portable preview-opener click. Current macOS composition, active/inactive rendering, toolbar autosave, physical mouse navigation, and every capture scenario need replay after changes affecting them.
- The inspector’s integrated variant has a different presentation path. Keep both paths functional and measure duplicate or hidden controls in the relevant variant.
- The Fork reference showed similar ordering of major work areas and tools on macOS and Windows, with platform-specific chrome, menus, selection, and tab styling. This is a layout observation from supplied images. Keep private reference contents out of the evidence set.
- Nested archive navigation and rich HTML/Markdown rendering are future features. Treat disabled placeholders and proposed behavior as outside the frozen functional matrix until implemented.
