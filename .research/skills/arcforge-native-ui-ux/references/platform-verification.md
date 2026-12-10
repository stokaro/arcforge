# Platform conventions and verification

Official guidance reviewed on 2026-12-02. Treat design guidance and observed ArcForge behavior as separate records.

| Desktop | Apply to ArcForge | Verify in a real session |
| --- | --- | --- |
| macOS | Preserve the integrated AppKit titlebar, semantic sidebar, native application menus, sheets and panels, text responders, and customization. Retain the preview’s independent scroll and the document’s selection and focus. [Apple HIG](https://developer.apple.com/design/human-interface-guidelines/designing-for-macos) | Capture active and inactive Aqua and Dark Aqua, one standard and one compact or zoomed workspace, normal and reduced motion, and a high-density window. Exercise the installed controls and system panels. Record whether AppKit insets the sidebar. |
| Windows | Keep `File`, `Edit`, `View`, and `Help` as native commands. Group actions, use visible labels for frequent commands, and retain tab navigation and tooltips. Confirm fit in enabled and disabled states. Use system window chrome, Shell icons, file pickers, and owned Task Dialogs. [WinUI 3 Gallery](https://github.com/microsoft/WinUI-Gallery) · [Windows design](https://learn.microsoft.com/en-us/windows/apps/design/) · [Command bars](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/command-bar) | Test a Windows desktop as well as native CI. Capture the composed window and attached `HMENU`, with high contrast and 100% and 200% Windows display scaling where available. Move the window between scaled displays when available. Verify submenu icons and disabled commands in an empty document. |
| GNOME | Keep a compact primary-action area with navigation at the start and utility commands grouped together. Live menu and search affordances must remain reachable. Respect the active GTK theme, desktop system icons, and owned GNOME dialogs. [GNOME header bars](https://developer.gnome.org/hig/patterns/containers/header-bars.html) · [GNOME dialogs](https://developer.gnome.org/hig/patterns/feedback/dialogs.html) | Use GNOME Wayland and a supported X11 session. Record compositor, GTK/libadwaita and portal backend versions, scale, accent, appearance, and window ownership. Check cancel and parent focus restoration. |
| KDE Plasma | Preserve a visible menu and contextual toolbar, leading navigation, and trailing contextual preview. Use Plasma settings and the KDE file chooser or Qt-owned alerts. The existing kdialog adapter handles supported X11 questions; other cases can reach the GTK fallback. [KDE layout and navigation](https://develop.kde.org/hig/layout_and_nav/) · [Adapter](../../../../crates/ui-egui/src/kdialog.rs) · [KDE alert gap #210](https://github.com/stokaro/arcforge/issues/210) | Use Plasma Wayland and the supported X11 path. Record KWin, Qt, desktop theme and portal backend, including focus after native cancellation. Capture and test separately from GNOME. |

Use the [FileChooser portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.FileChooser.html) and [Settings portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Settings.html) where available. Discover the active backend and supported interface version. Verify a missing portal or unsupported setting takes a working fallback. A GTK-backed portal in Openbox establishes that backend’s behavior in Openbox.

Windows uses native Win32 popups and Shell associations, with an attached Win32 menu on the standard-frame path. In the extended DWM caption, client menu headings open the same native popups. The Windows and Linux command strips use egui. Linux also uses egui for its in-window menus. The desktop file picker, native alert helpers, and compositor decorations remain separate. [Windows adapter](../../../../crates/platform-windows/README.md) · [Linux adapter](../../../../crates/platform-linux/README.md)


## Desktop presentation review for #476

Reviewed the original composed captures on 2026-12-07 against the workspace
implementation and [design reference](../../../../docs/reference/betterzip-6.md#workspace-contract)
at `77c4f90f68252c473c5475193300f390337344fa`. Each gallery identifies its own
build and fixture. The review covers installed window controls, the command
and menu placement, file and folder icons, and the difference between archive
selection and keyboard focus.

### macOS

The hosted AppKit replay at 2× shows the integrated caption, window buttons,
grouped commands, Search, and native overflow at 900 and 960 points. The
light and dark captures keep the selected PNG below its filename, followed by
the property card and closed metadata disclosure. The table scrolls to Ratio
while keeping the selected file. The focused Files field has a single focus
ring. A full-row highlight identifies the active archive entry in the
selection captures. AppKit supplies the toolbar and global menu. `NSWorkspace`
supplies archive icons from content types and Files icons from disk paths.
[Composed Retina workspace](../../../../screenshots/desktop-workspace/macos-retina-main/README.md) ·
[Focus and View menu](../../../../screenshots/workspace-pane-focus/README.md) ·
[Icon bridge](../../../../crates/platform-macos/src/macos/file_icons.rs) ·
[Apple toolbar guidance](https://developer.apple.com/design/human-interface-guidelines/toolbars) ·
[Apple focus and selection](https://developer.apple.com/design/human-interface-guidelines/focus-and-selection)

### Windows 11

At 120 DPI the DWM buttons and archive title remain visible with the menu
headings on the caption row. The next row groups Files, Open, Add files, and
Extract before View, Search, and Inspector. The selected file and Shell icons
remain visible in both appearances. A shortened table name keeps its full
spelling in the path and Inspector, and horizontal scrolling reaches Ratio.
In the compact overflow, a separate focus outline identifies Inspector and
its check mark identifies pane visibility. Enter closes the pane with the
archive selection retained. The pane focus replay on Server 2025 corroborates
the F6 route with UI Automation. The Windows 11 overflow capture supplies the
consumer-desktop focus evidence.
[Windows 11 at 125%](../../../../screenshots/desktop-workspace/windows-11-layout-125/README.md) ·
[Owned Win32 overflow](../../../../screenshots/compact-toolbar-overflow/README.md#windows-11-arm64) ·
[Microsoft title bar guidance](https://learn.microsoft.com/en-us/windows/apps/design/basics/titlebar-design) ·
[Command bars](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/command-bar) ·
[Keyboard focus](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions) ·
[Shell icons](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shgetfileinfow)

### GNOME Wayland

At 200% Mutter supplies the title and window controls above the client menu
and command rows. Open and Add files sit with the leading actions. Search and
Inspector sit at the trailing edge. The file icons and selected PNG read
clearly in either appearance. The preview and property card remain visible
when scrolling to Ratio. At high app zoom the overflow preserves the primary
commands and the disabled state of Save changes. The focus replay verifies
F6, Files search, and return to the archive through AT-SPI. The client keeps
a visible menu row and compositor chrome, with the primary and utility
controls grouped as in GNOME's guidance for header bars.
[GNOME at 200%](../../../../screenshots/gnome-hidpi-workspace/README.md) ·
[Compact overflow](../../../../screenshots/compact-toolbar-overflow/README.md#gnome-and-plasma-wayland) ·
[Focus and View menu](../../../../screenshots/workspace-pane-focus/README.md) ·
[GNOME header bars](https://developer.gnome.org/hig/patterns/containers/header-bars.html) ·
[GNOME keyboard guidance](https://developer.gnome.org/hig/guidelines/keyboard.html)

### KDE Plasma Wayland

At 200% the Breeze caption and window buttons surround the visible menu,
command row, leading Files pane, and trailing contextual preview. The
compact replay reaches Ratio without losing the selected PNG. The focus
replay shows View above the command row and verifies focus in Files, archive,
and Inspector through AT-SPI. The live appearance replay shows KWin and the
workspace following Breeze Light and Dark together. An explicit ArcForge
appearance can differ from the compositor's caption color.

The earlier compact dark replay showed low-contrast symbolic folder icons.
[#610](https://github.com/stokaro/arcforge/pull/610) applies the row foreground
to the GTK helper's symbolic artwork. In the passing Plasma replay, the
unselected dark row used `#DFDFE1` on `#1E1E1E`. Selecting it used `#FFFFFF` on
`#1870E8`. A regular Breeze icon retained its own pixels across selection.
Both Linux desktops obtain file and folder artwork through GTK icon-theme
lookup. The workspace renderer applies selection-dependent color to symbolic
icons because it draws the rows and their focus state.
[Plasma at 200%](../../../../screenshots/plasma-hidpi-workspace/README.md) ·
[Live Breeze appearance](../../../../screenshots/plasma-live-appearance/README.md) ·
[Original icon contrast captures](../../../../screenshots/linux-symbolic-file-icons/README.md) ·
[KDE layout and navigation](https://develop.kde.org/hig/layout_and_nav/) ·
[Freedesktop icon theme specification](https://specifications.freedesktop.org/icon-theme/latest/)

### Workspace controls drawn by ArcForge

- The archive table, its selection and focus visuals, and the Inspector's
  preview and properties use the shared renderer. These views combine virtual
  archive entries, staged edit identity, metadata columns, and bounded image,
  text, and Hex previews. The visual presentation follows the selection and
  layout guidance above. Accessibility exposes the logical table and focus
  state separately from the rendered pixels.
- The Windows command strip is a client control. `ToolbarWindow32` clipped
  disabled labels even at explicit DPI-adjusted widths. The client strip
  lays out with the workspace, uses the same command model, and sends overflow
  to a native Win32 popup. The extended-caption menu headings are also client
  controls so they fit alongside the title in the integrated frame while DWM
  keeps the window buttons and caption hit testing.
- Choices from a short list are pop-up buttons drawn with the workspace
  (#166, #665). Their menus are `NSMenu` and Win32 pop-up menus on macOS
  and Windows, and client menus on Linux. No egui combo box remains.
  [Pop-up button decision](../../../../docs/reference/betterzip-6.md#context-menus--2026-11-29)
- When the macOS AppKit shell cannot attach, the window keeps working with
  the drawn menu bar, toolbar and menus of the other platforms and reports
  the failure in a native alert (#664). This is a failure-state exception.
- GNOME and Plasma use client menus and command rows within a shared eframe
  surface that does not host embedded GTK or Qt widgets. Their popups keep the
  enabled state, submenus, keyboard focus, and shortcuts of the workspace
  commands. The native portal and alert helpers supply the separate system
  windows. The Linux Toolbar Settings page uses the shared renderer to edit
  the same saved layout that drives the command strip. On Windows, Settings
  and Command availability are owned Win32 dialogs (#166).
  [Command strip and Settings](../../../../docs/reference/betterzip-6.md#workspace-contract) ·
  [Windows Settings dialog](../../../../screenshots/windows-native-settings/README.md)

The sampled scale, selection, focus, and command paths satisfy the scoped
presentation review in [#476](https://github.com/stokaro/arcforge/issues/476).
The shared compact workspace review was completed in
[#475](https://github.com/stokaro/arcforge/issues/475). The remaining capability
variants are tracked in [#690](https://github.com/stokaro/arcforge/issues/690).
Physical Retina cadence,
strict typography comparisons, and spoken output remain scoped to
[#693](https://github.com/stokaro/arcforge/issues/693),
[#186](https://github.com/stokaro/arcforge/issues/186), and
[#41](https://github.com/stokaro/arcforge/issues/41).


## Delivery gap review for #479

The gap audit in [#479](https://github.com/stokaro/arcforge/issues/479) started
at `12bd67bd`. The table first rechecked its six areas against main
`77c4f90f68252c473c5475193300f390337344fa`. The P1 closeout rechecked them again
on `feat/p1-closeout` at `a4d792c1161835e8601d97793add0ae52e8b960c`, after
[#473](https://github.com/stokaro/arcforge/issues/473) closed with all 51 frozen
routes. The workspace and dialog rows were rechecked once more at `5b16b5e0`,
after the #40 and #166 captures merged. Captures retain the builds on which each outcome was observed. The last
column states whether the item still blocks a #334 criterion, and names the
owner and next check for what remains.

| Reported gap | Result and original evidence | Impact on #334 and next check |
| --- | --- | --- |
| Empty and compact workspace, table columns, and Inspector | The shared workspace check #475 covered real empty and open windows at normal and compact widths in both appearances. #498 restored the compact Preview action. #514 and #515 kept Inspector text legible. #619 kept the parent icon and child column in view. [Compact workspace](../../../../screenshots/compact-startup-workspace/README.md) · [Inspector labels](../../../../screenshots/compact-inspector-property-labels/README.md) · [Columns on four desktops](../../../../screenshots/compact-archive-columns/README.md) | Resolved for #334: covered in #475, #498, #514, #515, and #619. The P1 captures for [#40](https://github.com/stokaro/arcforge/issues/40) added the [split ZIP volume sizes at a 300-point Inspector](../../../../screenshots/split-zip-appledouble/compact-volume-sizes/README.md) on macOS, both Windows architectures and both Wayland desktops, the [macOS recovered ZIP workspace and the Plasma Scan for Entries replay](../../../../screenshots/zip-open-failure/README.md), and startup buttons of one size in the platform's case ([#699](https://github.com/stokaro/arcforge/issues/699)). The [matched workspace states](../../../../screenshots/workspace-native-states/README.md) cover empty, loaded, dirty, read-only, error, cancel and completion on macOS, Windows and Linux. #40 keeps further state comparisons, outside the #334 criteria. |
| Keyboard focus and command discovery | #513 exposes the column menu from its focused header. Native Wayland menu replays exercise nested commands and focus recovery at 2.4× app zoom. #597 exposes Files context actions from the keyboard. [Column headers](../../../../screenshots/column-keyboard-menu/README.md) · [Compact File menus](../../../../screenshots/linux-compact-file-menu/README.md) · [Files keyboard menus](../../../../screenshots/files-keyboard-menu/README.md) | Resolved for #334. [#473](https://github.com/stokaro/arcforge/issues/473) closed with the menu and keyboard route of every frozen capability, and the [frozen rows](parity-matrix.md) name their evidence or [#690](https://github.com/stokaro/arcforge/issues/690) for unverified variants. [#146](https://github.com/stokaro/arcforge/issues/146) keeps the full command inventory and command search, and [#41](https://github.com/stokaro/arcforge/issues/41) keeps spoken output. Neither blocks #334. |
| AppKit pane alignment and motion | #500 synchronized the native panes with the archive render pass. #523 stabilized root Metal transaction presentation and the known alignment checks improved. #586 paired layout widths with composed frame identity and observed an Inspector opening held after Metal present. [Paired first composed frames](../../../../screenshots/desktop-pane-motion/macos-retina-frame-identity/README.md) · [Reversible drags and measured motion](../../../../screenshots/desktop-pane-motion/README.md#pane-and-selection-replay-coverage) | The macOS 26 split backing was verified against the native control in active and inactive states. Both panes also restored their tint after a native toggle at hosted Retina 2×. [Split backing and original frames](../../../../screenshots/macos-sidebar-material/README.md#system-background-in-the-native-split-view) · The [P1 closeout replay](../../../../screenshots/parity-replay-2x/README.md) repeats both toggles, both held reversals with width restoration, and both marquee releases on macOS at a virtual 2× display with Reduce Motion on and off, on Windows at 150% and 96 DPI, and on GNOME and Plasma Wayland at 2× with motion off and on. Resolved for #334 at that coverage. The cadence on a physical Retina panel is unverified and moves to the manual check [#693](https://github.com/stokaro/arcforge/issues/693), as the owner decided. |
| Native scaling, font fallback, and icons | #476 records the sampled native presentation review. #537 restored visible CJK names and the Plasma replay verifies the same paths in Outline, Inspector and the breadcrumb. #610 restores contrast for symbolic icons. [Presentation review](#desktop-presentation-review-for-476) · [CJK in Plasma](../../../../screenshots/scoped-listing/README.md#cjk-filename-rendering) · [Icon contrast](../../../../screenshots/linux-symbolic-file-icons/README.md) | Resolved for #334. The sampled scaling, missing-glyph, and icon-contrast gaps are covered. [#186](https://github.com/stokaro/arcforge/issues/186) remains open for its stricter 192 DPI comparison, outside the #334 criteria. Physical Retina cadence is tracked in [#693](https://github.com/stokaro/arcforge/issues/693). |
| Toolbar customization and compact overflow | #149 is closed. AppKit restores the customized layout and reset across relaunch. Windows and Linux restore saved order, visibility, and label mode. #624 removes obsolete command IDs when available to this version. [Customization and restart](../../../../screenshots/toolbar-settings/README.md) · [Compact commands and focus](../../../../screenshots/compact-toolbar-overflow/README.md) · [Obsolete command cleanup](https://github.com/stokaro/arcforge/pull/624) | Resolved for #334: covered by #149 and #475, and #473 closed with the frozen command paths. [#41](https://github.com/stokaro/arcforge/issues/41) keeps spoken Settings coverage. |
| Native dialogs and focus recovery | #530 fixes Wayland parent handles ending in a colon. #533 makes the first Windows File popup after Save cancellation reflect the available commands. Debian Plasma exercised its installed Breeze report and fallback. The File-menu Portable Cleanup replay also verified Escape and an undoable staged change on Windows and both Wayland desktops. [Portable Cleanup replay](../../../../screenshots/portable-cleanup-replay/README.md) · [Wayland handle and focus replay](https://github.com/stokaro/arcforge/pull/530) · [Windows cancel and retry](../../../../screenshots/windows-file-menu-after-picker/README.md) · [Installed KDE helper](../../../../screenshots/kde-alerts/README.md#installed-debian-companion-on-plasma-wayland) | Resolved for #334. #473 closed with the frozen dialog and recovery routes. The remaining extraction scopes and conflict choices are unverified variants in [#690](https://github.com/stokaro/arcforge/issues/690). For [#166](https://github.com/stokaro/arcforge/issues/166), extraction options, conflicts and progress are AppKit sheets and owned Win32 dialogs ([extraction gallery](../../../../screenshots/zip-extract-into/README.md)), Windows Settings is an owned Win32 dialog with its tab pages painted ([Windows Settings](../../../../screenshots/windows-native-settings/README.md), [#700](https://github.com/stokaro/arcforge/issues/700)), and every pop-up button opens an AppKit or Win32 menu ([pop-up buttons](../../../../screenshots/native-pickers/README.md)). Linux keeps the drawn forms and menus as the [recorded exception](../../../../docs/verification/native-controls.md#drawn-controls). What VoiceOver and Narrator say for the pop-up buttons, and their design review, are the manual checks [#678](https://github.com/stokaro/arcforge/issues/678), [#679](https://github.com/stokaro/arcforge/issues/679) and [#680](https://github.com/stokaro/arcforge/issues/680). [#210](https://github.com/stokaro/arcforge/issues/210) keeps wider KDE alert coverage outside the #334 criteria. |

### Follow-up on the delivery candidate

The [frozen workflow routes](parity-matrix.md#frozen-workflow-routes-for-473)
account for the 51 original rows with the current Windows, GNOME, and Plasma
menu paths and recovery actions. The [command catalog](../../../../screenshots/general-settings/README.md#scrollable-command-catalog-on-native-desktops)
has its own scrollable window on those desktops. The Windows and Linux captures
track the menu focus and verify the last command and return to the archive.
The [archive rename replays](../../../../screenshots/archive-file-relocation/README.md)
check the native File menu path, Escape, and a confirmed rename in the same
workspace on Windows x64, Windows ARM64, GNOME, and Plasma. The same
platforms also passed [refresh and rename from Files rows](../../../../screenshots/archive-file-relocation/README.md#refresh-and-rename-from-the-files-row-menu).
Both Wayland desktops also verified [Trash and file selection](../../../../screenshots/archive-file-relocation/README.md#gnome-and-plasma-trash-and-reveal) in both appearances.
The [first-open Windows replay](https://github.com/stokaro/arcforge/actions/runs/47954835528)
reproduced the missing Explorer selection on x64 with a sibling archive that
had never moved and with an archive restored from the Recycle Bin. The
[ready-view comparison](https://github.com/stokaro/arcforge/actions/runs/47955646981)
selected both files through the registered Explorer view. The
[x64 application fix](../../../../screenshots/archive-file-relocation/README.md#first-open-explorer-selection-with-the-fix)
passed the same first-open and restored-file cases. The initial ARM64
attempts stopped before the command because the hosted Windows setup
covered the workspace. The [passing ARM64 replay](../../../../screenshots/archive-file-relocation/README.md#default-windows-arm64-first-open-selection)
completed setup on the disposable runner and verified both cases on the
Default desktop, including the exact selected archive and untouched sibling.
[Initial setup blocker](https://github.com/stokaro/arcforge/actions/runs/48084555709)
The [guarded Close Save replay](../../../../screenshots/zip-document-lifecycle/README.md#guarded-save-when-closing-on-wayland)
on Plasma and GNOME Wayland in both appearances confirms that Escape
preserves the draft and source, and that approval publishes the edit and
returns focus to the empty workspace.
Physical Retina pane motion is the manual check [#693](https://github.com/stokaro/arcforge/issues/693). The desktop input checks
verify row gestures on macOS and Windows. [Native pointer replays](../../../../screenshots/archive-context-menu/README.md#macos-right-click-and-drag-replay)

### Gaps flagged in the frozen comparison

These are the Windows or Linux gaps marked `G` in the frozen table. The
remaining column keeps unfinished variants under their existing owners.

| Frozen gap | Shipped change or checked result | Remaining variant |
| --- | --- | --- |
| Windows clipped startup commands and the Files toggle | [#511](https://github.com/stokaro/arcforge/pull/511) kept the archive actions reachable. [#551](https://github.com/stokaro/arcforge/pull/551) exercised the Files toggle from the startup View menu. | The original clipping and menu reachability case is covered. |
| Plasma alert ownership and focus when opening a damaged archive | [#340](https://github.com/stokaro/arcforge/pull/340) attached the supported KDE alerts. The [damaged-archive replay](../../../../screenshots/zip-open-failure/README.md) records the recovery path. | #210 covers additional alert formats and packaging combinations. |
| Windows Go menu | [#409](https://github.com/stokaro/arcforge/pull/409) added the folder actions. [Native keyboard and menu captures](../../../../screenshots/archive-folder-go/README.md) verify the command paths. | Additional mouse and trackpad variants are listed in the navigation rows. |
| Windows large list icons and row spacing | The [large-icon captures](../../../../screenshots/archive-list-icon-size/README.md) exercise the explicit View setting on x64 and ARM64 at 120 DPI in both appearances. | Other display settings are listed in the presentation review. |
| Windows Files pins and startup visibility | [#552](https://github.com/stokaro/arcforge/pull/552) records pin, reorder, unpin, and restart on Windows and Wayland. [#551](https://github.com/stokaro/arcforge/pull/551) covers the startup toggle. | Separate Files actions remain in their corresponding row. |
| Windows Files row actions | [#597](https://github.com/stokaro/arcforge/pull/597) exposes Files actions from the keyboard. The shared [Files commands](../../../../crates/ui-egui/src/row_menu.rs) include platform reveal and conditional active-archive actions. The [native Files row replays](../../../../screenshots/archive-file-relocation/README.md#refresh-and-rename-from-the-files-row-menu) verify refresh and rename on Windows x64 and ARM64. The [Recycle Bin replay](../../../../screenshots/archive-file-relocation/README.md#windows-recycle-bin-and-reveal) verified that the archive closed and the byte-identical ZIP was recoverable. | The first-open and recently restored Explorer paths passed on the ordinary x64 and ARM64 desktops. #50 owns independent archive windows. |
| Windows Update from Disk route | [#518](https://github.com/stokaro/arcforge/pull/518) covers update, freshen and scoped synchronize. [#520](https://github.com/stokaro/arcforge/pull/520) adds the folder routes from File and the row menu. | Wider collision and cancellation variants remain in their workflow rows. |
| Plasma owned dirty-document alerts | [#340](https://github.com/stokaro/arcforge/pull/340) selected the KDE helper on supported Wayland sessions. The [Breeze dialog sequence](../../../../screenshots/kde-alerts/README.md#debian-13-plasma-wayland) records parent ownership and focus recovery. | #210 owns the broader installed-helper and dialog variants. |
| Plasma extraction alert parity | [#582](https://github.com/stokaro/arcforge/pull/582) added system result dialogs, and [#587](https://github.com/stokaro/arcforge/pull/587) verified the native completion icon. | #210 keeps the Plasma alert styling. [#690](https://github.com/stokaro/arcforge/issues/690) keeps the other extraction paths and recovery combinations. |
| Portable filename evidence and collapsed disclosure | The [native filename scenes](../../../../screenshots/zip-name-evidence/README.md) record the conflicting candidates and exact local selection. The General Settings replay covers CP850 and cancellation on Windows and both Wayland desktops. | Narrower disclosure and remembered-choice variants stay scoped in the filename row. |
| Windows Portable Cleanup discoverability | [#627](https://github.com/stokaro/arcforge/pull/627) records the native File-menu path, cancellation, staged edit, and Undo. | Wider cleanup and filename-conversion paths remain in their action row. |
| Plasma native Test Archive alert | [Installed Breeze results and fallback](../../../../screenshots/kde-alerts/README.md#installed-debian-companion-on-plasma-wayland) cover the renderable report path. The Test Archive row links clean and damaged file replays. | #210 tracks wider system dialog coverage. |
| Windows keyboard menu delivery | [#551](https://github.com/stokaro/arcforge/pull/551) verifies the caption access keys at startup. [#533](https://github.com/stokaro/arcforge/pull/533) restores the first File menu immediately after picker cancellation. | Other Windows configurations are marked in the keyboard row above. |
| Windows Settings and Reset | [The candidate catalog and General Settings replays](../../../../screenshots/general-settings/README.md) cover the formerly clipped catalog, filename review, and Reset. | Hosted native reports cover the named scale and appearance samples. Spoken Settings output belongs to #41. |
| Windows Files visibility and divider behavior | [#551](https://github.com/stokaro/arcforge/pull/551) verifies startup visibility through View. [Pane and selection replay](../../../../screenshots/desktop-pane-motion/README.md#pane-and-selection-replay-coverage) covers held reversals and width restoration. | The [P1 closeout replay](../../../../screenshots/parity-replay-2x/README.md) repeats the held reversals at 150% and 96 DPI. Physical Retina cadence on macOS is the manual check [#693](https://github.com/stokaro/arcforge/issues/693). |
| Windows workspace restoration and detached Preview focus | [#439](https://github.com/stokaro/arcforge/pull/439) restores the saved Windows workspace height. The [detached Preview replays](../../../../screenshots/windows-detached-preview/README.md) verify focus on Preview and its return to the archive. | Other display scales and preview types remain tracked in the matrix. |

## Delivery record for #480

This record closes the desktop parity delivery of
[#334](https://github.com/stokaro/arcforge/issues/334). It states the builds on
which each outcome was observed, the native replays, the intentional platform
differences, and the limits of the parity claim. The delivery reaches `main`
through [#670](https://github.com/stokaro/arcforge/pull/670). The merged
revision and the CI run on it are added to #334 when that pull request merges.

### Revisions and CI

The P1 candidate is `feat/p1-closeout` at
`5b16b5e0`. The merged revision on `main` is filled in when #670 merges. The 2×
pane and selection replays ran on
`a4d792c1161835e8601d97793add0ae52e8b960c` on macOS and Linux, and on
`c96f9977b60c516d0fbf1e3cfb1158409412e4ca` on Windows. The two differ in one
unit test. The later candidate commits through `5b16b5e0` leave
`side_pane.rs`, `marquee.rs` and the pane animation unchanged. One
accessibility change moved archive rows on macOS and Windows to the
interaction path and stable row ID that Linux already used (#688). The Windows
x64 CI selection and pane check passed with it on `8b1c658c`
([run 48584010420](https://github.com/stokaro/arcforge/actions/runs/48584010420)).
The other changes cover accessibility metadata, X11 input methods, the startup
buttons, Windows Settings, the Inspector layout, Quick Look and test timing.
Earlier verification issues reused their evidence while the relevant
implementation stayed unchanged. Each linked capture names the build it ran.

CI runs on every push to [#670](https://github.com/stokaro/arcforge/pull/670), and its [checks](https://github.com/stokaro/arcforge/pull/670/checks) show the state of the candidate head. Run [48578769945](https://github.com/stokaro/arcforge/actions/runs/48578769945) on `a4d792c1` built the Linux package that the Wayland replays used, before a newer push canceled the rest of that run. The required green run on the merged revision is recorded in #334 when #670 merges.

### Native replays

| Check | Desktops, sessions and scales | Fixture | Result | Evidence |
| --- | --- | --- | --- | --- |
| Frozen capability routes ([#473](https://github.com/stokaro/arcforge/issues/473)) | Windows 11 ARM64 and Windows Server 2025 x64, GNOME Wayland and Plasma Wayland, at the scales each row records | Per row | Each of the 51 frozen rows names its working route and evidence. Unverified variants are listed in [#690](https://github.com/stokaro/arcforge/issues/690) | [Frozen routes](parity-matrix.md#frozen-workflow-routes-for-473) |
| Workspace and Inspector ([#475](https://github.com/stokaro/arcforge/issues/475)) | macOS Retina, Windows 11, GNOME and Plasma Wayland, normal and compact widths, light and dark, one nondefault scale on each | Per scene | Passed | [Compact workspace](../../../../screenshots/compact-startup-workspace/README.md) · [Compact toolbar](../../../../screenshots/compact-toolbar-overflow/README.md) |
| Native presentation ([#476](https://github.com/stokaro/arcforge/issues/476)) | The same four desktops | Per scene | Passed for the sampled scenes | [Presentation review](#desktop-presentation-review-for-476) |
| Native archive workflow ([#477](https://github.com/stokaro/arcforge/issues/477)) | macOS 26.7.2 ARM64, Windows 11 ARM64 and Server 2025 x64 at 96 DPI, GNOME Shell 46 Wayland and Plasma 6.3.6 Wayland at 1×, Openbox X11 | Guide.txt workflow ZIP | System picker, keyboard, menus, detached Preview with focus return, Save As cancel and verified retry. The source stayed byte-identical | [Native workflow](../../../../screenshots/native-archive-workflow/README.md) |
| Pane motion, held dividers and rectangle selection ([#474](https://github.com/stokaro/arcforge/issues/474), [#478](https://github.com/stokaro/arcforge/issues/478)) | macOS 26.7.2 at virtual 2× with Reduce Motion off and on; Windows 11 ARM64 at 150% and Windows Server 2025 x64 at 96 DPI with animation off and on; GNOME Shell 46 and Plasma 6.6.7 Wayland at 2× with motion off and on | `generate_ui_fixture.py marquee-demo.zip --long-outline 320` (`f6d8e71b…`), 200 rows on macOS, and `Pane Motion.zip` | Passed on all four desktops. Motion followed the system preference. Collapse before release, reversal, and restoration to the width at drag start passed. Selection persisted and scrolling stopped after release outside the window | [Replay at 2×](../../../../screenshots/parity-replay-2x/README.md) |

### Delivery pull requests

The parity matrix and the linked READMEs name the pull request behind each
row. The main groups are:

- macOS preservation: [#329](https://github.com/stokaro/arcforge/pull/329), [#447](https://github.com/stokaro/arcforge/pull/447), [#500](https://github.com/stokaro/arcforge/pull/500), [#523](https://github.com/stokaro/arcforge/pull/523), [#586](https://github.com/stokaro/arcforge/pull/586).
- Panes and selection: [#338](https://github.com/stokaro/arcforge/pull/338), [#345](https://github.com/stokaro/arcforge/pull/345), [#346](https://github.com/stokaro/arcforge/pull/346), [#349](https://github.com/stokaro/arcforge/pull/349), [#376](https://github.com/stokaro/arcforge/pull/376), [#416](https://github.com/stokaro/arcforge/pull/416), [#422](https://github.com/stokaro/arcforge/pull/422), [#429](https://github.com/stokaro/arcforge/pull/429), [#431](https://github.com/stokaro/arcforge/pull/431), [#469](https://github.com/stokaro/arcforge/pull/469), [#558](https://github.com/stokaro/arcforge/pull/558).
- Workspace and Inspector: [#341](https://github.com/stokaro/arcforge/pull/341), [#354](https://github.com/stokaro/arcforge/pull/354), [#411](https://github.com/stokaro/arcforge/pull/411), [#493](https://github.com/stokaro/arcforge/pull/493), [#498](https://github.com/stokaro/arcforge/pull/498), [#593](https://github.com/stokaro/arcforge/pull/593), [#595](https://github.com/stokaro/arcforge/pull/595), [#619](https://github.com/stokaro/arcforge/pull/619).
- Native conventions and dialogs: [#342](https://github.com/stokaro/arcforge/pull/342), [#449](https://github.com/stokaro/arcforge/pull/449), [#530](https://github.com/stokaro/arcforge/pull/530), [#533](https://github.com/stokaro/arcforge/pull/533), [#587](https://github.com/stokaro/arcforge/pull/587), [#588](https://github.com/stokaro/arcforge/pull/588).
- Commands and keyboard: [#350](https://github.com/stokaro/arcforge/pull/350), [#427](https://github.com/stokaro/arcforge/pull/427), [#486](https://github.com/stokaro/arcforge/pull/486), [#539](https://github.com/stokaro/arcforge/pull/539), [#548](https://github.com/stokaro/arcforge/pull/548), [#550](https://github.com/stokaro/arcforge/pull/550), [#551](https://github.com/stokaro/arcforge/pull/551), [#597](https://github.com/stokaro/arcforge/pull/597).
- Archive workflows: [#518](https://github.com/stokaro/arcforge/pull/518), [#520](https://github.com/stokaro/arcforge/pull/520), [#552](https://github.com/stokaro/arcforge/pull/552), [#560](https://github.com/stokaro/arcforge/pull/560).
- Verification across the P1 baseline: [#627](https://github.com/stokaro/arcforge/pull/627), [#648](https://github.com/stokaro/arcforge/pull/648).

### Common behavior and platform differences

All desktops share the archive core, the command model, the workspace layout and
the data-preservation guarantees. A command has the same outcome everywhere, and
the command catalog gives the reason when one is unavailable. Pane toggles,
held dividers and rectangle selection behave the same way, and pane motion
follows the desktop preference.

The intentional differences are the system parts of each desktop:

- macOS: AppKit menu bar, toolbar, title bar and split-view sidebars, sheets and
  panels, Command shortcuts, and the Reduce Motion setting.
- Windows: DWM caption and window buttons, Win32 pop-up menus, Shell icons and
  file pickers, Task Dialogs, Alt access keys, and the client-area animation
  setting. The command strip and caption menu headings are client controls, as
  [Workspace controls drawn by ArcForge](#workspace-controls-drawn-by-arcforge) records.
- GNOME: client-side title bar, portal file chooser and dialogs, and
  `enable-animations` through the Settings portal.
- Plasma: Breeze title bar, KDE portal dialogs and KDE alert helpers, and the
  `kdeglobals` animation factor together with the portal's `reduced-motion`.

### macOS regression evidence

The [macOS baseline](macos-baseline.md) records the reference revision and its
traps. [#474](https://github.com/stokaro/arcforge/issues/474) verified the
AppKit title bar, toolbar, menus, sheets, sidebar materials, persistence, focus
and continuity. The earlier divider-motion regression, captured at 1× with the Glow renderer,
measured 9 to 20 points at the 95th percentile, and up to 24 points, between the Inspector tab strip and
the archive body. On the `a4d792c1` package, the 2× replay held the tab strip
within 0.5 points of its settled offset and kept the Files header on its body
edge in every captured frame.

### Limitations and remaining work

- Frame cadence on a physical Retina or ProMotion panel is unverified. Hosted
  macOS has only a virtual display. Manual check:
  [#693](https://github.com/stokaro/arcforge/issues/693).
- The unverified variants of the frozen rows are listed in
  [#690](https://github.com/stokaro/arcforge/issues/690). Hosted runners have no
  consumer Windows 11 x64 image, so those variants need a separate machine.
- Windows 200%, strict list-text comparisons at 2×, and live appearance changes
  at fractional GNOME and Plasma scales: [#186](https://github.com/stokaro/arcforge/issues/186).
- Plasma alert styling and wider helper coverage: [#210](https://github.com/stokaro/arcforge/issues/210).
- Spoken output and assistive technology: [#41](https://github.com/stokaro/arcforge/issues/41).
- Command search and full menu-bar reach: [#146](https://github.com/stokaro/arcforge/issues/146).
- Drag and drop between windows ([#55](https://github.com/stokaro/arcforge/issues/55)), file associations ([#56](https://github.com/stokaro/arcforge/issues/56)) and independent windows ([#50](https://github.com/stokaro/arcforge/issues/50)) are separate features.

Parity is claimed for the frozen capability rows and the replay scenarios above,
on the desktops and scales recorded with them. It is not claimed for the
variants in #690 or for the open issues listed here.

## Replay a changed path

1. Use the commands in [development](../../../../docs/development.md) and [native captures](../../../../docs/native-captures.md). Begin with the existing scene and original generated fixture. For changed command or state behavior add a narrow regression or extend the scene. When a native menu command is under test, activate the installed item and observe its workspace result.
2. Run focused `cargo test --locked -p arcforge-ui-egui <test>` during iteration. Run `cargo xtask check` for the final code, plus the required native checks. Use `cargo xtask gui-capture --target <target> --directory <out>` with the platform prerequisites. On Linux, qualify actual desktop sessions as well as the existing Xvfb path. Use `cargo xtask type-capture` when text geometry or rasterization changes.
3. Record cancellation, failure, and short-window states. Capture the dialog and outcome if ownership or choice semantics changed. Inspect the toolbar, document title, native chrome, panes, row and type metrics, focus, and preview independently. Test actual scroll and input routing where appearance depends on focus.
4. Follow [screenshot conventions](../../../../screenshots/README.md). Archive original scene metadata and captures with the exact source, fixture, logical and device-pixel dimensions, scale, and theme. On macOS compare a real WindowServer image for material and system chrome. On Windows check matching PID, foreground window and native menu, then inspect the visible command strip. Use client captures for renderer details. A window that was occluded or failed to capture leaves that cell unverified.

Refresh evidence when a shared layout, command state, native adapter, platform API, material, font, toolkit dependency, or test fixture change can affect the claim. Preserve the prior source links and original capture provenance.
