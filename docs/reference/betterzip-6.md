# Design reference: BetterZip 6 ideas and ArcForge decisions

## Application and document identity

The [December 20 desktop review](../../screenshots/icons/README.md) compares
two Mac apps in the same Dock and switcher, Windows document associations,
and GNOME and Plasma MIME icons. The orange curl stays consistent across
systems. The document's silhouette, format symbol and label take priority
over the miniature app mark. A separate [square Breeze version](../../assets/brand/README.md#optional-linux-icon-themes)
lets KDE users keep their familiar archive shape.

## Inspector and extraction controls

The [December 20 comparison](../../screenshots/desktop-control-review/README.md)
uses the same two file conflicts on four desktops. A closed menu must return
focus to its button so Space and Enter can open it again without a mouse.
The volume list keeps the exact byte count with its unit at narrow widths.
Test the Windows dialogs at 100%, 150% and 200% when changing their layout.

The [base WIM prompt](../../screenshots/missing-base-wim/README.md) uses the
same native file picker as a missing volume. A delta WIM can still show its
own entries. Cancel keeps that document open, and Info offers the choice again.

## Direction and source priority

On **2026-11-29** the project owner set the current direction: ArcForge's own interface is the baseline, and the goal is to make it the reference archive manager, better than the tools it learns from. BetterZip 6 remains the richest source of ideas for archive workflows, but ArcForge no longer aims to recreate its appearance. macOS stays the primary visual target, and actual screenshots are required on macOS, Windows and Linux.

This replaces the requirement recorded on 2026-11-28 that a BetterZip 6 user should recognize the original application on first use. Sections below that describe that earlier comparison are kept as history; their quality dimensions (native shell, typography, proportions, rows, inspector, preview) still apply to ArcForge's own design.

When designing a feature, compare how BetterZip 6, the platform file browsers, other current archive managers and [OpenZip](https://github.com/burakgon/openzip-mac) handle it, then choose and record the behavior that serves ArcForge's users best. Suitable MIT-covered OpenZip code and assets may be reused with full attribution.

Use the [arcforge-design-ux skill](../../.agents/skills/arcforge-design-ux/SKILL.md) for design, UX code, visual changes, and review. Keep the interface in Rust and retain the shared-core and portable-build contracts.

Evidence has four distinct meanings:

| Label | What it establishes |
| --- | --- |
| Observed image | Visible layout and state in that image, at its displayed version and scale |
| Official documentation | Described behavior; not a measured dialog layout or live execution |
| OpenZip source | Behavior implemented by the pinned source, including its platform assumptions |
| ArcForge decision | An explicit choice for ArcForge's users or platform constraints, with the reason recorded |

The native BetterZip and OpenZip applications had not been run for the 2026-11-28 baseline; the owner installed BetterZip 6.1 for inspection on 2026-11-29. The official image and the owner-supplied images inventoried below were visually inspected. ArcForge captures are separate evidence from actual ArcForge builds. The owner's later captures take priority where they show a clearer version-6 appearance than the earlier beta image.

The [November 30 live BetterZip 6.1 audit](betterzip-6-live-audit.md) compares the same archive and preview payload with the native ArcForge CI workspace. It records the measured row density, visual differences, and the backlog for features seen in the running app.

## Primary evidence

Reviewed 2026-11-28:

| Source | Observations and limits |
| --- | --- |
| Owner-supplied `image(20261128-090848).png`, received 2026-11-28 | 2048 × 1271 pixels; `Vacation Photos.zip` workspace, expanded folders and a JPEG selected. Strongest supplied visual target: unified titlebar, rounded action groups, regular/semibold type, wide inspector, full-height striping and large image preview. OS version, native logical size and display scale were not supplied. SHA-256 `b139977134f33949a29011b68dbe40343fc486dabe7a03e6a83ed7ebfce83990`. The proprietary reference image is not redistributed in this public repository. |
| [Official main-window image](https://macitbetter.com/img/library/BetterZip-Main-Window@2x.png) | 2540 × 1644 source image; title shows `BetterZip-6.0b3.zip`. Useful version-6 visual evidence, explicitly a beta-labelled scene rather than a capture of the final application. |
| [Main-window guide](https://macitbetter.com/library/betterzip/docs/main-window/) | Favorites, archive contents, selected-file info/preview, toolbar menus, separate archive/Favorites filtering, navigation bar, hashes. |
| [View modes](https://macitbetter.com/library/betterzip/docs/view-modes/) | Outline is the default; Flat, Columns, and Icons are distinct modes. Folders expand in place in Outline. |
| [Extraction](https://macitbetter.com/library/betterzip/docs/extract/) | Whole-archive and selected-item extraction workflows. |
| [Extract options](https://macitbetter.com/library/betterzip/docs/extract-options/) | Destination is chosen through a standard macOS panel with extraction options. Presets, filters, flattening, and post-processing are separate capabilities. |
| [Favorites](https://macitbetter.com/library/betterzip/docs/favorites/) | Favorites represent filesystem locations and their archives, rather than the current archive's internal directory tree. |
| [Keyboard shortcuts](https://macitbetter.com/library/betterzip/docs/keyboard-shortcuts/) | Primary actions, pane toggles, search, and view shortcuts. Use the corresponding Ctrl conventions on Windows/Linux. |
| [What's new in BetterZip 6](https://macitbetter.com/library/betterzip/articles/whats-new-in-betterzip-6/) | Version context and changes; do not silently infer that an older screen documents every version-6 state. |

These are references for independently implemented appearance and behavior. BetterZip images, logos, fonts, or application code are not incorporated into ArcForge.

### Additional owner-supplied scenes

The owner supplied the following further images on 2026-11-28. Their display scale and exact application/OS versions were not supplied. They remain external reference material; no proprietary image or application asset is copied into this repository.

| Image | Pixels | Observed state / implementation consequence | SHA-256 |
| --- | --- | --- | --- |
| `image(20261128-100559).png` | 2048 × 1325 | `BetterZip-6.0b3.zip` workspace, expanded filesystem Favorites, narrow scrollable Info panel and icon preview. Shows sidebar counts and archive children; does not license copying its icon artwork. | `4cbc5b801bda785bd356bd997936cc850e6a44f023c5715d51fed06facadd64a` |
| `image(20261128-100609).png` | 1926 × 1300 | Filtering settings with a modal Edit Filter sheet: All/Any group, field/operator/value rows, add/remove controls, filter name and Cancel/OK. The reference for [Select by Filter](#select-by-filter). | `74ce7dc3cfc4bda2afbe81b687678697c979b2d54176b074c66b3f1a2d055ec6` |
| `image(20261128-100624).png` | 1024 × 716 | Empty Untitled document: places at left, central dashed drop target, No files selected inspector. The chrome is visibly from an older macOS style; use its observed empty-document structure, while retaining the current v6 shell reference. This supersedes the proposed OpenZip pane-free empty layout. | `0b2bd817d641047ef2b20ebfed9ff2226fe5c5131cdd0fbd8f1d03a62d17d635` |
| `image(20261128-100632).png` | 2047 × 1301 | General Settings with tabs General, Presets, Helpers, Filtering, Archive Types, Files, Passwords, Places, Extensions, Advanced. Startup, Finder-opening, metadata and conflict settings are visible; functionality remains planned where unsupported. | `655d65716c35fcaa2f257bbc42ad84b82201f38e340af4ed1b9dbb2a7f2b8fb5` |
| `image(20261128-100656).png` | 2047 × 1301 | Native Extract menu with Downloads/Documents/Desktop, Other Folder, preset section and Edit Presets; toolbar icon-and-label mode. Resolves action order as Extract, Save, Test, Move, Add, View, Delete, New Folder, Collect, Direct Mode, Share, Search. | `55f48e9485706f93eb7ffbb03aaff2e7dbd3f278995a02f7f1a7b4d4ad551f81` |
| `image(20261128-102424).png` | 2048 × 1309 | A compact New password sheet over a dimmed archive workspace, with masked Password and Verify fields, focus on Verify, help and lock-shaped controls, Cancel and a blue default OK button. This supplies a future password-confirmation layout, not evidence of an implemented ArcForge password/encryption workflow. | `6e2ccd7dfe4d7dde6e54ba605646eac94ee4426dc5618aed39b83d10568d419b` |
| `image(20261128-102430).png` | 2032 × 1170 | A Finder `Docs` window with four PNG files selected and an external Compress with Preset toolbar menu. Named compression presets are followed by Add Items to New Archive in BetterZip and Start collecting items in a new archive. This is Finder integration evidence, not the BetterZip archive-window toolbar or a view mode inside ArcForge. | `f64b40471a23ee273d87250dec41f170e1202b9809646711545818114298ac0a` |
| `image(20261128-102439).png` | 2047 × 1688 | Settings → Presets with the Save segment selected: named presets at left, add/remove/more controls, and an options form at right. Visible fields include default/name, destination, archive format, encryption, compression, split size, filename/comment, filters, scripts, renaming, source handling and completion choices. Save/extract presets and these options remain planned. | `13b96e204bc5cc91d074b40d626ec84aea8ced12be8c50a0018f7a96bbe48647` |
| `image(20261128-102528).png` | 2048 × 1366 | macOS Quick Look preview of an archive selected on the desktop: expandable hierarchy, Name / Date Modified / Size columns, alternating rows, item/uncompressed-size summary, Show hidden items control and Open with BetterZip action. This is an external system preview surface, separate from the full archive workspace and its selected-entry inspector. | `318ce8da4591b1e258276481f3baab0c450e3543b1f35f7159440b905643ceaa` |
| `image(20261128-102630).png` | 936 × 500 | Script Editor source addressed to BetterZip: archive creation with preset/options, test commands for multiple archives and one archive, commented extraction examples, transcript/queue visibility settings and window/document inspection examples. This is scripting API reference evidence, not proof that the displayed source executed or produced a result. Private example paths are not transcribed. | `91c9e3cc4630570c36eec5f77351056db9e53587f43f9f372ec1a7d5bc5cec59` |

Normal Open belongs in the File menu, its platform shortcut, and the empty-document action; it must not replace the reference's first Extract toolbar action. Keep reference actions in their observed groups/order. Unsupported operations remain disabled with an honest explanation. Native Extract destinations must preserve the currently supported create-new-directory contract; a familiar menu is not permission to introduce silent overwrite or source deletion.

The password scene does not establish the meaning of either lock-shaped control, password storage, a generation/reveal action, encryption algorithms, validation timing or failure behavior. The Presets image does not establish the star/more-control semantics, preset serialization, default resolution, or effects of script/source-handling choices. The Finder image establishes the visible external menu and selected-file context; it does not establish the extension API, launch/queue behavior, or error handling. Resolve those questions from further evidence before designing those features. Passwords, encryption, presets, archive creation and Finder integration are not implemented by the current browsing/extraction slice.

The Quick Look image establishes the visible archive hierarchy and summary controls, not the extension implementation, hidden-item classification, activation rules, keyboard behavior or password support. [Issue #13](https://github.com/stokaro/arcforge/issues/13) tracks native hierarchy previews for macOS Quick Look and the Windows Explorer preview pane; it explicitly separates an Explorer preview handler from archive navigation in Explorer's main folder view. [Issue #14](https://github.com/stokaro/arcforge/issues/14) records a [separate Linux investigation](../decisions/linux-archive-preview.md) with a working Sushi prototype and a Dolphin baseline. Neither changes the installed desktop handlers.

The AppleScript image supplies source-level API examples, including commented examples, without a successful execution transcript or result. It does not verify the exact scripting dictionary, job ordering, cancellation, queue persistence or credential handling. [Issue #15](https://github.com/stokaro/arcforge/issues/15) tracks research into cross-platform scripting over shared Rust operations, with an optional macOS AppleScript bridge. No engine has been selected by this reference review, and existing CLI operations do not establish an embedded scripting engine or a running-GUI automation interface. Keep the proprietary screenshot and its private paths external; new examples and fixtures must be original.

### BetterZip 6.1 Settings, menus and toolbar

On 2026-11-29 the owner installed BetterZip 6.1 (build 261028.1, from its About window) and supplied screenshots of the toolbar and its customization, every Settings tab, every menu, the Favorites sidebar and an open-failure alert. Screenshots that showed the owner's own files are summarized without their contents. They are not stored in this repository. The application binary's strings (`moveArchive:`, `populateMoveArchiveMenu:`, "Move Items", "You can't move an item into one of its subfolders!") were read locally to separate moving the archive file from moving items inside it. The table records each idea and where ArcForge tracks it; the direction is ArcForge's own, so an idea may be improved or declined.

| Area | Observed in BetterZip 6.1 | ArcForge direction | Issue |
| --- | --- | --- | --- |
| Toolbar Move | Moves the opened archive file: Trash, places enabled for Move, Edit Places… | Implemented: Move to Trash, Documents, Desktop and Downloads, the folders the user added, Other Folder… through the native panel, and Edit Places…, which opens Settings > Places; File > Rename… and Move To… on macOS; File > Move Archive To with the same items on Windows and Linux. The system Trash keeps Put Back, and a move across volumes is verified before the original goes. | #141, #67 |
| Moving items | Drag and drop inside the archive, undo name "Move Items", refusal "You can't move an item into one of its subfolders!"; a collapsed folder opens under a held drag after about a second; an insertion line between rows, indented to the destination level | Implemented: drag onto folder rows or the path bar with a count badge, plus Cut and Paste as a keyboard path; one Undo step; folders inside a dragged folder do not accept the drop, so the refusal rarely appears. In the outline every row and the empty space take the drop, collapsed folders spring open after 0.7 seconds, and the list scrolls at its edges. ArcForge follows Finder here and outlines the destination group instead of drawing BetterZip's insertion line, because its rows are sorted by column and have no manual order. [Native capture](../../screenshots/zip-move-entries/README.md), [drag targets](../../screenshots/zip-drag-targets/README.md) | #32, #151, #154 |
| Copying items | Copy, Cut and Paste stay disabled in the archive list | Copy and Paste and an Option or Ctrl drag duplicate items inside the archive with the platform's copy names; copying to other applications follows #55 | #160 |
| Drag from an archive into a Finder folder | Finder chooses an available name for each file promise. | ArcForge keeps the native naming behavior for Keep Both and shows a separate destructive confirmation for each approved replacement. Cancel stops the remaining extraction. [Finder workflow](../zip-browser.md#staged-editing-save-and-save-as) | #540 |
| Staged-change markers | A small badge on the icon of each item with a pending change (moved, new folder) | A marker per kind of change with a tooltip naming the previous path, a lighter marker on collapsed folders, and a filter to changed rows | #161 |
| Context menus | Row menu: New Folder, Add to Archive…, Extract Selected…, Delete, Rename, View, Open With ▸; the same menu on the empty area with row commands disabled | A separate empty-area menu for the open folder, and a row menu with Open With, New Folder and the inspector item, all from the shared command model | #162, #163 |
| Add from disk | The Add toolbar action and Archive menu source picker use the selected archive folder. Finder drops can also add files and folders. [BetterZip Add workflow](https://macitbetter.com/library/betterzip/docs/add/) | ArcForge follows the selected-folder convention for the picker and shows the review in a native dialog, including synchronization scope and skipped items. The commands share the CLI plan and one undo step. The platform presents the picker and confirmation. | #33 |
| Add or replace files | ArcForge’s native review follows its staged editing flow. | The system dialog owns the proposed changes and the Stage Changes and Cancel controls. The ordinary archive outline stays in place. The [macOS, Windows, and Linux gallery](../../screenshots/zip-add-and-replace/README.md) shows the archive before, during, and after the native review. [Packed totals](../../screenshots/pending-compression/README.md) show which values become available after saving. | #33, #230 |
| Create a ZIP | BetterZip opens a new window from File > New or Command+N and lets users add files and folders there. [BetterZip creation instructions](https://macitbetter.com/library/betterzip/docs/new/) | ArcForge uses the same keyboard convention and lets users accumulate files and folders, inspect paths in a native review, and choose a destination. A combined ZIP opens in the existing window after publication. The per-input review shows each ZIP's filename and contents. A system folder picker selects the destination and a system dialog reports the verified outputs while keeping the existing document open. The portable open-folder context menu supplies a pointer command and uses the documented drawn-menu backend on Linux. [New Archive gallery](../../screenshots/zip-creation/README.md). One file can also become a gzip, XZ, Zstandard or other stream without a ZIP; the [stream gallery](../../screenshots/stream-creation/README.md) shows the native choices and the created document. | #35, #268, #80 |
| RAR archives | No BetterZip 6 RAR evidence is recorded here. | ArcForge opens, previews, tests and extracts RAR 1.3 to 7. New Archive creates RAR 4 and RAR 5 and warns about solid RAR 4 every time. Save and Save As write deletions, renames and comment changes to RAR 1.5 to 5 after a read-back. The [macOS, Windows, and Linux gallery](../../screenshots/rar-support/README.md) shows scenes 70 to 78. A volume set opens from any of its volumes, and a missing volume is asked for with Choose File…: [volume set captures](../../screenshots/volume-sets/README.md). | #83, #84, #404, #417 |
| A WIM with an unnamed base | No BetterZip WIM observation. ArcForge already uses a native Choose File action for a missing volume. | Keep the delta open because it contains usable files. Offer the system file panel for the missing data, show its file count, and keep Choose File in Info after Cancel. A wrong choice can be retried without losing the open document. | #1139 |
| Portable cleanup | Finder pairs dot-underscore metadata with a matching file when the filesystem cannot carry the original attributes. [Apple's Finder documentation](https://developer.apple.com/library/archive/documentation/MacOSX/Conceptual/BPFileSystem/Articles/FilesAndFinder.html) | The native review labels each removal and the metadata it contains. Unverified candidates appear as kept. One undo step owns all accepted removals. The archive table stays visible under the review, and Save uses the same publication transaction as other edits. | #44 |
| Extraction metadata | BetterZip exposes metadata in extraction presets. [BetterZip extraction reference](https://macitbetter.com/library/betterzip/docs/extract/) | ArcForge offers metadata review for a single extraction. The archive list remains visible beneath the system dialog. The review summarizes the shared ZIP policy and lists changes and unavailable values once conflicts are resolved. The [AppKit permission review](../../screenshots/mac-app-store-access/README.md#reviewed-extraction-permissions) shows the archived and proposed modes in a scrolling list before approval. The Windows and Linux dialogs page through the same entries. | #44 |
| New Folder | Toolbar and menu item described as "Create a new folder in the selected place inside the archive"; default name "untitled folder" (strings in the 6.1 resources) | Implemented: inside the selected folder, otherwise the open folder; the platform file manager's default name, numbered when taken; the row is selected with its name editor open, as in Finder, Explorer and GNOME Files; saved as an explicit directory record. [Native capture](../../screenshots/zip-new-folder/README.md) | #32, #153 |
| Settings window | Ten implementation-oriented tabs; Advanced is a long list of unrelated switches | Implemented: [task-based pages with search and one-line explanations](#settings-activity-and-find-a-command), only for what exists | #142 |
| General | Start with empty document or Drop Bar, quit after last window, menu bar icon, Direct Mode default, extract-on-open from Finder with Ctrl+Cmd swap, reset "Don't Ask Me" warnings | Startup and suppressed-prompt choices in Settings; open-means-extract choice with a modifier | #142, #56, #102, #103 |
| Presets | Extract and Save segments; default, favorite star, destination, extra folder for multi-root archives, filter, rename, encoding, flat, empty folders, metadata, conflicts, after-extraction actions | [Presets](../presets.md) in Settings, in the menus and on the command line, with a summary in words, checks before the work and the resolved path. They fill in the windows New Archive and Extract have already, so a preset has no second way to write files and every value is seen before it is used. What the user changes there wins over the preset, then the preset over the settings. There is no batch rename for a preset to hold | #48, #38, #64 |
| Helpers and Archive Types | Separate tabs for helper tools and for default-app handling; a list of extensions not treated as archives (office formats) | Implemented: one Formats page from the support records, with the default application, and a list of types that are not archives. There is no list of helper tools, because ArcForge reads every format by itself | #144, #42, #56 |
| Filtering | Named filters (build artifacts, version-control folders, a regular-expression example) | Implemented: [Select by Filter](#select-by-filter), with every entry a filter takes on screen before anything happens | #47 |
| Files | Per-type double-click action, application and preview mode; Known and Unknown file types | Per-type open rules with the existing handoff | #37 |
| Passwords | Own password manager behind a master password, lock triggers, Touch ID through the keychain, passphrase suggestions, reveal toggle | Use the OS credential store directly; passphrase suggestions and a match indicator; no plain-text password editing | #49 |
| Places | One list with sidebar, Move, Extract and Finder roles per folder; Trash in Move menu; indexing limit per Favorite | Implemented for Favorites: native folder selection, ordered custom places, display-only labels, missing/removable status and bounded nonrecursive refresh. Files and the Move menu read the same list. A role per folder was left out: a folder worth pinning is also a useful destination, and one list is easier to keep. The Extract menu follows with the presets. | #67 |
| Extensions | Quick Look defaults (hidden files, columns, tar size limit); Finder toolbar button, context actions, submenu, folder limits, external drives | Same choices on each platform's preview and file-manager integration. The Quick Look extension reads its columns, Show Hidden Items and expanded folders from its own defaults until a team-signed App Group lets Settings write them ([keys](../../crates/quicklook-macos/README.md#settings)) | #96, #56 |
| Advanced | Concurrency, threads, low priority, learned progress weights, notifications, save-name trimming, binary units, relative dates, ZIP fallback encoding with a confidence threshold, "Do not quarantine extracted apps" | Queue limits and honest progress; clean default save names; display preferences; encoding threshold; download mark carried to extracted files by default | #46, #64, #35, #142, #7, #143 |
| Menus | BetterZip: File, Edit, View, Go, Window and Help cover every command with shortcuts: Enclosing Folder (Cmd-Up), Folder (Cmd-Down), view modes Cmd-1 to 4, pane focus, Find in sidebar, delete variants, document Rename, Move To, Duplicate and Revert To | Implemented: [every command in a menu](../commands.md), checked by a test, with an [Archive menu](#file-and-archive-menus-2026-12-23) of its own, and Find a Command on Windows and Linux. Keep Save As instead of Duplicate because staged edits are not autosaved | #146, #141, #51, #44, #47, #50 |
| Toolbar | Labels under icons; split buttons for Extract, Save, Move, View and Delete; » overflow; search collapses to a button; Icon and Text, Icon Only, Text Only and Customize Toolbar with the AppKit sheet | macOS has the AppKit customization sheet, the toolbar's own context menu with Text Only, and View > Hide Toolbar and Customize Toolbar…, all kept by AppKit's autosave (#211). Find brings back a hidden toolbar or a removed search field, because macOS has no other search field. Windows and Linux provide View > Hide toolbar and toolbar customization in Settings | #149 |
| Toolbar menus | Extract: places, Other Folder… (Cmd-R), extract presets, Edit Presets…. Save: Save, save presets named by outcome (Clean and Zip, Save for PC, Save as Encrypted 7z, Compress and Split for DVD, Zip Contents Individually), Edit Presets…. Delete: Delete Selected, Delete Mac Files, Delete Empty Folders, saved filters, Other…, Edit Filters… | The Extract menu lists the extraction presets, No Preset while one of them is the default, and Edit Presets…. File > New Archive with Preset has the others: they are for new archives, so they are not in a Save menu, which saves the open archive. Enable quick places once the destination policy exists | #38, #48, #47, #44 |
| Favorites sidebar | Search with "Hide follow-up parts of multi-volume archives" and "Show only archives" toggles; lists files of any kind | Implemented: "List every volume of a set" in Settings; archives are identified by content signature | #67, #150 |
| Preview | Full-size preview of the selected file, including rendered PDFs, also for ordinary files in Favorites; wrap lines, preview font size, slideshow | Platform preview service on a bounded copy for broad formats; Favorites file preview kept as a low-priority idea | #52 |
| Window and Help | Transcript (operation log), Drop Bar and queue, Welcome Screen; Help has release notes, contact, support and settings folders | Implemented: an Activity window with copyable reports. Help with release notes, issue reporting and diagnostics without personal data | #147, #103, #148 |
| Installation | Delivered as a ZIP of the app, macOS 13.5 or later. BetterZip menu → Install Command-Line Tool… links a script that hands jobs to the running app into `/usr/local/bin`, asking for an administrator password when needed ([documentation](https://macitbetter.com/library/betterzip/docs/command-line-helper/)) | A disk image per architecture with the drag-to-install window, macOS 11 or later, declared archive types at rank `Alternate` so no default changes, and a standalone CLI that works when the app is closed. Install Command-Line Tool… links it for the current user or for everyone. The app can repair a moved target or remove its own link (#660). [Decision](../decisions/macos-dmg.md) · [install evidence](../../screenshots/macos-dmg/README.md) | #58, #61 |
| Open failure | "An error occurred opening (null)" with Cancel Opening, Open Anyway, Test Archive for a non-archive the sidebar listed | Implemented: the native alert names the case found from the file's content (empty, not an archive with its kind, incomplete, unsupported format, damaged) and offers only Scan for Entries, Open in Default App and Show in Finder where they can work; no "Open Anyway", whose effect would be unclear. Scan for Entries is read-only and marks every entry as recovered, and its listing can be tested (#190). Captures: [why a file did not open](../../screenshots/zip-open-failure/README.md). A file with an archive inside other content, such as an image with a ZIP appended, opens only after the user chooses how to read it: [Open As captures](../../screenshots/open-as/README.md). The Favorites content filter waits for #67 | #150, #53 |
| Nested archives | Double-click, Command-Return or View opens any entry, an archive included, from a temporary folder in the app macOS associates with its type; the documentation and version histories say nothing about browsing an archive inside another, and it was not exercised | Implemented read-only (#54): the child opens in the same window as one more navigation level, with the chain in the path bar, the title and the macOS subtitle; Enclosing Folder at its root, Back and the path bar return to the entry, selected; Forward opens it again. 7-Zip File Manager browses nested archives in place the same way; Ark and File Roller open a new window. Saving a child back is still open in #54. [Decision and measurements](../decisions/nested-archives.md) · [Archives inside the archive](../zip-browser.md#archives-inside-the-archive) · Captures: [archives inside an archive](../../screenshots/nested-archives/README.md) | #331, #54 |
| Test | Toolbar Test action next to Extract and Save; the BetterZip scripting reference shows test commands for one or several archives | Implemented for the whole archive: it runs in the background with a count in the status bar and Cancel Operation, says "all N entries are intact" in the status bar without interrupting, and reports damaged, unchecked or incomplete results in the platform's alert, ending with OK, with an action that selects the entries concerned and a per-entry result in the inspector. A report that found nothing wrong does not need an alert; a damaged archive does. Testing a selection and testing several archives at once are not offered in the window yet; the CLI tests a selection. Captures: [test an archive](../../screenshots/archive-test/README.md) | #45 |
| About | Version with build number, author, acknowledgments of bundled engines | Version, build date and source commit with a copy action; acknowledgments open the bundled notices | #148 |

## Quality dimensions from the 2026-11-28 comparison

This comparison was made under the earlier recreation requirement. Its dimensions remain ArcForge's review checklist; the BetterZip observations are now ideas, not targets. The initial Linux workspace capture in [ZIP extraction](../../screenshots/zip-extraction/README.md) demonstrates working browsing and extraction, but did **not** meet the quality bar. The owner's side-by-side comparison exposed material differences that a broad three-pane review had accepted too readily. Treat the following as concrete acceptance dimensions, not optional polish:

| Dimension | Observation from supplied BetterZip image | Acceptance direction |
| --- | --- | --- |
| Native shell | Window controls and title/action area form one macOS workspace | Use native macOS controls in a unified titlebar; verify the actual Mac build. Keep platform controls on Windows/Linux. |
| Toolbar | Distinct rounded groups of line icons; filename has its own hierarchy | Group actual commands into rounded icon controls with accessible names/tooltips; avoid boxed text menus as the primary visual language. |
| Typography | Regular-weight rows and values, clearly heavier filename/selected basename | Use genuine regular/semibold faces; verify fallback fonts and non-ASCII text. A color change does not create font weight. |
| Pane proportions | Roughly 18% Favorites, 49% contents, 33% inspector within the visible window | Start wide-window defaults near these proportions, keeping pane resizing and smaller-window behavior. Ratios are estimates from raster boundaries, not measured native point values. |
| Outline | Recognizable colored file/folder icons; alternating rows continue below the last file | Preserve disclosure/selection/navigation behavior and continue row striping through the empty table area. |
| Inspector | Centered selected basename; path separately; gray right-aligned labels and readable values | Give ordinary file inspection visual priority. Put ZIP encoding/raw-byte diagnostics under disclosure. |
| Preview | Image uses substantial inspector width and lower-pane space | Render supported real content with bounded background decoding and an aspect-preserving image view. Keep unsupported/oversized content explicit. |
| Evidence | Owner is targeting macOS | Capture the same fixture/state on real macOS, Windows and Linux. Label client-only frames and native-chrome captures precisely; compare each dimension and leave differences open. |

[System glyph fallback evidence](../../screenshots/cjk-filename-fallback/README.md) records Japanese filenames at ordinary and compact widths.

Matching a few panel positions or recording a difference as an adaptation does not close it. Functional tests and successful native bundles are separate evidence from visual acceptance. Native material effects, system menus/pickers and incomplete capabilities must remain explicit gaps until implemented and exercised.

### Rejected native Mac iteration

The owner subsequently rejected ArcForge's empty-window/Open scene in `Screenshot 2026-11-28 at 10.56.59.png` (2048 × 1276 pixels; SHA-256 `7871f826e82e842e3a7780abbea69684225b65e81d2be9971c9428e3f29bc652`). The supplied scene visibly combines real macOS window controls at a different vertical position from the painted toolbar, a handmade `Open ZIP` path-entry window, and largely empty workspace panels. Its exact application commit, OS version and scale were not supplied. This is failed visual acceptance, not evidence that the revised appearance is sufficient.

Normal archive opening must use the native platform file picker. Manual path entry may remain an explicit advanced fallback, not the first user-facing workflow. macOS titlebar controls, toolbar placement/materials and window interaction must be evaluated as one native shell. The renderer choice is an implementation detail and cannot waive that requirement; introduce an appropriate native presentation boundary when necessary while preserving the shared Rust archive core. Include actual empty startup and Open-panel captures alongside loaded text/image scenes. Compare equivalent window sizes and retain constrained-runner scenes as separate narrow-window evidence.

## Workspace contract

### macOS toolbar, semantic side panes, and pane motion — 2026-12-01

Preview is the visual reference for corresponding AppKit materials, controls,
separator rendering, window-state changes, and motion. It is not the source of
ArcForge's pane widths: Files and the inspector retain ArcForge's
archive-oriented proportions and user-resizable limits.

The [default macOS toolbar](https://github.com/stokaro/arcforge/issues/275)
uses AppKit's standard Sidebar item and a tracking separator. While Files is
open, the button sits against the tracked sidebar divider. When the section
gets too narrow, AppKit places the button beside the traffic lights so it
remains available to reopen Files. The split controller routes the standard
button action through the same command as the View menu and Command-B.

Search uses a compact standalone width derived from the window and capped at
240 points. In the integrated-inspector variant it follows the inspector's
animated width; in the Preview-gap variant it remains an independent toolbar
item. The Inspector/Share group and Search retain a standard AppKit space so
their glass backgrounds do not merge into one control. The system toolbar
group reflects the Inspector's open state in its first segment. A toolbar
click and the View menu use the same workspace command. Share stays disabled
while its command is unavailable. The separate inspector uses AppKit's large
segmented control with the system-selected appearance. Overview places the
preview directly below the file name. It uses roughly half the remaining pane
height while reserving space for the property card and closed metadata
disclosure. Expanded metadata extends the scroll area. When verified bytes have no renderable preview, Overview shows a
large system file icon and a **View in Hex** link. The link selects the Hex
tab and uses those same bytes. Both tabs explain the size limit for oversized
files before scheduling a read. On macOS, momentum stops at the scroll limits
in Files and Inspector, as it does in the outline. The [Inspector evidence](../../screenshots/macos-inspector-preview/README.md) shows the native image preview and records how to replay the Hex fallback.
The [preview verification notes](../../screenshots/preview-limits/README.md) record the 25 MiB boundary and PDF scrolling checks.
The [embedded PDF replay](../../screenshots/macos-embedded-pdf/README.md) records Quick Look and original Hex in the same detached ArcForge window on macOS 26 and 15.
The Information segment includes the selected file's CRC32 controls.
Deselecting the last entry returns to the archive overview. Clicking the
open archive in Files brings that overview forward without reopening it.
The AppKit path bar navigates on one click. Mouse Back and Forward follow
the folder history.

On Windows and Linux, the archive content surface draws its selected-item
path above the status strip. The window backend has no host control for this
in-archive path. The path uses the same selection and folder history as
AppKit. A single click on a parent moves there, and folders take the same
move or copy drops as the navigation row. A folder change keeps only
selections that remain visible in the destination. Chevron separators follow the
[Windows breadcrumb guidance](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/breadcrumbbar).
The [GNOME Wayland 200% replay](../../screenshots/gnome-hidpi-workspace/README.md)
shows initial layout and an image selection at two window sizes in light and
dark. At the compact width, dragging the table scrollbar brings Ratio into
view while the Inspector and selected entry remain visible.

The compact path scrolls toward the selected item when it overflows and
lets the user scroll back to earlier levels. The
[path captures](../../screenshots/archive-path-bar/README.md) show a selected
file and navigation to its parent and the archive root.

Space on a single selected file, **Preview** in the archive row context menu,
and the inspector's **Open Preview Window** button open a native secondary
window on all three desktop platforms.
On macOS the AppKit button sits at the trailing edge of the filename heading. Space,
Escape, and the window's close control dismiss it. The preview shares the
inspector's verified payload and syntax colors. Text and Hex copy through
the desktop's system clipboard.
The [compact macOS replay](../../screenshots/macos-compact-preview-control/README.md)
checks that the native button remains visible and operable beneath a truncated
filename in both appearances. The [Plasma Wayland replay](../../screenshots/plasma-wayland/README.md#detached-preview-and-system-clipboard)
checks copied bytes and focus return. Egui's embedded fallback provides
a close button when a backend cannot open secondary windows.

For a selected unencrypted ZIP or ZIP64 image whose CRC32 checks and whose
raster decodes within the preview budget, macOS opens the public system
Quick Look panel. ArcForge uses the on-screen row icon as the origin of the
system transition. A clipped or scrolled-away icon supplies no origin,
as does Reduce Motion. Space, Escape, and the system close control return
to the archive's selection. Explicit Hex mode and other content open
ArcForge's detached Preview. The Inspector continues to offer Hex for images.

Quick Look requires a local file URL. The preview worker supplies a
read-only PNG generated from the bounded decoded pixels, without the
archive's original file bytes, path hierarchy, or image metadata. The
worker keeps it in a private session folder while the panel is showing
it and removes the folder when the preview finishes. Content with an
encrypted entry or header and archives opened from the temporary recovery
root stay in ArcForge's preview. A native presentation or encoding failure
falls back to the detached Preview. Windows and Linux use their existing
detached windows. The [macOS Quick Look replay](../../screenshots/macos-archive-quick-look/README.md)
records the real panel and its keyboard dismissal. See [Apple's Quick Look UI documentation](https://developer.apple.com/documentation/quicklookui/qlpreviewpanel).

[Files and the inspector](https://github.com/stokaro/arcforge/issues/273)
slide at their full wrapping width. The outline follows the visible pane
width, and reversing direction keeps the current position. A full macOS
transition takes 0.25 seconds from the first frame that sees the action.
Reduce Motion switches immediately. A semantic `NSSplitView` is a sibling
of Winit's render view: it gives AppKit the real tracked divider and
`NSVisualEffectMaterialSidebar`, while egui drives the rendered pane widths
and archive interaction. The sidebar material continues through the
full-size titlebar, follows active/inactive window state, and uses AppKit's
behind-window blending instead of a fixed translucent color. The central
workspace begins below `contentLayoutRect` and fills the space released by the
sidebar when Files closes.

On macOS 26 AppKit insets the floating sidebar. The window uses the system
window background beneath that inset, so the transparent renderer has a
backing surface at the frame edge. The native split item still supplies the
sidebar material and tracks the toolbar. On macOS 27 the system sidebar
extends to the edge of the window. See Apple's [macOS 26 AppKit session](https://developer.apple.com/videos/play/wwdc2025/310/)
and [macOS 27 AppKit session](https://developer.apple.com/videos/play/wwdc2026/289/).

On macOS 27, Files and the inspector use a translucent system window color
over the AppKit material while the main window is active. The color is
resolved during drawing so it follows the native appearance. AppKit's
inactive material supplies the whole surface after deactivation. This
keeps the active panes readable over dark windows while leaving a smaller
desktop tint visible in the material.

The idle macOS status strip is omitted. Errors, source conflicts, staged edits,
blocking work, and extraction results still expose their actionable status. A
nonblocking preview request never inserts the strip or shifts the row under a
double-click.

macOS Reduce Motion and the Windows client-area animation setting switch
directly between the two layouts when motion is disabled.
The archive navigation row reserves space for the view label and Show All.
At compact widths the breadcrumbs shorten and their hover text gives the
full names. Finder makes room for long names by letting the user widen the
source list. Files starts at the same 18% as before and can now grow to half
the window when space permits. It reserves the inspector's preferred width
within its existing limits, so dragging one divider leaves the other in place.
For example, with a 1,174-point window and a 280-point inspector, Files can
reach 587 points. The limits use the full widths through a slide or reversal.
[Wider Files on four desktops](../../screenshots/wider-files/README.md) shows
the held reversal and the restored width with long names.

The side panes share a width limit that gives the archive at
least 280 UI points when the workspace has room. At smaller effective widths
the archive gets at least two thirds of the available space. This limit
clamps displayed widths while keeping each pane's preferred width for the
return to a larger window. Files and the inspector wrap their controls
when they are narrow. Below 100 UI points, Files gives the row names and
disclosure arrows the space used by icons and counts at the regular width.
Names stay on one line and retain their full labels for hover and accessibility.
[The archive outline](https://github.com/stokaro/arcforge/issues/272)
stops at either end of scrolling and accepts reverse input immediately.
Opening another archive returns the contents to the first row and column.
Within an archive, each scroll area keeps its position when it is hidden
by a view change and shown again. [Linux X11 capture](../../screenshots/archive-open-scroll/README.md)

The [workspace screenshot gallery](../../screenshots/workspace-refinements/README.md)
records the toolbar, compact and zoomed layouts, and file-type rendering.
The [packaged macOS Retina replay](../../screenshots/desktop-workspace/macos-retina-main/README.md)
shows the selected image, its properties, and the collapsed metadata while the
compact table scrolls to the trailing columns in both appearances.

### Empty archive workspace — 2026-12-03

Before an archive is open, the Inspector shows a document icon and one short
hint. Loading an archive restores Archive Info and the applicable Inspector
tabs. The macOS startup screen presents native Open Archive and New Archive
buttons. They open the same AppKit panels as the commands in the File menu. [Workspace captures and keyboard verification](../../screenshots/empty-workspace/README.md)

When vertical space is short, the startup workspace reduces the decorative
drop outline and keeps the hint and both archive actions inside the center
pane. [Native startup captures and compact layout measurements](../../screenshots/compact-startup-workspace/README.md)

### File and Archive menus: 2026-12-23

BetterZip has its archive commands in File. ArcForge did the same, and the
menu grew to 41 rows, about 1,050 points on macOS 26. A 13-inch MacBook Air
shows 956. The last commands were reachable only by scrolling (#966).

File now has what every document application has there: new, open, close,
save, rename, move and revert. The new **Archive** menu, after Go, has the
commands for the contents: extract, add and update, test and repair, convert
and export, passwords, file names and ZIP settings. macOS, Windows and Linux
have the same division, so a command has one place in the documentation.

- **Why not submenus in File.** Each command would be one level deeper, and
  Extract All and Test Archive are the most frequent ones. On Windows and
  Linux both Extract commands left their submenu.
- **Why the name Archive.** Applications name such a menu after the thing it
  acts on: Mailbox and Message in Mail, Image in Photos. WinRAR has a
  Commands menu, which does not say what its commands act on.
- **Shortcuts stay as they were.** Alt+A opens the menu on Windows and Linux.
- A test on each system checks that no menu is taller than the screen of a
  small laptop.

### Settings, Activity and Find a Command

BetterZip 6 has ten Settings tabs, named after parts of the program: Helpers
and Archive Types both deal with formats, and Advanced collects unrelated
switches. Its Transcript window is a text log. ArcForge takes the subjects and
orders them by task (#142, #144, #146, #147).

- **Pages by task.** General, Toolbar, Columns, Extracting, Creating and
  Saving, Opening Files, Formats, Places, Filters, Presets, Passwords and
  Advanced. Each setting has one line that says what it does, so a page
  needs no manual. Settings for features that do not exist yet are not shown.
- **Search finds the setting, not only the page.** It knows synonyms, such as
  "quarantine" and "mark of the web" for the download mark. Twelve pages are
  too many to look through.
- **One Formats page.** A row answers what ArcForge can do with a format,
  what does it, and which application opens the file. The abilities come from
  the support records and a check of this computer, not from a text.
- **A file of another app that is an archive as well is asked about
  (#1057).** BetterZip has a rule per file type, and 7-Zip tries every file
  as an archive first, with another shortcut for the app. ArcForge asks when
  the contents are an archive and another app opens the file: Open as
  Archive, the app by its name, or Cancel, in the system's alert. The
  question comes each time and has no check box, by the owner's decision.
  [Decision](../decisions/nested-archives.md#files-of-another-app-1057)
- **Ask is a choice for macOS metadata (#1108).** Someone who decides for
  each archive had to change the setting each time. The question comes from
  the running extraction, because only the contents of the `._` files say
  whether there is anything to ask. It is an alert of the system without a
  check box, by the owner's decision, and the answer is not saved.
  [Contract](../apple-double.md#ask)
- **The list of formats is sorted and searched as Finder and Explorer do it
  (#1055).** A click on a column title sorts, a second click turns the order
  around, and the system draws the mark: `NSTableView` sort descriptors on
  macOS, the header of the list view on Windows. The search field over the
  list is an `NSSearchField` or an edit field with a cue banner. The field of
  the window finds settings on every page, so the list has one of its own.
  `arcforge_form::Table::matching` holds the order and the search for all three
  systems. Other lists can turn on the same titles, but the toolbar, the
  columns and the places cannot: there the order is the setting. A new
  Settings window starts with the first order, common formats first.
- **A change works at once.** macOS settings windows have no OK button, and
  GNOME's do not either. Windows 11 Settings works the same way, though older
  Win32 property sheets have OK and Apply.
- **Activity is a list, not a text.** The reports are long, so a list with
  filters and the full report of one row below it is easier to read. It has
  no passwords, and no names from an archive that hides them.

The hosts differ where the systems do. macOS has a settings window with a
sidebar, like System Settings, because ten or more toolbar tabs do not fit a window
that also has a search field. It is modeless: macOS applications let you
change a setting and look at the document. Windows has a Win32 dialog with the
same page list at the left, owned by the archive window, as a dialog of a
desktop program is. Linux draws a separate modeless window, because the winit
window has no toolkit; its layout follows the settings of GNOME and KDE, with
the list of pages at the left.

**Where to find settings on Linux**

[GNOME's menu guidance](https://developer.gnome.org/hig/patterns/controls/menus.html)
puts application preferences in the primary menu. [Ctrl+,](https://developer.gnome.org/hig/reference/keyboard.html)
opens them directly. On Ubuntu 26.10, the installed menu resources for
Files 51.0.1, Text Editor 50.1 and Calculator 50.0 all put **Preferences**
in that menu. ArcForge uses a menu bar for archive operations. On Linux
outside Plasma it puts **Preferences…** at the end of **Edit**, where a
user of a traditional GTK menu bar can find it. This is ArcForge's
choice of heading. The command applies even with no archive open.

[KDE's layout guidance](https://develop.kde.org/hig/layout_and_nav/)
supports a menu bar for an application with many commands.
[Dolphin](https://docs.kde.org/stable_kf6/en/dolphin/dolphin/configuring-dolphin.html),
Kate and [Okular](https://docs.kde.org/stable_kf6/en/okular/okular/configure.html)
26.08.1 each exposed **Settings > Configure** followed by the application
name in their menu bars on the same system. On Plasma use **Settings >
Configure ArcForge…**, between **Go** and **Help**. Both layouts keep
**Ctrl+,** and both names in Find a Command. See the [Plasma and X11
captures](../../screenshots/linux-settings-menu/README.md).

On macOS, General holds the preview viewer choice because it applies across
document windows. A new preview uses the current choice. An open preview keeps
its viewer and position. The File menu keeps Command-Y and names the viewer
chosen in Settings (#542).

The macOS toolbar keeps AppKit's own Customize Toolbar, so macOS has no
Toolbar page.

**Shortcuts that are not Finder's or File Explorer's.** [All
commands](../commands.md) have their shortcut in the menus.

| Command | Shortcut | Reason |
| --- | --- | --- |
| Activity | Option-Command-0, Ctrl+J | Mail's Activity window has Option-Command-0. Ctrl+J opens the list of past downloads in Edge and Chrome, the closest thing people know on Windows and Linux. |
| Find a Command | Ctrl+Shift+P | The command palette of Visual Studio Code and Windows Terminal. macOS has the search field of its Help menu instead. |
| Test Archive | Command-T, Ctrl+T | BetterZip has Command-T. File Explorer and Nautilus open a tab with Ctrl+T; ArcForge has no tabs. |
| Outline, Full Paths, Flat List, Columns, Icons | Command or Ctrl with 1 to 5 | Finder and Nautilus use a digit for a view. File Explorer has Ctrl+Shift with a digit. The order is ArcForge's, with the plain list first. |
| Focus Next and Previous Pane | Option-Command-Arrow, F6 | [Below](#move-focus-between-workspace-panes). |
| Extract All, Extract Selected | Command-R, Shift-Command-R | Finder has no Extract. Windows and Linux have no shortcut for them, because Ctrl+R means Refresh there. |
| Refresh Files Pane | F5 | File Explorer and Nautilus use F5. macOS has no key for it; Finder has no Refresh either. |
| Quit | Ctrl+Q on Linux | GNOME's and KDE's standard. Windows shows Exit without a key, because Alt+F4 belongs to the system. |

[Captures on macOS, Windows and Linux](../../screenshots/settings-and-activity/README.md)

The [free macOS edition](../decisions/build-variants.md#what-the-free-edition-has)
has the same windows without the commands and pages that it leaves out
([captures](../../screenshots/free-edition/README.md)). Nothing in it is dimmed to
show what another edition has.

[ArcForge Unpacker captures](../../screenshots/unpacker-free/README.md)
show the separate edition's workspace, menus, and archive refusal alerts.

### Select by Filter

BetterZip has its filters in Settings and applies one by name while it
extracts or saves. The user learns what the filter took from the result.
ArcForge has the rules and what they take in one window (#47), so the list
answers "what exactly?" while the rule is written, and the same list is what
Select, Extract and Delete act on.

- **A list of rules, and fields for the selected one.** BetterZip's sheet, like
  Finder's search, has a line of pop-up menus and a field for each rule. Such
  lines have no room for groups inside groups, an explanation of the value or
  a message about a wrong one, and a screen reader meets the same three
  unnamed controls on every line. The list reads as a sentence, and the
  fields have their names. It also needs no control that the form windows
  did not have on all three systems.
- **Exceptions have their place.** "Leave out" is always on screen below
  "Take". Most filters are "all of these, but not those", which a single
  All/Any group cannot say.
- **The list shows files, not a number alone.** A folder that matches brings
  its contents, so each entry is listed with the folder it comes from.
- **What cannot be answered is listed too.** An archive may have no dates or
  sizes. Such an entry is never taken, and Undecided says why.
- **In the Edit menu, without a shortcut.** It belongs to Select All. Ctrl+S is
  Save, Ctrl+Shift+A is Deselect in KDE, and the numeric keypad's + of
  two-pane file managers is missing on most laptops.

### Inspector filename encoding

The filename override in the Inspector opens the system popup menu on macOS
and Windows. The current codec is marked. A different choice opens the
entry-scoped review before it affects the document. Escape returns focus to
the trigger. Linux uses the workspace dropdown because its winit window has
no shared toolkit menu host.
[Native popup captures and verification scope](../../screenshots/inspector-filename-encoding/README.md)

### Open by Path

`File → Open by Path…` presents an AppKit sheet attached to the archive
window. The focused field scrolls horizontally for long paths. Return opens
the entered path, and Escape preserves the current archive and the draft.
[Native path sheet captures and keyboard verification](../../screenshots/macos-open-by-path/README.md)

Windows presents an owned Win32 dialog with a labeled Unicode edit control,
Open and Cancel. It uses a focused, single-line field so a pasted path can
be submitted without navigating a file picker. The desktop stores the draft
as a native path string across cancellation. The archive uses its ordinary
open transition after confirmation, including the unsaved-changes decision.
The [Windows dialog guidance](https://learn.microsoft.com/en-us/windows/win32/dlgbox/using-dialog-boxes)
describes the system's modal behavior. The [native replay](../../scripts/check_windows_marquee.ps1)
checks the owner, field focus, Unicode text, Escape, and Return.
Linux provides an owned libadwaita path prompt under GNOME and an owned
Qt/Breeze prompt when the Plasma companion is installed. Both focus the
path field and use the same Open and Cancel behavior as the other platforms.
Plasma can use the GTK helper when its Qt companion is unavailable. The
workspace form remains available when the compositor cannot export an owner
or a compatible helper is unavailable. The [Linux X11 and Wayland replays](../../screenshots/linux-open-by-path/README.md)
cover the GTK and Qt/Breeze prompts, Escape, reopening the retained path,
and submitting it with Return.
See [#166](https://github.com/stokaro/arcforge/issues/166).


### macOS filename review — 2026-12-01

**Archive > Filename Encoding…** and **Convert Filenames to UTF-8…** open
an AppKit sheet attached to the archive window. The scope and encoding
menus update the same worker preview used by the workspace commands.
The native table compares current and proposed paths. Selecting a row
reveals the full paths and available evidence. The archive window stays
visible behind the sheet, and Apply uses the worker’s compatibility and
destination checks. [Native filename review screenshots](../../screenshots/macos-filename-review/README.md)
show the encoding, staging, collision, and active outline scenes.

### Native document alert labels — 2026-11-29

**ArcForge decision (#138):** keep the existing Save/Don't Save/Cancel document
lifecycle on every OS and use Windows TaskDialog custom labels instead of
Yes/No/Cancel. Naming the action lets users decide without translating a
question into a yes/no answer. AppKit keeps its native sheet/button ordering;
Linux shows a GNOME message dialog (see below). This changes the native alert only,
without an application-painted replacement or a new confirmation step.
The [capture contract](../native-captures.md#windows-and-linux-native-dialog-observers)
describes owned-window observation and targeted cancellation; native evidence
records the tested OS rather than inferring platform behavior from compilation.

### Native alert layout per platform — 2026-11-29

**ArcForge decision (#171, #172):** each platform's alert follows that
platform's own save prompt rather than one shared layout.

- Windows: ArcForge calls `TaskDialogIndirect` itself, as Notepad's save
  prompt looks. The question is the main instruction in the larger font, the
  consequence sits below it, and the caption is "ArcForge". Save and Don't
  Save have access keys (Alt+S, Alt+N); Cancel follows them and Escape
  chooses it. Cancel is ArcForge's own button with the `IDCANCEL` ID: the
  system's Cancel would be in the Windows display language next to English
  buttons. Return chooses Save in a save prompt and Cancel in Discard and
  Revert, so it never loses data. A save prompt has no icon;
  Discard and Revert, which lose data, keep the warning icon. rfd could set
  none of this. The issue proposed the archive name in the caption; Notepad
  and WordPad use the application name alone, so ArcForge does too.
- Linux: ArcForge runs zenity itself. In zenity 4, an `AdwMessageDialog`, the
  question is the heading and the buttons read Cancel, Don't Save, Save from
  left to right, the order of libadwaita's own save example, so the action
  that keeps the user's work is last. An older layout (Don't Save, Cancel,
  Save) appears in GTK 3 applications; the libadwaita order matches the
  dialog zenity actually draws. zenity 3 shows the question in the body under
  the caption "ArcForge". zenity cannot style Save as the suggested action,
  make it the default, drop its question icon, or attach the alert to the
  ArcForge window.
- Linux, since #172: the alert comes from `arcforge-alert-gtk`, a helper
  executable next to ArcForge that shows an `AdwMessageDialog` itself. It
  keeps the libadwaita order above, styles Save as the suggested action and
  Don't Save (or Discard, or Revert) as destructive, makes Save the default
  in a save prompt and Cancel the default where the choice loses data, shows
  no icon, as libadwaita intends, and is modal and transient for the
  ArcForge window. A separate process keeps GTK out of the window's process,
  which runs winit and egui; GTK in the same process would need its own main
  loop next to winit's. Under X11 the helper sets `WM_TRANSIENT_FOR` and the
  dialog window type on its own window for the ArcForge window ID; under
  Wayland ArcForge exports its surface through `xdg-foreign` (ashpd) and the
  helper attaches to the exported handle. CI verifies the X11 path under
  Openbox. GNOME Shell 46 Wayland verifies the unsaved-changes alert and
  focus return. [Native Close Archive replay](../../screenshots/desktop-menu-shortcuts/README.md#gnome-shell-and-plasma-wayland)
  The helper requires GTK 4 and libadwaita. ArcForge uses zenity when the
  helper is unavailable. Zenity 3 attaches to the window with `--attach`.
  A report shows its details under a collapsed Details expander.
- Linux under KDE Plasma (the third option #172 listed): libadwaita
  ignores the desktop's theme, so under Plasma the unsaved-changes
  question is asked with `kdialog`, Qt's message box in the Plasma style,
  attached with `--attach`. Save is first and the default, as in KDE
  applications' own save prompts, and the box carries the warning icon
  they use. kdialog cannot express every alert: its Continue/Cancel box
  makes Continue the default, so Discard and Revert, where Return must
  choose Cancel, stay with the GTK helper, and so do reports with details
  and extra buttons. The alerts kdialog can express also use it on
  Wayland with [KDE Gear 24.02 or newer](https://github.com/KDE/kdialog/blob/v24.02.0/src/kdialog.cpp#L55-L88).
  ArcForge keeps the exported Wayland parent alive and uses the Qt backend
  that matches the parent. KDialog must advertise the options it needs
  and report a displayed window on Wayland before ArcForge accepts an
  answer. ArcForge disables Qt Wayland reconnect for the helper so a
  compositor disconnect also retains the edits. The title bar reads
  "ArcForge — KDialog", which Qt appends and kdialog
  cannot change. KDialog 22.12 was checked under Openbox. The Wayland
  route has regression coverage for backend selection, compatibility,
  and startup failure. The test container's KWin Wayland process could
  not initialize its Qt platform plugin, so parenting and appearance in
  Plasma Wayland remain unverified. The [optional Qt companion](../../crates/platform-linux/README.md#plasma-document-alerts)
  addresses the alerts in #210 that need a safe default or expandable
  Details with a separate action. The component uses explicit Qt button
  roles and keeps arbitrary archive text in plain-text labels. The
  [KWin X11 captures](../../screenshots/kde-alerts/README.md)
  cover the safe Revert and Discard defaults, Escape in the unsaved-changes
  prompt, and the Details and damaged-entry selection actions in ArcForge.
  The [labwc Wayland reproduction](../../screenshots/kde-alerts/README.md#archive-report-modality-on-labwc-wayland)
  shows a parent row click reaching ArcForge while the Qt integrity report
  is open. The workspace holds archive input until it receives the report's
  answer, including when a compositor forwards the click. One rule holds
  the window still under every alert and under the password prompt. A
  [check of all 64 alerts](../../screenshots/kde-alerts/README.md#every-alert-on-x11-and-wayland)
  on Plasma X11 and Wayland covers their style, buttons, parent, modality,
  Return and Escape. The
  portable menu closes existing popups and ignores clicks in the parent
  until the native alert is answered. An active chooser can finish before
  a report opens, and queued pickers are canceled while the report is visible.
  [Plasma Wayland failure and recovery replay](../../screenshots/zip-open-failure/README.md#plasma-wayland-open-failure-and-recovery)
  Debian 13 packages the external modality fix in KWindowSystem 6.13.0.
  The companion detects the backported package at configuration time.
  A [nested Plasma Wayland replay](../../screenshots/kde-alerts/README.md#debian-13-plasma-wayland)
  verified the owned Breeze extraction and guarded Save dialogs. The
  optional Qt companion can be installed from the
  [Debian 13 package](../../crates/platform-linux/README.md#debian-13-companion-package).
  The [installed-package replay](../../screenshots/kde-alerts/README.md#installed-debian-companion-on-plasma-wayland)
  also verified the integrity report, expanded Details, and damaged-entry selection.
  The [production-deadline replay](../../screenshots/kde-alerts/README.md#guarded-save-expiration-on-plasma-wayland)
  verifies that the installed Breeze review closes at expiry, restores
  keyboard focus, retains the staged rename and original ZIP, and permits
  a successful retry.
- macOS shows ArcForge's own `NSAlert` as a sheet on the archive window,
  in the order rfd's AppKit sheet used before: the first action at the
  trailing edge as the default, Cancel next to it, any other actions
  further along, which gives the standard Save, Cancel, Don't Save
  document alert. A report puts OK first as its default. Reviews that need a scrolling list
  add it as the alert's accessory view. Without a window the alert is
  modal to ArcForge's application. It is never a system notification
  alert: rfd shows one when it has no parent window, and that alert
  belongs to the system and stays on screen after ArcForge exits. When the
  choice loses data, such as Replace File in a save review or Discard
  Changes and Revert, Cancel is the default button, as in the save panel's
  own replace confirmation (#434).
  `NSAlert` gives Return to its first button and Escape to a button titled
  Cancel, so a Cancel added first got only Escape and the sheet had no
  default button. ArcForge gives that Cancel Return, which makes it the
  window's default button with the accent fill, and answers Escape and
  Command-period in that sheet with Cancel through a key monitor, since a
  button has one key equivalent. In a sheet with two buttons, macOS 26
  still lays Cancel out at the leading edge, left of Replace File, although
  it was added first; ArcForge keeps the layout AppKit draws rather than
  moving the system's buttons (run 47432192990, scene 76). Capture scene 76
  presses Escape in the sheet and scene 77 checks that the save was
  canceled. The [macOS 26 capture of scene 76](../../screenshots/rar-support/README.md#macos-26)
  shows the sheet.

### Context menus — 2026-11-29

**ArcForge decision (#162, #166):** the row menu and the menu for the empty
part of the list are the platform's own menus where the platform has them:
an `NSMenu` on macOS and a Win32 pop-up menu on Windows. Linux keeps a menu
drawn in the window, since a winit window has no toolkit menu.

The extraction options and per-item conflict controls open the same system
menu on macOS and Windows. The available choices depend on the placement and,
in the conflict list, the reviewed destination. The launcher shows the
current choice, and the menu marks it. The popup keeps the form compact while
retaining a separate Extract action that authorizes writing. A late choice
cannot apply to a later destination review. Linux keeps workspace popups.
[Apple pop-up button guidance](https://developer.apple.com/design/human-interface-guidelines/pop-up-buttons) ·
[Windows menu guidance](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/menus-and-context-menus)

**ArcForge decision (#166, #665):** every choice from a short fixed list in
the workspace is a pop-up button, and no list box is drawn. That covers the
Inspector's checksum algorithm and filename encoding, the filename fallback
in Settings, the filename and comment encodings of the filename review, and
the extraction policies (If a file exists, If a folder exists, If names
repeat) and per-item conflict choices. The button shows the current value
and a disclosure arrow. It opens the same menu as the context menus, an
`NSMenu` on macOS and a Win32 pop-up menu on Windows, with the current
choice marked. The keyboard focus starts on the first item and returns to
the button when the menu closes. Linux draws the menu, as it does for the
context menus. The Linux Settings window is a separate winit window, so its
menu is drawn in that window rather than in the archive window.
Assistive technology reads the purpose, the value and the pop-up role
(#665). As in native pop-up buttons, the purpose is the name and the
choice is the value, for example "CRC32, pop-up button, Checksum algorithm"
in VoiceOver. AT-SPI gives a combo box no text value, so on Linux the name
also carries the choice, "Checksum algorithm, CRC32". Before this, the
checksum button announced only "CRC32", and the other choices were egui
combo boxes, which drew their own list in every OS.
[Evidence](../../screenshots/native-pickers/README.md).

**ArcForge decision (#664):** when the AppKit shell cannot attach to the
window, ArcForge keeps the window working rather than quitting. The window
draws the menu bar and toolbar that Windows and Linux use, menus are drawn,
and the dialogs use their drawn forms. A warning alert says so once and
offers **Quit ArcForge** next to **OK**. Help > Copy Diagnostics adds a
"Native shell: unavailable" line with the reason. An app started from
Finder has no visible standard error, so the former message there alone
left the user with a window without menus. Quitting at once would have
lost the archive the user asked to open, and a drawn fallback is the same
one the other platforms already use. This is a recorded exception to the
native-controls rule for a failure state only. The drawn menu bar starts
below the title bar, and the side panes are painted because no AppKit
material lies behind them.
[Evidence](../../screenshots/macos-shell-failure/README.md).

The conflict review is an attached AppKit sheet on macOS and an owned dialog
with a system list on Windows. Both use “Choose an action” for a pending
item and show how many actions the user has chosen. The Arrow keys select
an item in the table.
Tab reaches its action selector and the bulk choices. Back returns to the
options, Escape cancels, and Extract remains unavailable until the review can
proceed. Linux uses the same choices in the workspace form. [Extraction
options and conflict captures](../../screenshots/zip-extract-into/README.md)

Checking and extraction use the system progress indicator in an AppKit sheet
or an owned Win32 dialog. ArcForge uses an indeterminate indicator until it
knows the byte total and shows the entry count when it is available. Cancel
requests that the current stage stop. The progress window stays open until
the worker returns an outcome, and the extraction report accounts for any
output already written. Linux shows the same progress and cancellation
state in the workspace.

- One description of the menu (items, enabled state, check marks) comes from
  the workspace; each shell turns it into its native menu. Items are enabled
  from the same state as the toolbar and menu bar.
- Shortcuts appear only where the platform's file manager shows them. The
  macOS Human Interface Guidelines and the Windows desktop guidelines both say
  context menus should not repeat keyboard shortcuts, because the menu bar
  lists them and the context menu is already a shortcut; Finder and Explorer
  follow that. GNOME Files shows them in its pop-over menus, so the Linux
  menu does. #162 asked for shortcuts everywhere; the platform guidelines win.
- Windows menu items get access keys, as Windows menus give every item one:
  Explorer's letter for the common commands (Cu&t, &Copy, &Paste, &Delete,
  Rena&me, Select &All, &Open), otherwise the first letter of the title that
  no other item uses. Open is the bold default item, as the double-click
  action is in Explorer, and the views use radio marks. The menu opens on the
  side `SM_MENUDROPALIGNMENT` asks for.
- Items the app cannot perform yet are left out, not dimmed: the macOS
  guidelines ask context menus to hide unavailable commands, and a dimmed
  Add would read as "not now" for a command that does not exist yet (#33).
  Items that are only unavailable now, such as Paste with nothing cut or
  copied, stay dimmed so the menu keeps its shape.
- The inspector item is "Show Inspector" on macOS, as the menu bar names the
  same command, and "Properties" on Windows and Linux, as Explorer and GNOME
  Files name it.
- Linux draws the menu as GTK does: full-width rows, shortcuts at the
  trailing edge, a dot for the chosen view, arrow keys, Return and Escape.
- The menu opens on the button press on macOS and Linux, as AppKit
  (`rightMouseDown:`) and GTK open theirs, so press, drag and release
  chooses an item; Windows opens it on the release, as `WM_CONTEXTMENU`
  does. Only the primary button drags rows. AppKit's menu tracking takes the
  release, so the macOS shell releases the button in egui after the menu
  opens, away from the window so that it is no click.
- On macOS a right-click outside the selection keeps the selection and rings
  the clicked row, as `NSTableView` does with `clickedRow`; the menu acts on
  that row. Explorer and GNOME Files select the row instead, and so does
  ArcForge there (#178).
- The Win32 menu starts from a message posted to a message-only window, so
  it opens on the next pass of the message loop even while the window
  repaints; a thread timer ranked below `WM_PAINT`. The menu's modal loop
  delivers neither winit's redraw requests nor egui's wake-ups, so while
  it is open a 50 ms timer paints the window directly whenever egui wants
  a frame. Progress and animations go on under the menu, as they do in
  Explorer.
- The empty-area menu clears the selection first, as Finder and Explorer do,
  and acts on the open folder. Shift+F10 opens the menu for the
  selected row, or the open folder's menu when no row is selected. This is
  the same shortcut as in Files. The Menu key is also supported on
  keyboards that have one.
- Both shells open the menu after the current frame, from the platform's run
  loop rather than from inside the window's event handler, so the window
  keeps drawing while the menu is open.

On Linux, **Open With → Other Application…** uses the desktop's OpenURI
chooser. An exported Wayland handle or X11 window ID connects the dialog to
the archive window. ArcForge waits for the portal's response to report
opening or cancellation accurately. [Native GNOME and Plasma replay](../../screenshots/linux-open-with/README.md). [XDG portal parent and open request](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.OpenURI.html#org-freedesktop-portal-openuri-openfile)

The current arrangement, first derived from the BetterZip main-window image, is ArcForge's baseline. Change it only through a recorded design decision:

- Use a quiet, compact title/toolbar area with the archive filename, rounded groups of line-icon actions, and archive search at the upper right. Keep native OS window controls rather than drawing macOS controls on every platform.
- Put the Files sidebar in the left pane. Display the archive's expandable hierarchy in the central contents view. A flat listing and a left folder tree do not together satisfy Outline.
- Place back/forward and the current location above the contents table. Keep Info and selected-content Preview in the right pane.
- Use readable, closely spaced rows, restrained alternating backgrounds and separators, folder/file indicators, disclosure triangles, and blue full-row selection. Support modifier selection, range selection, and Select All.
- The observed visible table columns are **Name, Modified, Size, Kind, Ratio**. Other available metadata belongs in configurable columns or the inspector. Missing data is unknown; it must not become a fabricated date or zero.
- Keep toolbar placement and density comparable at an equivalent logical viewport. Exact icon-to-action mappings or dimensions that cannot be established from the image remain unresolved, rather than being asserted as measured facts.

Use shared styling tokens and native scale factors. Evaluate real text, long paths, non-ASCII names, smaller windows, and light/dark appearances. Keep archive search distinct from Favorites filtering. Treat fake folder counts, disabled controls that look enabled, and progress without a running job as quality defects.

### Open or add a dropped archive

An archive dropped on the workspace can mean switching documents or adding a
single file to the archive already open. One native question identifies both
archives and offers **Open Archive**, **Add to Archive**, and **Cancel**. The
open document's save prompt and the Add input review remain available through
their respective choices. Use the existing AppKit, Win32, and Linux dialog
presenters and their platform button placement. [Apple alert guidelines](https://developer.apple.com/design/human-interface-guidelines/alerts) · [Windows Task Dialog](https://learn.microsoft.com/en-us/windows/win32/controls/task-dialogs) · [GNOME dialog guidelines](https://developer.gnome.org/hig/patterns/feedback/dialogs.html)

[Desktop drop replays and screenshots](../../screenshots/archive-disk-drop/README.md)

### Archive table and Files sidebar

The archive table sorts by column and keeps each folder's children together
in Outline. List shows each name with its full path inside the archive.
The Name column grows to fit sampled paths. In a narrow cell it shortens
the parent path and keeps the file name in view. Flat List shows basenames.
Columns retain the navigable parents, and Icons shows the open folder as a
grid. All five modes work with the same archive and selection model.
In Icons, the name and graphic share one tile. A click on a file name selects
the file, and a double click on a folder name opens the folder. The compact
GNOME replay also verifies detached Preview and focus return in List, Flat
List, Columns, and Icons. [Original frames](../../screenshots/archive-views/README.md)

The column menu provides Folders First, Auto Size Columns, and a choice of
metadata columns. Heading dividers can be dragged to set persistent manual
widths. A heading can be dragged to another place, as in Finder, File
Explorer and Nautilus, and Name stays the first column, as it does in
Finder's list. The menu of a heading has Move Left and Move Right for those
who cannot drag, and the Columns page of Settings has the list with Move Up
and Move Down for the keyboard, because the headings are not Tab stops (#51).
Shift+F10 or the Menu key opens the menu for the focused heading.
Using the menu retains the file selection and returns focus to the heading
when it remains visible.
[Windows keyboard navigation](https://support.microsoft.com/en-gb/accessibility/windows/use-a-screen-reader-to-explore-and-navigate-the-windows-desktop) · [GTK keyboard focus](https://gnome.pages.gitlab.gnome.org/gtk/gtk4/input-handling.html) · [Column menu capture and replay](../../screenshots/column-keyboard-menu/README.md)

The interoperable ZIP metadata remains available
through ArcForge's own outline and inspector. macOS also has an independent
large-icon list setting and a native path bar for the selected item. **Files**
shows folders and ZIPs, progressively loading large listings as users scroll.
The list scrolls horizontally when indentation and filenames exceed the
pane width. The heading and footer stay in place, and the macOS name fade
follows the visible trailing edge. Pinned folder status text fits within the
visible row at the smaller sidebar type size. A long status ends with an
ellipsis, and the folder name takes priority when the pane is too narrow.
The row tooltip retains the full status. The macOS footer uses an AppKit
search field and a button with the system refresh symbol. Keeping these controls in Files scopes the filter and refresh
action to that pane. The clear button belongs to the search field.
The [macOS captures and interaction notes](../../screenshots/macos-archive-table/README.md)
record the window's one-pixel separators, typography and native controls.
During app zoom, macOS keeps cached system file artwork visible while the
renderer loads the requested resolution.
[Native file icon zoom replay](../../screenshots/native-file-icon-zoom/README.md)

Linux uses GTK's themed artwork for folders and file types. A theme can
return a symbolic glyph when it has no regular icon. ArcForge uses that
glyph's alpha coverage and the same foreground as the item's name, so it
stays readable when the appearance or selection changes. Regular icons
retain their original colors. [GTK icon lookup flags](https://docs.gtk.org/gtk4/flags.IconLookupFlags.html)

### Windows and Linux desktop controls — 2026-12-02

ArcForge exposes File, Edit, View, Go, and Help at the top of the window. On Windows
11 the headings and centered title share the caption row with the system window
buttons. The owner’s Fork example showed how to reclaim the separate menu row.
The headings use the workspace layout so they can collapse into a Menu button
at small widths. They open native Win32 popup menus. F10 focuses the headings,
arrow keys move between them, and Alt plus the heading's initial opens its menu.
A caption access key consumes its press and the text it generates. A focused
editor keeps its contents and receives subsequent ordinary typing.
[Native caption focus captures](../../screenshots/windows-caption-mnemonic/README.md)
record opening Go while Search is focused.
[Compact File menu captures](../../screenshots/windows-nested-file-menu/README.md)
record keyboard navigation through recent archives and CSV export, including
focus after the native Save dialog closes.
Windows 10 and windows without DWM frame extension use the standard Windows
title bar and native menu bar. Open with uses the icon reported by each
Shell association. For an indirect packaged logo reference, ArcForge asks
Windows to resolve the installed asset and converts it with Windows Imaging
Component. [Shell association icon locations](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-iassochandler-geticonlocation) · [Indirect packaged resources](https://learn.microsoft.com/en-us/windows/win32/api/shlwapi/nf-shlwapi-shloadindirectstring)

Open with requests icons at the Windows display scale. Its icon bitmaps are 16 physical pixels at 100%,
20 at 125%, and 32 at 200%. The worker caches each file type at the requested size
so moving the window between monitors can refresh the icons. ArcForge's
interface zoom has no effect on the Windows menu.
[Packaged Open With replay](../../screenshots/zip-file-open/README.md#packaged-app-after-a-live-windows-scale-change)
records the system icon and the selected Notepad handler on local drive paths
before and after changing display scale with the archive window open.
The [Windows live workspace scale replay](../../screenshots/windows-live-workspace-scale/README.md)
records the fitted archive window, reachable toolbar commands, and native
menus across 100%, 150% and the return to 100%.
The graphical executable and CLI use the Windows GUI and console subsystems,
respectively. Linux’s
eframe X11 and Wayland surfaces use a client menu. System dialogs use the
desktop portals or the current GTK helper.

The [desktop workspace captures](../../screenshots/desktop-workspace/README.md)
record the resulting control layout and outstanding native evidence.
The [Wayland layout replay](../../screenshots/desktop-workspace/wayland-layout.md)
records empty startup, the image inspector, and the trailing Outline columns
at normal and compact widths in GNOME Shell and Plasma.
The empty Inspector uses a shorter hint when space is tight.
[Native high-zoom captures](../../screenshots/compact-empty-inspector/README.md)
record the legible words and both appearances.
The [native rectangle selection captures](../../screenshots/desktop-marquee/README.md)
record where a drag can start, how autoscroll extends the selection past
the viewport, and what happens on release outside the window. The same
menu, pane toggle, and out-of-window pointer paths were exercised under
[standalone Mutter Wayland](../../screenshots/mutter-wayland/README.md) and
[nested Plasma Wayland](../../screenshots/plasma-wayland/README.md). The Plasma
replay also covers the live motion preference and compact Outline scrolling.

Windows and Linux share the order of the main controls. Files leads, then Open,
Add, and Extract. Edit actions form a separate group. View, Search, and
Inspector align to the trailing edge. Both pane toggles work in the empty
window. The new strip uses measured label widths, quiet focus and hover states,
and icon-only buttons with accessible labels at compact sizes. Lower-frequency
commands remain in the menus. Consistent action placement across desktops was
an observable strength of Fork in the owner’s macOS and Windows examples.

Windows and Linux Outline and Flat List keep the standard Name width in
compact windows. With automatic sizing and the standard columns, metadata
can give up unused space before the horizontal scrollbar is needed. The
minimums account for the sorted header and visible cell labels. A bounded
record of distinct metadata values protects longer labels farther down the
list. If the record exceeds its budget for a column, that column keeps its
ordinary width. Manual widths, extra columns, and the full-path List keep
their sizing rules. The table scrolls horizontally whenever it still overflows.
[Windows input capture for the Name baseline](https://github.com/stokaro/arcforge/blob/f931b34/screenshots/desktop-marquee/windows-x64/down-03-released.png)
[Linux standard and narrow column captures](../../screenshots/desktop-workspace/README.md#standard-archive-columns-on-linux-x11-x64)

The selected archive row clips its fill to the table viewport. The compact
macOS Outline keeps the highlight and filename visible while the Inspector
continues showing the selected file. [AppKit resize captures](../../screenshots/macos-archive-table/README.md#selected-row-during-a-compact-resize)

**macOS Inspector typography.** Use the 11-point small system font for
labels and values, with 13-point semibold titles. The
[Inspector typography captures](../../screenshots/macos-inspector-typography/README.md)
show the complete byte count on the archive overview at 296 points.

**Inspector properties.** The tabbed Inspector uses the same property card for
files, folders inferred from archive paths, and items staged for Save. The
filename remains above the card and the explanation of any staged change sits
below it. This keeps the labels in the same position as selection moves between
item types. The card uses the workspace renderer and its selectable, accessible
labels. [Inspector captures](../../screenshots/inspector-property-layout/README.md) ·
[Windows content layout](https://learn.microsoft.com/en-us/windows/uwp/design/basics/content-basics) ·
[GNOME boxed lists](https://developer.gnome.org/hig/patterns/containers/boxed-lists.html)

When a narrow card can no longer fit a property label and a typical value
side by side, it places the label above the value. The stacked card reduces
its side margins as needed to fit whole label words. Values wrap to the
available width. The File tab accounts for the taller card when sizing a
prepared preview and keeps the existing preview floor. The ordinary
Inspector keeps its labels and values aligned side by side. Size and
Compressed wrap when needed to show the exact byte counts. The File tab
reserves room for the added lines before laying out the preview.
[Compact Inspector captures](../../screenshots/compact-inspector-properties/README.md) ·
[Whole-word caption captures](../../screenshots/compact-inspector-property-labels/README.md) ·
[Exact byte count captures](../../screenshots/inspector-exact-byte-counts/README.md) ·
[Windows responsive layout](https://learn.microsoft.com/en-us/windows/apps/design/layout/responsive-design)

**Compact archive overview.** Archive info and Archive metadata use the
standard heading size when the whole heading fits. A narrow pane uses the
platform's smaller section size and wraps between words. A pane too narrow
for a whole word truncates the label and keeps the full accessible name.
When Select All matches a single visible row, the Inspector follows that
item and reuses an existing file preview. [Native captures](../../screenshots/compact-inspector-overview/README.md)

**File tab height (#435).** For a file with a preview, the File tab gives the
preview up to half of the height below the filename. When the rest cannot hold
the card and the closed Filename and archive metadata header, the property
rows shrink from 36 points to a compact height before the preview gets less
than half. The preview never gets less than its summary line, four text lines
and a scroll bar; below that the tab scrolls, and the closed header follows
the rows out of view. A TAR member's sixteen rows reach that point in the
960 × 640 Windows window ([compressed TAR captures](../../screenshots/compressed-tar/README.md)). The compact row is 28 points on
macOS and Linux and 22 px on Windows, where property lists are denser: the
Details tab of a file's Properties dialog is a report-mode list view with one
line of Segoe UI per row. In the 960 × 671 Windows window the 28 px rows left
the preview about three lines, the last one clipped, and put the header out
of view. Shrinking only the
Windows rows was chosen over a smaller half for the preview, which would
shrink it at every size, and over moving the properties to the Info tab, which
would split one file's facts across two tabs. The macOS and Linux layouts at
1280 × 800 do not change, because their preview stays above the floor.

**Toolbar settings (#149).** On macOS, the native AppKit palette owns item
removal, the display mode, and the default set. The
[original customization and relaunch replay](../../screenshots/toolbar-settings/README.md#macos)
shows Search removed and Text Only retained, then Search and Icons Only
restored and retained after a second relaunch. Windows and Linux have a
Toolbar page in [Settings](#settings-activity-and-find-a-command), and View >
Customize Toolbar opens it directly. A button has a check mark that shows or
hides it, and Move Up, Move Down and Restore Defaults change the list.
Changes update an open workspace immediately through the settings worker.
Newly added commands follow the saved order and use their defaults.
The toolbar skips unknown command IDs when loading a layout. Saving a toolbar
layout removes those IDs from settings that use the current or an older
schema. The saved layout keeps the known commands, their order and visibility,
the label mode, and extension fields on the layout and its remaining commands.
A settings file with a newer schema also retains its unfamiliar command IDs. A future
release that adds a command ID can preserve it on downgrade by migrating
existing settings to the newer schema when it first saves that ID.

The automatic setting keeps the default command order above. Icons only, Icons
and text, and Text only apply to the user's chosen order. Commands that do not
fit move into the More commands menu, retaining split menus and disabled state.
View > Hide toolbar removes the entire command strip and saves the choice.
View > Show toolbar restores the customized buttons in their previous order.
The application menu and its command routes stay available when the strip is
hidden. Ctrl+F or Edit > Search archive opens an independent search row. Its
Close search button clears the active filter and hides the row. Hiding or
showing the command strip preserves the open search and its query.
[Close search captures](../../screenshots/close-archive-search/README.md)
Earlier replays record customization, restart, and reset on both Windows
architectures, Openbox X11, Mutter Wayland, and Plasma Wayland, in the
Settings window before #142. [Toolbar settings captures](../../screenshots/toolbar-settings/README.md)
The [toolbar visibility captures](../../screenshots/toolbar-visibility/README.md)
record the empty workspace, a restart with the strip hidden, and search before
and after restoring it. In Plasma Wayland, a toolbar action chosen by mouse
after Alt+V returns keyboard focus to the existing search field.
[Windows command bar guidance](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/command-bar) ·
[GNOME keyboard guidance](https://developer.gnome.org/hig/reference/keyboard.html) ·
[KDE toolbar layout](https://develop.kde.org/hig/layout_and_nav/) ·
[KDE show/hide toolbar action](https://develop.kde.org/docs/administration/kiosk/keys/)

### Windows workspace

For [#843](https://github.com/stokaro/arcforge/issues/843) and
[#1164](https://github.com/stokaro/arcforge/issues/1164), the owner chose the
Windows 11 prototype with a WinUI 3 window, Rust and XAML. The
[islands experiment](../research/winui-hosting.md) measured startup and memory
and showed that the old window could host individual WinUI controls. Its
focus handoffs and two message loops disappear when WinUI owns the window.
The archive, settings and jobs still use the same Rust commands as the other
desktops. The WinUI list requests only visible rows of a revisioned snapshot.

Each document uses its own WinUI window, selection and XAML root. The shared
desktop router compares file identities on a worker before assigning a window.
A second name for the same file brings its owner forward and keeps any edits.
Closing a window waits for the document to finish saving or ask the user.
The controller releases that document only after WinUI accepts the close.
Other windows keep the dispatcher and the Explorer open-request listener.

The [screen experiment](https://github.com/stokaro/arcforge/actions/runs/52125960857)
compared three small applications. Rust with generated bindings and XAML
used 54 MB installed and 25 MB zipped. The windows-reactor preview used
61 MB and 24 MB and lacked list multiselection and drag events. The C#
variant used 172 MB and 68 MB and needed a second build and an interface
across the document model. These prototype sizes cover the experiments.

The [packaged debug desktop](../../screenshots/p1-desktop/README.md#windows-11-arm64-high-contrast-and-two-displays)
at `715364d1a` reached the four ZIP rows in 1,578 ms on Windows Server 2025
x64 and 7,999 ms on Windows 11 ARM64. Its working set was 115,253,248 and
124,993,536 bytes respectively, with 39,067,648 and 40,845,312 private bytes.
These are single observations including foreground and UI Automation waits.
They do not estimate cold release startup. Both desktops followed a running
theme change and the 96 → 144 → 96 DPI round trip with the keyboard menu.

Follow [Windows command bar guidance](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/command-bar)
and Explorer's archive actions. Keep the title for search, navigation and
the system caption controls. Paint's tool groups and Notepad's editing menus
serve different tasks. The [side-by-side Windows 11 captures](../../screenshots/p1-desktop/README.md#compare-the-windows-11-desktop)
show the different uses of the same vertical space. They exposed a dark
caption with black system buttons and a horizontal offset in the column
labels. Follow the actual window theme for the system buttons on the main,
preview and assistant windows. In a contrast theme let Windows choose.
The list and header share the same column ratios and horizontal insets.
Limit each name to its own grid cell so long entries keep their ellipsis.

| Action | Surface |
| --- | --- |
| Open, New | Home, command bar, Ctrl+O and Ctrl+N |
| Extract, Add, Test, Save, Delete | Command bar with availability from the active document |
| Sort, browse and find | Column buttons, list activation, Alt+Left and Alt+Right for history, Ctrl+F for title search and Escape to clear it |
| Inspector | Ctrl+I or the command bar. A right pane shares space with the list when at least 850 effective pixels are available. In a narrower window it opens over the list on request. |
| Preview | Space or the Inspector opens a separate window. Escape returns to the list. The background worker prepares the image or text. The display caps a text run at 64 KiB of UTF-8 and a hex view at 4 KiB of input. |
| File clipboard and selection | Ctrl+X, Ctrl+C and Ctrl+V act on the archive list. Text controls handle their own clipboard. WinUI owns Ctrl+A and Ctrl+Space in the list. |
| Other list shortcuts | Ctrl+D adds files, Ctrl+Shift+N creates a folder, Ctrl+J opens Activity and Ctrl+Shift+P finds a command. |
| Save As, Undo and Redo | Ctrl+Shift+S, Ctrl+Z and Ctrl+Y. Text fields keep their own undo history. |
| Rename | F2 or the row menu. The native text field replaces the column headings while editing so the selected row stays visible. Enter or leaving the field stages the name. Escape cancels. |
| Other File, Edit, View, Archive, Go and Help commands | More commands (F10), grouped by the shared command inventory |
| Drop from Explorer | The list and Home accept Copy for files and folders. Resolve StorageItems asynchronously. Also accept path drops from the Windows Shell, with normal message filtering. Discard stale replies and use the same Open or Add review as the other desktops. |
| Drag from the list | Record the [pointer press](https://learn.microsoft.com/en-us/windows/windows-app-sdk/api/winrt/microsoft.ui.xaml.uielement.pointerpressed) on the visible row. Retire the handler when WinUI recycles the container. Outside the document window, validate the selection and [release its pointer](https://learn.microsoft.com/en-us/windows/windows-app-sdk/api/winrt/microsoft.ui.xaml.uielement.releasepointercapture?view=windows-app-sdk-1.8) on the list item before OLE takes over. Use the button state in [QueryContinueDrag](https://learn.microsoft.com/en-us/windows/win32/api/oleidl/nf-oleidl-idropsource-querycontinuedrag) to finish the drag. This preserves delayed copying, cancellation and ownership of temporary files. |
| Settings and Activity | Navigation pane |
| Save or discard changes | ContentDialog in the archive window |
| Choose files, folders and destinations | Windows Shell panels |
| New Archive | Owned WinUI window. Name and options sit next to the files at 645 effective pixels or more. The short form, steps, preset, password and dropped files share a single draft. |
| Extraction | Owned WinUI window. Reuse the same destination, limits, conflict choices and progress identities as the other desktops. Show at most 20 pending paths per group. |
| Open a protected archive | ContentDialog with a labeled PasswordBox, press-to-reveal and the optional choice to remember. The field receives focus when the dialog opens. Escape or cancellation by the job discards the question without reading the field. |
| Remaining detailed alerts, standalone password confirmation with suggestions and utility forms | Win32 until the Windows-specific controls and keyboard behavior have WinUI equivalents |

Only the dialog's own archive window is disabled while it is open. The
Windows Shell still owns file and folder pickers. Return commits the field
before advancing a step or creating an archive. A preset name saves the
preset. Escape cancels. Password boxes use press-to-reveal, and a mismatch
cannot enable Create. Extraction progress reports thousandths or shows an
indeterminate bar until a total is known. A stale choice can reach only
the original review's serial. In the event of a XAML error, extraction
returns to the Win32 presenter with the same workspace.

Keep one More commands button. When the primary commands have less than
820 effective pixels, hide their labels. At smaller sizes remove trailing
icons in order, leaving the commands in the menu. This avoids two adjacent
ellipsis buttons with different command sets. The application manifest
requests Per-Monitor V2 before the first window opens so WinUI and secondary
dialogs can use the scale of their own display.

The [runtime manifest](../../release/windows/winui.json) pins SDK 2.7.2.
The two portable staging runs each produced 27 runtime files, the SDK
license and notice, and the proposed Windows terms. These 30 files total
48,089,400 bytes on x64 and 54,724,296 bytes on ARM64. The MSI uses the
same payload. The [release contract](../release.md#windows-app-sdk) covers
updates and the [third-party notices](../../THIRD_PARTY_NOTICES.md) cover
redistribution. The Windows platform crate owns SDK calls, the checked-in
binding projection and its audited interoperation.

**Compatibility shell and command strip exception (#334).** Windows 10
version 1809, a missing runtime and `ARCFORGE_WINUI=0` select the old shell.
If initialization fails, log the reason and start the compatibility window
with the same listener and the original Explorer request. After WinUI takes
the listener on its first document update, report errors in that application.
Starting a second shell could repeat a request or lose unsaved changes.
The separate islands experiment uses `ARCFORGE_WINUI=1`. The following
observations apply to the compatibility shell only.
The Windows `ToolbarWindow32`
control clipped disabled labels in the owner’s startup capture, including
after explicit DPI-adjusted widths. eframe provides the workspace and command
strip so the existing window can arrange and scale them together. Windows owns
the caption buttons, popup menus, pickers, and dialogs. The compatibility
window attaches one system menu bar. Individual popups from painted title
headings could not track a pointer or arrow keys across File and Edit.
Windows now tracks the whole menu, highlights the active heading and
uses the same group initials as the WinUI flyout. The toolbar controls follow
the interacting states and action
grouping of [WinUI 3 Gallery](https://github.com/microsoft/WinUI-Gallery) and
[Windows command bar guidance](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/command-bar).
Review the Linux strip separately under [GNOME](https://developer.gnome.org/hig/patterns/containers/header-bars.html)
and [Plasma](https://develop.kde.org/hig/layout_and_nav/).

The Inspector presents the preview below the filename on all three platforms.
The button next to the filename opens the separate preview window, as does Space.
The main tab places properties under the preview and collapses detailed
metadata. Info includes the checksum and Hex has its own tab. Pane transitions
use a quarter-second motion with immediate layout changes under the platform's
reduced-motion setting. Plasma can disable the transition through the XDG
Settings portal or its native zero animation-duration factor on older releases.

The [Plasma Wayland 200% replay](../../screenshots/plasma-hidpi-workspace/README.md)
shows the compact and normal workspace with Breeze window chrome in both
appearances. The selected preview and property card stay visible while the
table scrolls to the remaining columns.

The checksum control pairs the recorded CRC32 with an on-demand SHA-256
calculation for one saved member. The popup uses AppKit and Win32 menus on
their native shells. The Linux winit workspace uses ArcForge's shared menu
renderer on X11 and Wayland. The worker streams the member's uncompressed
bytes, and Info keeps the digest tied to the selected entry and its verified
source. [Checksum workflow](../zip-browser.md#copy-a-files-sha-256) ·
[Native replays](../../screenshots/inspector-checksums/README.md)

#### Sidebar resize and macOS Files scrollbars

On macOS, each divider follows the pointer down to its usable minimum.
It holds that width until the pointer crosses halfway to the window edge.
The pane closes while the button is held. Reversing past the midpoint
during the same drag restores the pane and resumes resizing. The divider
keeps its resting hairline during the gesture. An already pressed divider
starts resizing after a point of horizontal motion. View and toolbar commands
use the system-aware slide. [AppKit split-view collapse behavior](https://developer.apple.com/documentation/appkit/nssplitviewdelegate/splitview%28_%3Acancollapsesubview%3A%29)
[Native first-movement comparison](../../screenshots/sidebar-resize/README.md#first-movement-of-a-held-divider) ·
[Continuous divider motion traces](../../screenshots/sidebar-resize/README.md#continuous-files-divider-motion-on-macos)

During a drag, AppKit resolves the split layout before ArcForge compares the
arranged pane edges with the workspace positions. A settled divider avoids a
position write while the other pane moves. The native replay checks both edges
when the window itself changes width.
[Native geometry replay](../../screenshots/sidebar-resize/README.md#appkit-divider-geometry-during-drag-and-window-resize)

The root Metal surface stays in the AppKit transaction across pane
motion. Hosted replays measure the archive and native pane edges in the
same composed frames and verify focus in Settings and detached Preview.
[Persistent Metal replay](../../screenshots/macos-transactional-workspace/persistent-metal/README.md)

On macOS 26 the native split view paints the system window background under
the pane effects. The window surface stays clear for behind-window blending.
The inset around Files keeps the ordinary window backing, and Files and
Inspector retain their active and inactive material. [Retina material and edge
replay](../../screenshots/macos-sidebar-material/README.md#system-background-in-the-native-split-view)

The Windows and Linux dividers collapse when pulled below their minimum.
Pulling the same held divider back past that threshold reopens the pane and
resumes resizing. Files and Inspector use 160 and 280 logical-point minimums,
capped for smaller workspaces. Releasing while collapsed commits the close.
The toolbar and View menu restore the width from the start of the drag,
including after a restart. A show command ends any held collapse gesture
and uses the system-aware slide. The opposite pane keeps its size and the
archive keeps its selection. A temporary window or zoom limit preserves
the wider saved width.
[Native restoration replay](../../screenshots/sidebar-resize/README.md#restoring-the-width-from-the-start-of-the-drag)

The macOS Files list uses the workspace renderer to virtualize large trees and
scroll them horizontally and vertically. At the top edge of a scrolled list,
Files lets rows continue under the native titlebar and fades their text, icons,
and selection into its material. The existing list boundary still limits row
input, so the painting under the titlebar cannot capture a click. Files, Inspector, and the previews inside
Inspector share the same scrollbar appearance, which follows the AppKit
[preferred scroller style](https://developer.apple.com/documentation/appkit/nsscroller/preferredscrollerstyle).
The visible knob stays 6 pt wide while idle, hovered, or dragged. The track
stays transparent, and hover and drag increase the knob's contrast. In the
persistent style, the 11 pt gutter keeps the rows clear of the scrollbar. Use
neutral contrast appropriate to the active appearance and preserve the Files
rows' text and selection colors. See [the composed scrollbar captures](../../screenshots/sidebar-resize/README.md#fixed-width-files-scrollbar).

When Files becomes too narrow for its full button row, the search field stays
above one Files actions button. Its menu includes Refresh and the pin, rename,
and reorder commands. The list ends above these controls. The workspace status
strip reserves space for the version and operation controls before laying out
long messages.

In Files, Tab can focus a visible folder or archive row. Shift+F10 or the
Menu key opens that row's context menu. Escape returns focus to the row.
Opening the menu preserves the selection in the archive contents. The same
menu and commands are available by pointer and keyboard.
[Windows keyboard shortcuts](https://support.microsoft.com/en-us/accessibility/windows/keyboard-shortcuts-in-windows) ·
[GNOME Menu key](https://help.gnome.org/gnome-help/keyboard-key-menu.html) ·
[Files keyboard replays](../../screenshots/files-keyboard-menu/README.md)

On macOS, the native titlebar backing and AppKit split view use the pane
widths measured after the workspace lays out both panes in the current
frame. The Files divider is aligned to the closest backing pixel, including
on Retina displays. During a divider drag or a window resize, estimating the
width from the previous frame separates the AppKit material from the divider.
The [KWin screenshot and timing traces](../../screenshots/kde-pane-motion/README.md)
cover both panes and two changes made while ArcForge was open.
The [Plasma Wayland startup replay](../../screenshots/kde-pane-motion/README.md#empty-startup-on-plasma-wayland)
checks both panes with no archive open. It starts ArcForge with each KDE
animation setting and verifies that the toolbar keeps following live changes.
The [GNOME portal run](../../screenshots/desktop-pane-motion/README.md#gnome-46-on-x11-arm64)
observes the same live transitions on GNOME 46 X11 through the public Settings
portal. The [Windows x64 run](../../screenshots/desktop-pane-motion/README.md#windows-server-2025-x64)
checks the same transitions with the client-area animation preference and native pointer input.
The [Windows 11 ARM64 replay](../../screenshots/desktop-pane-motion/README.md#windows-11-arm64)
checks both panes against the live system setting and verifies both directions
of Outline selection with the pointer released outside the window.
Drag a rectangle from blank archive space or the
space in a row outside its icon and name. Shift-drag can start on the item
and keeps previously selected items. Dragging the icon or filename still
moves or copies entries. The rectangle stays anchored in the list while
holding the pointer at either scroll edge. Outside the window, the last
pointer position keeps the selection active until release. In Columns, the
rectangle follows the starting column’s scroll area. Switching apps during the
drag cancels it and restores the previous selection.

The desktop capture observer records the composed Windows window and checks
that the native menu is attached. Windows and Linux workspaces use the remaining
outline width for the automatic Name column while preserving horizontal scroll
for extra fields. The Files footer keeps its five controls in one row.

#### Search in the Files pane

**Edit > Search in Files** focuses the filesystem filter, even with no archive
open. Use **Option+Command+F** on macOS and **Ctrl+Shift+F** on Windows and
Linux. The command reveals a hidden Files pane immediately so users can type
as soon as they invoke the shortcut. Opening Files search preserves the
archive query and selected rows. Command+F and Ctrl+F focus archive search.

#### Move focus between workspace panes

**View > Focus Next Pane** and **Focus Previous Pane** cycle through Files,
archive contents, and the Inspector in visual order. A hidden pane is
skipped. A menu command starts from the pane active before the menu opened.
Files focuses its search field. Archive contents keeps the selected rows
and accepts the archive's navigation keys. In the Inspector, Tab moves
into its controls.

On macOS, use **Option+Command+Right Arrow** and **Option+Command+Left
Arrow**, which follow the BetterZip shortcuts recorded in [#146](https://github.com/stokaro/arcforge/issues/146).
On Windows and Linux, use **F6** and **Shift+F6**. Windows File Explorer
uses the same key pair for major regions. ArcForge uses that pair across
its portable frontends to keep pane navigation consistent and keep plain
arrow keys available to the focused view. [Apple keyboard guidance](https://developer.apple.com/design/human-interface-guidelines/keyboards/) ·
[File Explorer keyboard navigation](https://support.microsoft.com/en-us/accessibility/windows/use-a-screen-reader-to-explore-and-navigate-file-explorer-in-windows)

[Workspace pane focus replays and screenshots](../../screenshots/workspace-pane-focus/README.md)

#### Back and Forward keyboard shortcuts

The Go menu uses the archive's navigation history and disables directions that
are unavailable. Windows and Linux display **Alt+←** and **Alt+→** beside the
commands, following [File Explorer](https://support.microsoft.com/en-us/accessibility/windows/keyboard-shortcuts-in-windows),
[GNOME's standard shortcuts](https://developer.gnome.org/hig/reference/keyboard.html),
and [Dolphin's Go menu](https://docs.kde.org/stable_kf6/en/dolphin/dolphin/command-reference.html).
Plain arrows still navigate archive rows. A focused editor, menu, settings window,
or separate preview keeps its own input. macOS gets the history commands through
AppKit's **Command+[** and **Command+]** menu equivalents. See the [native history captures](../../screenshots/desktop-history/README.md).

Mouse Back and Forward use the same commands and take one history step on
release. GNOME Wayland accepts both standard evdev button pairs through
Mutter. The GNOME replay checks the visible folder before and after the
release in light and dark appearance.
[GNOME mouse history](../../screenshots/desktop-history/README.md#gnome-wayland-mouse-back-and-forward)

#### Open and ascend archive folders

| Go command | macOS | Windows and Linux | Available when |
| --- | --- | --- | --- |
| Open | Command+↓ | Enter | Exactly one folder is selected and differs from the current folder, or one file named as an archive is selected (#54) |
| Enclosing Folder | Command+↑ | Alt+↑ | The archive is open below its root, or is inside another archive |

Both commands browse inside the archive, record a new history step, and
clear the selection from the previous location. Open on an archive opens
it in the window as one more level, and Enclosing Folder at that level's
root returns to the folder that holds it, with the archive selected (see
[Archives inside the archive](../zip-browser.md#archives-inside-the-archive)).
The command was **Open Folder** until it opened archives too; Finder's
Command+↓ opens whatever is selected.
Enclosing Folder follows the current archive location even if the selected
row is elsewhere in an expanded outline. The separate Back and Forward
commands revisit earlier locations. Enter activates focused controls, and
the archive shortcuts leave text editors and the detached preview in control
of their keys. Unmodified arrows keep their existing row and outline behavior.
[Apple's Finder shortcuts](https://support.apple.com/en-us/102650) ·
[Microsoft's File Explorer shortcuts](https://support.microsoft.com/en-us/accessibility/windows/keyboard-shortcuts-in-windows) ·
[Dolphin's Go menu](https://docs.kde.org/stable_kf6/en/dolphin/dolphin/command-reference.html) ·
[Native folder navigation replays](../../screenshots/archive-folder-go/README.md)

#### Nested archives in Linux file managers

Users can copy an archive as one file and still inspect its contents in
the current window. [Files](https://help.gnome.org/gnome-help/files-show-directory-path.html)
and [Dolphin](https://docs.kde.org/stable_kf6/en/dolphin/dolphin/command-reference.html)
both have an editable location and history. Use Ctrl+L to enter the full
path with a trailing `!` and Alt+Left to return. This works without
replacing the normal double-click action or adding a second folder to
every listing. See the [two file managers](../../screenshots/nested-archive-folders/README.md).

#### Desktop menu shortcut labels

The Windows and Linux menus show keyboard shortcuts for common File and Edit
commands, View modes, Search, and Help. The native Windows menus use a trailing
shortcut column. The Linux menu keeps shortcuts visible beside their
commands. Windows shows Ctrl+Y for Redo and Linux shows Ctrl+Shift+Z. Both
aliases remain available.

In the portable menu, the leading column shows a check mark when a setting
is on and a dot for the chosen view. Hover and keyboard focus use the row
background independently. Assistive technology can distinguish settings,
view choices, and commands. The Linux accessibility label includes the
shortcut because the current AT-SPI adapter does not publish the separate
shortcut field. The system menus on macOS and Windows draw their own marks.
[GNOME menu guidelines](https://developer.gnome.org/hig/patterns/controls/menus.html) ·
[KDE interaction guidelines](https://develop.kde.org/hig/getting_input/) ·
[View menu state-mark replays](../../screenshots/desktop-menu-marks/README.md)

When a native Windows file dialog returns focus, the integrated caption menu
waits for the picker response before reading the current command states.
Alt+F can reopen File immediately after Escape cancels an export.
[Windows Save cancellation replay](../../screenshots/windows-file-menu-after-picker/README.md)

When a portable application menu or submenu exceeds the available height,
it scrolls inside the window. Moving keyboard focus reveals the focused
command, and opening a menu again starts at its first row. Scrolling past
a submenu trigger dismisses its child once the trigger is fully clipped.

Ctrl+W closes the archive and keeps the workspace window open. The key uses
the same Close Archive command as the menu and asks what to do with staged
changes. Cancel preserves the archive, edits, and search. A completed close
clears the archive's search row and query. Holding the key does not repeat
the close action. AppKit provides the corresponding
Command+W action on macOS.
[Windows keyboard accelerators](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-accelerators) ·
[GNOME standard keyboard shortcuts](https://developer.gnome.org/hig/reference/keyboard.html) ·
[Desktop archive shortcut captures](../../screenshots/desktop-menu-shortcuts/README.md)

On Windows Server 2025 x64, Alt+V and Alt+F open the native View and
File popups from empty startup and with an archive open before entry selection.
Escape returns to the workspace. [Windows startup keyboard replay](../../screenshots/desktop-menu-shortcuts/README.md#windows-caption-access-keys-at-startup)

#### Linux Wayland window captions

Some compositors delegate the title and window controls to the client.
The Linux desktop enables Winit's Adwaita frame for those sessions.
KWin still provides its server-side decorations. The frame uses the title
supplied by the workspace or secondary window and follows the requested
appearance. Its bundled Cantarell fallback is recorded with the
[font notices](../../licenses/fonts/README.md).
[GNOME and Plasma window captures](../../screenshots/wayland-window-captions/README.md)

#### Linux application menu access

The portable Linux window has no native menu bar host. The menu drawn in the
window uses the same commands for pointer and keyboard input. **F10** opens
File and **Alt** plus a heading's first letter opens that heading. Arrow
keys navigate the bar and its submenus. A stationary pointer can stay over
another heading while the keyboard works. Dismissing a keyboard-opened menu
returns focus to the previous editor, and an inline rename keeps its
keyboard input. **Shift+F10** remains the archive row menu shortcut.
[GNOME keyboard guidance](https://developer.gnome.org/hig/guidelines/keyboard.html) · [Openbox, GNOME, and Plasma window captures](../../screenshots/desktop-menu-keyboard/README.md)

Linux context menus and command-strip popups fit inside the window at large
app zoom. A long menu has a scrollbar and accepts wheel input. Arrow keys
reveal the highlighted command when it moves offscreen and expose its focus
to assistive technology. The popup restores the previous focus when it
dispatches a command or closes on Escape. Each submenu opens at the top, and
returning restores the parent menu's scroll position.
[Compact View popup replay](../../screenshots/linux-compact-menu/README.md) ·
[Compact toolbar overflow replay](../../screenshots/compact-toolbar-overflow/README.md)

The portable application menu also fits inside a short window. File
opens at its first command after dismissal or after switching from a
different heading. The scroll track and arrow keys reach Settings, and
dismissing Settings returns focus to the workspace.
[Compact File menu replay on GNOME Wayland](../../screenshots/linux-compact-file-menu/README.md)
The same compact workspace can open the oldest of twelve recent archives
by keyboard and reach CSV through the three-level export menu. Both
desktop replays verified that canceling export returns focus without
writing a file and that saving preserves archive entry order.
[GNOME replay](../../screenshots/linux-compact-file-menu/README.md#nested-file-menus-on-gnome-wayland) ·
[Plasma replay](../../screenshots/linux-compact-file-menu/README.md#nested-file-menus-on-kde-plasma-wayland)

The scoped replays export the filtered rows in display order through
Current view and the chosen record through Selection. Both formats
preserved Unicode in the output on Windows, GNOME and Plasma. The KDE
FileChooser replay verified both scopes in Breeze Light and Dark,
including focus return on escape and a pointer retry.
[Scoped listing replays](../../screenshots/scoped-listing/README.md)

#### Linux archive row accessibility

Outline exposes a named tree grid and virtual rows with stable identities
across workspace reflow. Selection uses the row's selection state. Visible
folder disclosures have named Expand and Collapse actions. The GNOME
and KDE Plasma replays verified these through AT-SPI alongside pointer
selection and the Inspector preview. [Linux archive accessibility evidence](../../screenshots/gnome-archive-accessibility/README.md)

#### Secondary Settings accessibility

Settings has its own AccessKit adapter. Native actions can open Toolbar,
change its labels and restore defaults. Closing the window returns keyboard
focus to the workspace. Replays exercised UI Automation on Windows and
AT-SPI on Openbox X11, GNOME Shell Wayland and Plasma Wayland.
[Native Settings replays](../../screenshots/secondary-window-accessibility/README.md)

### Light and dark appearance — 2026-11-29

Windows contrast themes supply a separate palette for the workspace. Read
the active system colors through the Win32 adapter and apply the paired
Window, Button Face, and Highlight foregrounds to their matching surfaces.
The saved Light, Dark, or System choice resumes when contrast mode ends.
Both Windows caption paths request a fresh frame on the system theme and
color notifications. Native popup menus follow the system during contrast
mode. [Microsoft contrast themes](https://learn.microsoft.com/en-us/windows/apps/design/accessibility/high-contrast-themes) · [Win32 contrast parameter](https://learn.microsoft.com/en-us/windows/win32/winauto/high-contrast-parameter)

**ArcForge decision (#173, #182):** ArcForge follows the system appearance by
default and offers **System**, **Light** and **Dark** in **View > Appearance**,
where Xcode, Mail and Safari's Reader keep the choice on macOS. The System item
uses each platform's words: "System" on macOS, "Use system setting" on
Windows, as Windows Terminal and Edge say, and "Follow System Style" on Linux,
as GNOME applications say. Settings > General has the same choice (#142).
The choice is saved in the settings file and applied to the
native window, so the macOS title bar, toolbar, menus and sheets and the
Windows title bar and Win32 context menus match the content. On macOS,
Settings uses the workspace as its AppKit appearance source. Its review
sheets use the owning window as their source. AppKit observes the source's
effective appearance, including when Reset restores System.
[AppKit appearance source](https://developer.apple.com/documentation/appkit/nswindow/appearancesource)
On Linux the
portal's `color-scheme` is the system appearance; the GTK alert helper gets
an explicit light or dark choice as an argument, and zenity's alert gets the
appearance through its environment. The Windows compatibility shell uses a light task dialog
for unsaved changes even in dark mode, since it has no dark style.
The packaged window uses a WinUI ContentDialog. A prototype (#965) shows that
WinUI dialogs, menus and command bars work in the ArcForge window; [the
report](../research/winui-hosting.md) has the measurements and the choice
between shipping the runtime and installing it. [Native
captures](../../screenshots/system-appearance/README.md) show the dark window,
alert and row menu on macOS 26, Windows and Linux; list text in both
appearances is [measured against each platform's own
list](../../screenshots/native-type-metrics/README.md#comparison-with-the-native-list).

On Plasma Wayland, a live Breeze palette change updates the KWin title bar
and, in Follow System Style, the workspace. An explicit Light choice keeps
the workspace light through later system changes. The selected file and
its Inspector preview stay in place.
[Live Plasma appearance replay](../../screenshots/plasma-live-appearance/README.md)

The dark palette uses the macOS dark system colors: window and sidebar
backgrounds near (30, 30, 30) to (44, 44, 46), labels at (223, 223, 225),
secondary labels at (160, 160, 165), and the system green (48, 209, 88) and
orange (255, 159, 10) for the change markers. The light palette was checked
against the same rule and BetterZip's active 2x side panes: both side panes use
(238, 237, 236), and secondary text uses (106, 107, 112) to retain 4.5:1 on
that material-colored surface. The moved marker is (201, 100, 0), and the added
marker is (30, 140, 60). A test checks every text and marker pair in both
appearances.

### Ending an inline rename — 2026-11-29

**ArcForge decision (#181):** a click elsewhere in the list keeps the typed
name on macOS and Windows, as Finder and Explorer do, and the clicked row is
selected once the name is staged. On Linux it cancels, as GNOME Files' rename
popover does when it is dismissed. Return stages the name and Escape cancels
on every platform. A name the archive refuses (a collision or an invalid
name) brings the editor back with the typed text and the reason, so a click
never loses what was typed; Finder shows an alert and keeps the editor in the
same case. A right-click on another row with a changed name stages it and
opens no menu, because the selection cannot follow the click while the name
is staged and Windows' menu would act on the selection. A toolbar or menu bar
command ends the editor the same way and runs once the name is staged, as
Finder stages the name before acting.

### Focused text fields — 2026-12-11

**ArcForge decision (#740):** a text field that ArcForge draws has a 2 pt
border in the accent color while it has the keyboard focus. GNOME and KDE
mark a focused field in the same way, and Windows 11 marks its lower edge.
The border is at least 3:1 against the field in both appearances. The
Windows contrast themes keep their own border in the window text color.
The rename editor has no accent border, because the selected row behind it
already has that color. It takes the height of the row, so the name stays
in place when the edit begins.
[Frames](../../screenshots/workspace-native-states/README.md#controls-changed-with-this-set)

### New Archive as a window with pages — 2026-12-26

**ArcForge decision (#1124):** New Archive is one window with six pages:
Files, Purpose, Compression, Protection, Parts and Save. A list at the side
names what is chosen on each. It replaces the chain of alerts and the type
list of the save panel from #502. There, each setting was one alert behind
**Options…**, and nobody could see that parts and recovery data exist only
for RAR. BetterZip 6 keeps such settings in save presets that are named after
their result (see the Presets image above). The page Purpose does the same for
people without presets. The [decision](../decisions/new-archive-assistant.md)
has the pages, the controls of each system and the alternatives.

The window uses the system's controls on macOS and Windows. It is a sheet on
macOS, and a dialog on Windows. Linux has no toolkit for it in ArcForge, so
the app draws it there, as Settings. The password fields are the exception:
Linux asks with the prompt of the desktop. On Windows titles and buttons use
sentence case as the Windows guidelines ask; macOS and GNOME keep title case.

The [native password input replay](../../screenshots/native-password-input/README.md)
records input while the password is hidden, Japanese composition after reveal,
confirmation, and reopening the encrypted archive.

**One suffix rule (#549):** the macOS Format pop-up, the Windows type list's
event sink, the GTK helper and ArcForge's check of the answer each had their
own way of changing the suffix, and they disagreed: the pop-up and the check
kept `notes.txt.tar.gz` for a gzip file, so a gzip stream was written under
a compressed TAR's name, and Windows could double the TAR part. One rule in
`crates/save-name` now serves all of them: the longest known suffix is
replaced, the input's own name keeps its suffix before a stream's and stays
the stem when the type changes, and a suffix the dialog already swapped
gives the same name.

**A typed suffix of another type (#502, 2026-12-05):** decided without the
owner's answer, so it can be revised. A suffix typed for another offered
type chooses that type, and the flow goes on as when the type is changed in
the panel's list: that type's method and level, then its review, with the
chosen folder and name. Until then the panel's type won and the typed
suffix was replaced without a question (#549). We had looked for a native
way to ask. With `allowedContentTypes` set, NSSavePanel asks whether to use
the typed or the standard extension, but it compares the last path
extension with a content type's, no system content type has `.tar.gz` as
its suffix, and its answer changes only the name, not the Format pop-up.
`IFileSaveDialog` and the portal have no such question. Following the
typed suffix needs no question, and the review that follows names the type
before anything is written. `SaveTypes::answer` in `crates/save-name` holds
the rule; the macOS, Windows and GTK panels still rename when their own
type changes. Three choices follow. The longest typed suffix decides also
over a selected stream: `Report.tar.gz` saved as a gzip file is a TAR with
gzip under that name, never `Report.gz`. Only the one input's name with the
selected stream's suffix stays that stream, as `Notes.tar.gz` for a gzip file
of `Notes.tar`. A first version kept the stream for its own TAR twin's
suffix and wrote `Report.gz`; review chose the single rule instead. The name
the panel opened with, left as it was, counts as not typed, because a
chooser that does not rename when its filter changes, such as the portal's
GTK backend, answers with the old suffix. On Windows, a default suffix the
dialog adds to an unknown typed one (`Notes.rar.zip`) is left out:
`OnFileOk` reads the name field as typed.

Open gaps: the Windows and Linux observers do not read back the selected file
type; the captured image shows it. Linux without ArcForge's GTK helper uses
rfd's chooser, which does not report the chosen filter, so the name alone
decides there: for one input `Notes.tar`, `Notes.tar.gz` is the gzip file,
and a TAR with gzip needs `Notes.tar.tar.gz`. Whether the Windows dialog
adds its suffix to a typed `Notes.rar` depends on the suffixes registered on
the machine; the switch was checked by cross-compiling and unit tests, not
in a Windows session. Scenes 55 to 59, 66 to 68, 72, 73, 89, 90 and the new
93 (RAR Options) need a CI recapture.

### Convert an open archive — 2026-12-12

**ArcForge decision (#63):** Put Convert Archive… in File, beside the
archive's save operations. ArcForge uses the system save panel for the
destination and format, and a native review for the effects. The effects
that need consent are visible before writing. A separate entry view
shows source IDs and resolved paths. One background operation writes
the new archive and records its result in Activity. The source stays
open with its selection. The review names a nested source by its full
archive chain so it agrees with the workspace.

### Separate Outputs as compressed files — 2026-12-05

**ArcForge decision for #929**

A Zstandard dictionary ID identifies data.
It gives no path to resolve relative to the source file. Ask for the file
with that ID directly, including in a sandbox. Keep the level selector
and dictionary prompt in [native dialogs](../../screenshots/zstandard-dialogs/README.md)
with the platform's default action and Escape behavior.

**ArcForge decision (#379):** each selected file can become a single-file
stream of its own (gzip, XZ, Zstandard, bzip2, lzip, Brotli or zlib) instead
of a ZIP. Finder's Compress and Windows' Send to compressed folder
write ZIPs only; how BetterZip 6's save presets handle several items was not
checked for this decision. Command-line users get the same result with
`gzip file1 file2`, one `.gz` per file beside its input. ArcForge offers the
formats it writes and verifies, one output per file, through the
single-stream path, into a folder the user chooses.

**One archive for each item** on the page Save of New Archive turns it on, and
the page Purpose has the format (#1124).

A stream holds one file, so a selected folder cannot be one. Rather than
refusing the whole batch, the view **Left Out** on the page Files lists the
folder with its reason. Create is **Create Anyway** then, and the page Save
says that folders are left out. A cancel or failure keeps the outputs already
saved and names them.

### macOS metadata in the inspector — 2026-12-06

**ArcForge decision (#554):** the metadata an archive stores in `._` files
(AppleDouble) is shown where the user looks for it, on the item, and also on
the `._` file itself, from one decoded result. The three designs compared,
the tasks they were walked through and the mockups are recorded in the
[decision](../decisions/apple-double-viewer.md); the hybrid won because the
item-only design has no home for an orphan or a conflict, and the file-only
design fails a user who has never heard of `._` files.

What other tools do, as checked for this decision: Archive Utility and
`ditto -x -k --sequesterRsrc` apply the metadata while extracting and never
show it; Finder's Get Info shows tags and, under More Info, where a file came
from, but only for a file on disk; `xattr -l` lists attribute names with raw
values. None of them shows what an archive holds before extraction. How
BetterZip 6 presents `._` files when browsing was not checked for this
decision. ArcForge takes Finder's words for the values people know (tags
with their colors, Where from), keeps every attribute's exact name and bytes
for the rest, and says plainly that the values are stored in the archive and
are not set on any file.

The section sits under the property card of the File tab, open by default,
with the `._` file's path and Show AppleDouble File first, then the summary
and the groups Finder Info, Extended Attributes, Resource Fork, Other
Records and Problems. The File tab keeps up to 30% of its height for the
section, so its heading, source and summary show without scrolling at the
default window size; the preview shrinks toward its floor to make room. A
`._` file's File tab shows the same groups in place of a preview, and its
Hex tab and the detached preview keep the raw bytes. Copy and Export Value…
are in each value's context menu, a native menu; the export goes through
the platform's save panel. The inspector's contents, the disclosures and
the hex rows included, are drawn by ArcForge like the rest of the
inspector, as no platform has a native control for an inspector's body.

Open gaps: scenes 101 to 104 are new and need CI captures on all three
platforms. Hiding or grouping `._` rows in the list is a separate decision
that has not been made.

### Windows installer — 2026-12-10

BetterZip has no Windows version, so the comparison is with archive managers
users install on Windows and with Windows' own rules. ArcForge ships one MSI
per architecture (#59). Double-clicking it shows Windows Installer's own
progress window and installs for the current user without questions or
elevation; per-machine installation, another folder and `afc` on
PATH are msiexec properties. WixUI's wizard dialogs were declined: they
look like Windows 2000, their bitmaps blur at high DPI, and their folder
check would add an MS-RL custom action DLL. ArcForge registers its ProgIDs
under `OpenWithProgids` and never becomes the default program; Windows asks
the user when a type has no chosen program. The
[decision record](../decisions/windows-installer.md) has the details and the
rejected alternatives, and the
[installer captures](../../screenshots/windows-msi/README.md) show both
architectures. Open gap: a small signed bootstrapper with a task dialog
(for me or for everyone, PATH) would be a better first run than Windows
Installer's own progress window; it waits for signing in #61.

### Compound streams and installer paths

Keep the installer's logical files, synthetic table views and original
streams distinguishable in one outline. The inspector shows the selected
file's row key. Describing the same four tables on every row obscured that
key at narrow widths. A missing cabinet replaces the old preview with a
message naming the cabinet and the action to locate it. Selecting a row
leaves navigation available. [Three desktop captures](../../screenshots/compound-files/README.md)
record both the preview and the missing-media state.

### File names in deep folders

Keep the selected file readable when both sidebars are open. In a compact
window the default indent pushed even **Data.bin** past the Name column
in a firmware volume. Use the full tree depth to choose a smaller step
when necessary. Keep it stable as the user scrolls or expands a folder.

In the Apple Archive examples, reserving room for a full timestamp in
every empty **Modified** cell pushed **Ratio** out of view. When automatic
sizing measures all rows, use the widest visible date or the heading.
Keep the timestamp allowance if more rows exist outside the sample.
The [seven file previews](../../screenshots/file-views/README.md) show
these cases on macOS, Windows and Linux.

### Partition names

In the [first disk captures](https://github.com/stokaro/arcforge/actions/runs/49919187240),
both names in the GPT outline fit on macOS. Windows and Linux cut off the
end of each name while leaving much of **Modified** empty. Even when the
table fits, let **Name** use the spare space if every row lacks a date.
Keep **Modified** visible and sortable. This applies to automatic widths
with the standard columns. A manual width stays as the user set it.
The [disk image gallery](../../screenshots/disk-images/README.md) shows
both full names at the same window sizes, including the 960-point Windows client.

### When a drop delivers a name but no readable file

In the [Linux receiver comparison](../../screenshots/drop-receivers/README.md),
Files copied the bytes. A Flatpak editor displayed the same kind of
path in its title and left the document empty. Report what ArcForge can
confirm, including a late refusal, in the existing accessible status line.
Keep **Extract…** visible there as the next action. A dialog on every
successful transfer would interrupt repeated drags.

## State inventory

This table records intended behavior and the boundaries of the current extraction slice. A target is not a claim that its acceptance criteria are complete. The [native workspace gallery](../../screenshots/betterzip-native-workspace/README.md) contains inspected macOS 26 native windows/Open panel and Windows/Linux client scenes for PR head `2a231383216c71624d8706ff7247901fa9800730`, captured from the identical CI merge tree. It records actual dimensions, source/fixture hashes and remaining differences. The native chrome and picker replace the earlier rejected form; overall BetterZip 6 fidelity and full native interaction coverage remain open.

| State/action | Reference | ArcForge target / acceptance evidence | Remaining scope |
| --- | --- | --- | --- |
| Main archive workspace | Owner's image + main-window guide | macOS attaches an AppKit `NSToolbar` and `NSMenu`, unified native titlebar, system-symbol actions and native archive search; inspected macOS 26 windows are 1280 × 884. Windows/Linux retain the portable toolbar. Genuine font weights and approximately 18/49/33 default panes are present | Exact grouping, document/proxy placement, selected toggle treatment, fixed-column clipping and customization remain open; see the gallery's per-area review |
| Open archive | Main-window guide; rejected handmade Open scene | Normal Open uses a parented native file picker, shared by File/Open, the platform shortcut and the empty-document action; manual path entry is secondary. The actual macOS panel and its parent were captured and the owned panel cancelled by the harness | Full interactive focus/keyboard/cancellation coverage remains; Windows picker was not captured, and a local Linux picker check was blocked by missing portal/Zenity dependencies |
| Outline / Flat | View-mode documentation | Real expandable hierarchy and full-list mode; preserve stable entry identities and selection. The view chosen last opens the next archive (#213) | Columns and Icons |
| Favorites | Main-window/Favorites documentation; owner's expanded filesystem scene | Actual existing Desktop/Documents/Downloads locations, with an existing Home fallback; independent bounded worker, immediate folder listings, disclosures, native paths, refresh and separate Favorites filtering. Real places/counts are visible on all three OS sets; narrow-pane badge clipping was corrected | Full native interaction coverage, persistent/custom places and filesystem change watching; a complete-scan ZIP-extension count is not validated archive content |
| Navigation and selection | Image; documented view/shortcut model | Breadcrumbs above table, modifier/range selection, Select All; exercise with nested fixture | Full native drag/drop and platform keyboard coverage |
| Rename files and folders | [Renaming Files and Folders](https://macitbetter.com/library/betterzip/docs/rename/) | Edit or right-click Rename opens the inline filename editor. Return starts editing on macOS. F2 starts editing on Windows and Linux. Save As publishes verified staged renames. [Native captures](../../screenshots/zip-rename/README.md) show the editor and the staged name on macOS 26, Windows and Linux | Moving entries between folders and batch renaming |
| Archive row context menu | Archive-workspace interaction | Right-click opens the available file or folder actions. A selected row keeps the group for extraction or staged deletion. [Native captures](../../screenshots/archive-context-menu/README.md) show the file menu on macOS 26, Windows and Linux | More entry commands follow their provider capabilities |
| Info / Preview | Owner's image + main-window documentation | Centered basename, separate path and aligned metadata; bounded text and Hex, PNG/JPEG, and scrollable PDF previews; explicit unsupported states | PDF annotations, color management, external editors and further hashes |
| Archive properties and listing export | [Product story #65](https://github.com/stokaro/arcforge/issues/65); the owner's requirement for native OS dialogs | Shared archive/selection properties, full/current/selected scope and CSV/text commands in the existing menu, followed directly by the system Save dialog and cancellable export to a new file. No custom export modal. [Contract](../archive-listings.md); [native Save sheet and export captures](../../screenshots/archive-usability/README.md). The [capture contract](../native-captures.md) requires actual Save-dialog windows on all three OSes | Actual listing Save dialogs and cancellation captured on macOS 26 ARM64, Windows x64 and Linux x64; the gallery records exact sources, owned windows and native pixels. The surrounding Windows/Linux workspace retains its portable controls. Payload testing and cryptographic hashes remain separate operations |
| Filename evidence, review and UTF-8 conversion | ArcForge adaptation for ambiguous ZIP metadata; [filename contract](../zip-browser.md#filename-evidence-and-interpretation) and the owner’s native-dialog requirement | Inspector/Settings choices open a transactional review in the existing central workspace. Full paths, header-qualified evidence and collisions are reviewed before Apply; archive/group/entry scopes, Cancel, Reset and opt-in remembered choices retain IDs and staged edits. Separate conversion previews name/comment/flag/extra effects and stages one Undo/Redo batch; Save As uses actual system panels on every OS. The [acceptance manifest](../filename-workflow-verification.md) distinguishes controller checks, independent ZIP reading and real native scene evidence. The [filename workflow gallery](../../screenshots/zip-filename-workflow/README.md) records ten inspected macOS 26/Windows/Linux scenes, actual native Save As panels, per-image hashes and seven source-bound native capture variants. Earlier [name-evidence captures](../../screenshots/zip-name-evidence/README.md) remain historical evidence for their pinned source | The review surface is an ArcForge adaptation; overall design quality is not established by passing builds or the native scene sequence. General payload replacement, native extensions and broader ZIP variants remain separate work |
| Open an archive file | [Viewing and Editing Files](https://macitbetter.com/library/betterzip/docs/view/) | Double-click hands a checked temporary copy of the selected regular entry to the system's default app. The status bar reports the handoff or error. [Native captures](../../screenshots/zip-file-open/README.md) show the result on all three OS families. A copy changed in another app is asked about when ArcForge quits, and copies a crashed session left are offered at the next start: [temporary copy captures](../../screenshots/temporary-copies/README.md) | Per-type overrides, watching for changes, and saving external edits back into the archive |
| Extract All / Selected | Extraction documentation; Archive Utility, The Unarchiver, Windows Explorer and File Roller for placement and conflicts | Explicit scope into a new or an existing folder. The sheet proposes extracting directly into the chosen folder when everything is inside one top-level item (Archive Utility, The Unarchiver's default) and a new folder otherwise. Existing items take Ask, Replace, Replace if newer, Keep both or Skip, and folders Merge by default. Ask lists every item that needs a choice, with a choice per row and Apply to all, before anything is written; BetterZip, Finder and File Roller ask one item at a time instead, which hides how many remain. Explorer's per-file comparison of sizes and dates is not shown yet. [Native captures](../../screenshots/zip-extract-into/README.md) (#38) | Presets, filters, metadata restoration, sizes and dates of the existing items in the list |
| Destination dialog | Standard macOS panel described by BetterZip, with the OpenZip source as a fallback | A parented native folder picker chooses the folder. An AppKit sheet on macOS and an owned Win32 dialog on Windows present scope, placement, conflict choices and layout. Continue opens the native extraction confirmation. An existing item changes only by an explicit choice. | Linux uses the workspace form, a [recorded exception](../verification/native-controls.md#drawn-controls): the desktop portals offer no extraction form. The conflict list is a separate AppKit sheet on macOS and an owned Win32 dialog on Windows. The progress presentation uses those platform controls and an owned GTK window on Linux. It keeps the in-window control available when the helper or window owner is unavailable. |
| Running / canceled / failed extraction | Documented operations; shared-core safety contract | Actual byte and entry progress, a cancelable worker, and an owned system report with retained-output details. [Native report captures](../../screenshots/macos-archive-metadata/README.md#native-extraction-report) | ETA, independent queued jobs and longer-job cancellation confirmation |
| Empty document | Owner's `image(20261128-100624).png`, with the current v6 shell reference | The empty workspace keeps the Files pane, the archive drop target with Open Archive and New Archive, and an Inspector with a short hint. The gallery shows a fresh macOS startup and the empty state after Close on Windows and Linux | The macOS evidence covers both startup actions. Fresh-process startup and picker interactions for the other platforms remain outside these scenes |
| Loading / filtered / error | Reference evidence per state, OpenZip where unclear | Clear status, stable selection and focus, honest action availability | Expanded visual inventory across all OS families |
| New 7z Archive | Existing ArcForge New Archive action and ZIP input review | New Archive makes a 7z for **As small as possible** and has its block size, dictionary and threads under **Advanced** (#1124). A Windows self-extracting archive on Arm has the recipient's processor there. The result opens as a new document after verification. [7z contract](../sevenz.md) | Solid creation, encryption and editing are tracked by [#78](https://github.com/stokaro/arcforge/issues/78) |
| Archive comment | [Comments](https://macitbetter.com/library/betterzip/docs/comments/) | With nothing selected, the inspector shows an editable archive comment; a draft offers Cancel and Save, and Save stages the comment for the next archive save, as BetterZip's normal (non-direct) mode does. Written as UTF-8. [Native capture](../../screenshots/zip-archive-comment/README.md) | BetterZip edits the comment in an overlay at the bottom of the preview sidebar; ArcForge uses an inline field in the inspector. Entry comments stay read-only in both |
| Delete / Undo / Save / Save As | [Delete](https://macitbetter.com/library/betterzip/docs/delete/) and [staged document mode](https://macitbetter.com/library/betterzip/docs/) | Delete updates the classic ZIP workspace and creates an undo step. The toolbar Save button and File > Save (Command-S) replace the opened archive after verification; Save As (Shift-Command-S) uses the system file panel, which confirms an existing name. A source changed by another application is not overwritten; the status bar offers Reopen. macOS uses AppKit menu actions and the window's document-edited indicator. Leaving staged edits asks Save, Don't Save or Cancel in the standard AppKit document alert sheet; File > Revert to Saved reloads after a confirmation. [Native captures](../../screenshots/zip-save-transaction/README.md); [unsaved-changes alert](../../screenshots/zip-document-lifecycle/README.md) · [Guarded Save on Wayland](../../screenshots/zip-document-lifecycle/README.md#guarded-save-when-closing-on-wayland) · [App Sandbox recovery and extraction](../../screenshots/mac-app-store-access/README.md) | Delete with Filter, save settings and external-editor round trips |
| Password / encryption | Owner's New password sheet | Encrypted RAR and ZIP archives ask for a session password in the platform's own prompt (an AppKit sheet with secure fields, a WinUI PasswordBox or the Win32 fallback, the GTK or KDE helper), and ask again after a wrong one. The page Protection of New Archive types a new password twice. Archive > Set Password… stages a new password, or none, for an open ZIP like any other edit, with Undo; whether to change or remove an existing one is a native alert, not a sheet of its own, because the change needs only the two answers and the same new-password prompt. ArcForge keeps no password manager and no master password: the password lives only as long as the document | Remembered passwords in the OS credential store, passphrase suggestions and a reveal toggle are planned (#49) |
| Save / extract presets | Owner's Settings → Presets and Extract menu | [Preset model](../presets.md) shared by the desktop and the CLI, with a stated order of precedence, import and export, opaque password references and programs that wait for approval; BetterZip stores scripts in its presets and the reference does not show such a question | Rename rules |
| Finder compression menu | Owner's Finder `Docs` scene | External integration reference; not part of the archive workspace implementation | Finder extension, selected-file dispatch, compression presets and creation/collection workflows are planned |
| Native archive hierarchy preview | Owner's Quick Look scene | The [shared bounded hierarchy model](../native-preview-model.md) preserves record identities, hidden-item counts and provider-specific payload availability. The macOS [Quick Look extension](../../crates/quicklook-macos/README.md) (#96) shows it in an AppKit outline: Name, Date Modified and Size by default, Packed Size, Ratio and Kind from the header menu as in Finder, Finder's own kind strings from LaunchServices, dates in the longest of the locale's long, medium and short styles that fits the column, as in Finder's list view, but never "Today" or "Yesterday", because an archive does not record the time zone of a time, columns that fit the panel by giving way in Name while a divider drag trades width with the last column, as in Finder's list view, expansion tooltips for truncated text, system icons per type, a summary from `NSByteCountFormatter`, Show Hidden Items keeping expansion, and Open in ArcForge. It improves on the reference with typed states for damaged, encrypted, partial, too-large and multi-volume archives instead of a blank panel, and puts Open in ArcForge under the states only the application can resolve. The [Explorer preview handler](../../crates/preview-windows/README.md) (#97) shows the same model in File Explorer's preview pane on Windows x64 and ARM64 for every listed format, with Explorer's own list control, tree glyphs, keyboard rules and status line rather than a copy of the Quick Look layout | Every format the core opens by path is declared, and each loaded with its expected state inside the Quick Look sandbox through `qlmanage` on macOS 27.2.1 and through Finder's Space bar on Apple silicon macOS 15.8 and Intel macOS 15.7. A RAR volume set shows Other Volumes Needed with Open in ArcForge, because the sandbox grants the first volume only. The [macOS evidence](../../screenshots/native-archive-preview/macos/README.md) has Finder panel captures with window chrome from CI and client-area frames of the real controller; the [Windows evidence](../../screenshots/native-archive-preview/windows/README.md) covers the preview pane. Open in ArcForge opens a URL with the file's path that ArcForge accepts only from its own extension, checked by code signature before it reads the path; it needs one sandbox exception, Launch Services opens, so the direct edition has it and the App Store edition has neither the exception nor the button ([decision](../decisions/native-preview-hosts.md#open-in-arcforge)). The native check clicks it in Finder's panel on macOS 15 on Apple silicon, on Intel and under Rosetta 2, and on Apple silicon macOS 26, with ArcForge not running and running, and forged requests open nothing. Explorer offers no command area, so there is no Open in ArcForge button on Windows. Installer activation (#98) remains planned; a preview pane is not an Explorer namespace extension |
| Linux archive preview / folder browsing | The owner's Quick Look hierarchy, Files with Sushi and Dolphin's own archive folders | The [Linux study](../decisions/linux-archive-preview.md) tested GTK disclosure rows, duplicate identity and a hidden-item toggle in the native service. Dolphin already supplies navigation. | [Native frames](../../screenshots/linux-archive-preview/README.md) show a handler conflict and an archive refused by KIO. Keep Open With and leave the research module out of packages. |
| Scripting / automation | Owner's Script Editor source image | API examples only; [#15](https://github.com/stokaro/arcforge/issues/15) investigates a typed shared-operation contract, portable scripting options and an optional AppleScript adapter | Engine choice, execution semantics, job/cancellation behavior and platform adapters are research scope; source displayed in an editor is not execution proof |

[Windows archive folders](../../screenshots/windows-archive-folders/README.md)
keep the editor available while Explorer opens an independent read-only
view. File → Archive folders lists the live views and lets a user close
one without closing its archive.

[Protected folder choices](../../screenshots/protected-folders/README.md)
separate unlocking the listing in ArcForge from granting access to
other apps. Files created a thumbnail that survived unmounting. Keep the
default private and mention that consequence before unlocking.

Native ArcForge evidence is indexed in [screenshots](../../screenshots/README.md). Build/CLI smoke results cover their stated targets only; they cannot establish native desktop behavior on other operating systems.

The [native archive workflow](../../screenshots/native-archive-workflow/README.md) verifies
File → Open, keyboard selection, detached Preview and focus restoration,
and Save As cancellation and completion on macOS, Windows, GNOME, and Plasma Wayland.
A separate ZIP reader checks the saved payload and CRC.

The [ZIP extraction scenes](../../screenshots/zip-extraction/README.md) record five actual Linux captures: workspace, selected destination, completion, existing-destination rejection, and cancellation with retained output. Native interaction and an independent file-content check accompany the images. They preserve extraction behavior evidence for their recorded source snapshots. Their text toolbar menus, thin typography and narrow inspector are known visual defects identified by the owner; the captures are not a full-parity sign-off or the target appearance for future work.

### Loaded workspace review for #40

The three native jobs below completed on clean main `94e81b59`. Each opened
`workspace-demo.zip` in Light at 1×, selected `Documents/Guide.txt`, and
recorded the same 170-byte CRC32-verified preview. The pane measurements
come from the captured viewport reports. In each case the three widths are
approximately 18% / 49% / 33% of the client width.

| Desktop | Client size | Files / archive / Inspector (pt) | Regular / semibold weight | Original job artifact |
| --- | --- | --- | --- | --- |
| macOS 26.7.2 ARM64 | 1280 × 800 | 230.4 / 627.2 / 422.4 | System Font 400 / 590 | [AppKit windows and native sheets](https://github.com/stokaro/arcforge/actions/runs/48035214413/artifacts/16155224167) |
| Windows Server 2025 x64 | 960 × 640 | 172.8 / 470.4 / 316.8 | Segoe UI 400 / 600 | [Win32 windows and client states](https://github.com/stokaro/arcforge/actions/runs/48035214413/artifacts/16159056831) |
| Linux x64, Openbox X11 | 1280 × 800 | 230.4 / 627.2 / 422.4 | Open Sans 400 / 600 | [X11 client states and system dialogs](https://github.com/stokaro/arcforge/actions/runs/48035214413/artifacts/16157622915) |

- **Titlebar and controls.** AppKit places the live archive name with the
  grouped actions. Windows keeps the caption with `File`, `Edit`, `View`,
  `Go`, and `Help`, above the command strip. The Openbox capture shows the
  client menu and commands, and its displayed archive name is in the path
  bar. The [Wayland desktop review](../../.research/skills/arcforge-native-ui-ux/references/platform-verification.md#desktop-presentation-review-for-476)
  records compositor chrome and focused commands on GNOME and Plasma.
- **Rows and selection.** The metadata yields row heights of 20 pt on
  macOS, 24 pt on Windows, and 28 pt on Linux X11. The row highlight spans
  the archive table, and alternating stripes continue below the final
  entry. At the 960 pt Windows sample the Ratio header meets the right
  viewport edge. [Windows horizontal access at 125%](../../screenshots/desktop-workspace/windows-11-layout-125/README.md)
- **Inspector and preview.** The selected name heads the text preview in
  all three frames. The verification line precedes the payload, and the
  property list and collapsed filename metadata sit below it. The shared
  input and CRC result establish that the panes show the same archive entry.
- **Related states.** The same native job artifacts include a staged rename
  (`13-staged-rename`), read-only split ZIP Info (`95-split-zip-info`), archive
  open progress (`105-archive-search-status`), and the post-save workspace
  (`09-saved-copy`). The independently driven [Open, preview, and Save
  replays](../../screenshots/native-archive-workflow/README.md) cover picker
  ownership and focus recovery. The [filtered listing
  replays](../../screenshots/scoped-listing/README.md) cover the visible
  matching rows and output on the named Windows and Wayland desktops.

The [matched native state
frames](../../screenshots/workspace-native-states/README.md) extend this
review to fourteen states of the same product code on macOS, Windows ARM64
and Linux X11: fresh start, loaded, staged rename, saved copy, an archive
that changed on disk, closed, the extraction form and its conflicts, a
canceled Add, an incomplete archive and its recovered entries, a read-only
split ZIP, the password prompt and a wrong password. GNOME and Plasma
Wayland show the same flow with the same Linux code. Their source reports
distinguish client-area and composed-window evidence. The AppKit filter
replay adds a verified Search and Clear sequence in both appearances.

This closes the matched set that [#40](https://github.com/stokaro/arcforge/issues/40)
asked for. A state that ships later joins the gallery with the change that
adds it.

## Recording a design decision

**Default application in the macOS App Sandbox (#635).** The native Formats
page invokes Launch Services, which can ask the user to confirm a new default.
The macOS 15 development package returned an underlying `permErr` and left
Archive Utility as the ZIP handler. Formats now explains the corresponding
Finder workflow when the sandboxed request receives that permission error.
The system's choice appears in Opens With after ArcForge refreshes the list.
[Baseline replay](https://github.com/stokaro/arcforge/actions/runs/49597411581/artifacts/16906544587) ·
[Apple’s Finder instructions](https://support.apple.com/guide/mac-help/mh35597/mac)

**Background extraction (#834).** Finder gives file copies a separate
progress window that can be shown again from the Window menu. BetterZip
collects archive operations in its Drop Bar/Queue window. Microsoft describes
File Explorer's independent copy progress dialog as a way to let the owner
window remain usable. [Finder copy progress](https://cartageapp.com/guides/see-copy-progress-mac) ·
[BetterZip operations queue](https://macitbetter.com/library/betterzip/docs/queue/#the-archive-operations-queue) ·
[Microsoft progress dialog guidance](https://learn.microsoft.com/en-us/windows/win32/uxguide/win-dialog-box)

ArcForge uses its existing Activity window for progress, Stop, and the
completed report. **Continue in Background** is a secondary action on the
writing stage of the extraction sheet. It closes the sheet and retains the
same operation. Destination checks and pending reviews still need their own
controls. Closing the workspace window keeps ArcForge's existing Stop and
wait behavior.

**Drop Bar and Collect Mode (#103).** BetterZip starts with an empty
document or its Drop Bar, a separate window of preset targets, and its
Collect mode takes items copied in Finder. ArcForge keeps the tiles
in the window without an archive, under its own drop area, so one window
does both jobs and a drop beside the tiles still opens the archive. Test is
always the first tile. On Wayland, a stationary pointer over a tile keeps
that target while the file manager delivers the file list. The report offers
one acknowledgment after the test has finished.
[File manager captures](../../screenshots/drop-bar-collect/README.md#dragging-from-a-file-manager).
Collect Mode gathers into a list that New Archive
then reviews, so nothing is written before the user sees the plan. [Decision](../decisions/drop-bar.md)

**Spotlight importer (#104).** BetterZip 6 keeps its importer in
`BetterZip.app/Contents/Library/Spotlight`, so Spotlight uses it once the app
is opened. macOS's own importer already indexes the names inside ZIP and TAR
archives. ArcForge's importer covers the other formats, reads only names, and
is installed and removed from the ArcForge menu, because #104 asks for an
explicit choice. [Decision](../decisions/spotlight-importer.md)

**Share extension (#645).** BetterZip 6 ships a Sharing extension, off by
default. ArcForge's extension hands the shared files to New Archive through
the Compress with ArcForge service, so the review, format, folder, progress
and Stop are the window's own and nothing is written by the extension.
[Decision](../decisions/share-extension.md)

**Compact archive controls (#314).** At a 900-point window and 2× UI zoom,
the Windows and Linux capture showed the trailing toolbar controls clipped.
The compact layout keeps both pane toggles, Extract, Save, Search, and the
action menu visible. View joins the existing Delete entry in the portable
menu, which scrolls when the window is short. The search field uses a full-width
row when the toolbar lacks space. The [workspace gallery](../../screenshots/workspace-refinements/README.md)
records the native AppKit layout and the Windows and Linux workspace evidence.

**Packaged AppKit toolbar.** The macOS 26 [package captures](../../screenshots/desktop-workspace/macos-26-layout/README.md)
exercise the release-profile toolbar in light and dark appearances. The SDK
encoded in the executable determines AppKit's toolbar appearance on macOS 26.
The package check verifies the SDK independently of the minimum OS version.

**Filesystem path labels (#159).** The owner identified doubled Windows separators in the extraction captures. ArcForge now displays native path separators directly instead of treating an OS path as an archive entry name. The shared formatter keeps controls, bidirectional overrides and invalid native units visible as escapes; Unix literal backslashes still need escaping because they are filename characters. This retains readable Windows paths without weakening archive-name presentation. The change covers existing controls and does not introduce a custom dialog. Native visual evidence follows the source-bound capture workflow; unit and rendered-text checks do not establish appearance on an unrun OS.

Record the question, the tools and documents consulted, the options seen, the chosen behavior and why. Prefer a convention users already know unless another approach is clearly better for them, and keep ArcForge's staged editing model: do not import immediate destructive editing, silent overwrite or source deletion because a reference application uses it.

Maintain exact source paths, revision, modifications and required notices in [OpenZip reuse](openzip-reuse.md) when OpenZip code or assets are adapted. Leave open quality gaps in this document until they are fixed and recaptured. No additional approval stage is required for ordinary implementation choices already authorized by the project owner.
