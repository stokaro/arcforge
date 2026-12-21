# The ArcForge icon family on the desktop

[macOS](#macos) · [Windows](#windows) · [GNOME](#gnome) · [KDE Plasma](#kde-plasma) · [Browser tabs](#browser-tabs) · [Source art](../../assets/brand/README.md)

December 20–21, 2026 · [Design brief and research](../../docs/design/icons.md) · [Issue #863](https://github.com/stokaro/arcforge/issues/863)

The orange pangolin curls up like an archive. Unpacker Free opens the curl and uses teal. On documents, the small mark identifies ArcForge while the symbol and extension identify the format. Select any scene to inspect the original pixels. These are native desktop captures, including window chrome. No artwork was placed over a screenshot.

## macOS

| Documents in Finder | Dock with both apps | Two editions in Command-Tab |
| --- | --- | --- |
| [![Documents in Finder](macos/01-finder.png)](macos/01-finder.png) | [![Dock with both apps](macos/06-pair.png)](macos/06-pair.png) | [![Two editions in Command-Tab](macos/07-pair-switcher.png)](macos/07-pair-switcher.png) |

| Scene | What to look for |
| --- | --- |
| [01 · Documents in Finder](macos/01-finder.png) | Twelve types in icon view at 108 points. The mark identifies the app. Each format has its own symbol and name. |
| [02 · List view](macos/02-list.png) | Compare each small silhouette with the larger illustration in the same folder. |
| [03 · Dock and workspace](macos/03-dock.png) | The Dock shows the active application. The Inspector previews an actual PNG inside Studio Pack.zip. |
| [04 · Command–Tab](macos/04-switcher.png) | The system puts the closed curl next to Finder and Calculator. The rest of the window remains behind the switcher. |
| [05 · Launchpad on macOS 15](macos/05-launchpad.png) | The ICNS fallback sits among the other applications on the older desktop. |
| [06 · Dock with both apps](macos/06-pair.png) | ArcForge at left and ArcForge Unpacker Free at right. The Dock shows both applications running at once. |
| [07 · Two editions in Command-Tab](macos/07-pair-switcher.png) | The raised head, open scales and teal color distinguish Unpacker Free from the orange curl. |
| [08 · About ArcForge](macos/08-about.png) | The system About panel repeats the icon from the Dock. |
| [09 · Finder in dark mode](macos/09-dark.png) | Check the document shape, the format glyph and the type on the same twelve files. |
| [10 · Default appearance](macos/10-default.png) | The Applications view and Dock use the default appearance selected in System Settings. |
| [11 · Dark appearance](macos/11-dark.png) | The Applications view and Dock use the dark appearance selected in System Settings. |
| [12 · Clear appearance](macos/12-clear.png) | The Applications view and Dock use the clear appearance selected in System Settings. |
| [13 · Tinted appearance](macos/13-tinted.png) | The Applications view and Dock use the tinted appearance selected in System Settings. |
| [14 · Safari](macos/14-tab.png) | The tab strip shows the small mark. The cover uses the full relief. |

### How to reproduce the Mac scenes

Use an isolated Apple silicon desktop at 1920 × 1080, 1×. The main system was macOS 26.6.2 (25G83). Launchpad was captured on 15.7.7 (24G720). For scenes 01–05, build the Free variant from `749640b16`. For 06–14 build both sandboxed variants from `e49cb6240`. These local development builds use ad hoc signatures.

```sh
cargo xtask package --target aarch64-apple-darwin --variant free --release
cargo xtask package --target aarch64-apple-darwin --variant app-store --release
cargo xtask package --target aarch64-apple-darwin --variant unpacker-free --release
```

1. Install the relevant bundles in Applications on separate clean systems for the single and paired cases. Show the Dock at 64 points. Make empty files with the extensions `zip 7z rar tar gz bz2 xz zst tgz tbz2 txz tzst`. They test type lookup only. Choose ArcForge as their handler in the test account and verify the result through Launch Services for all twelve. Wait for Finder to resolve all the icons in a 1056 × 654 window. Switch between 108-point icons and List, then repeat in dark mode.
2. Make a separate ZIP named **Studio Pack.zip** containing the two [source PNGs](../../assets/brand/README.md#source-artwork-and-deliverables) named **01 Pangolin.png** and **02 Unpacker.png**, and a short **Notes.txt**. Open it and select the first image. Wait until the image fills the Inspector and the Dock has settled, then hold Command-Tab. Open Launchpad on 15. In the paired session, open the same ZIP in each app. Place the 914 × 805 and 920 × 805 windows side by side, switch between them, then open About ArcForge.
3. In System Settings, select each icon appearance. Wait for both Applications and the Dock to redraw. Keep the two apps in view. Clear and tinted modes remove much of the color difference. The open scales on the companion help most at larger sizes.

File associations are a user choice. The four appearance captures show the installed applications. **App Store product-page preview remains unverified.** No App Store Connect submission or storefront screenshot was made.

## Windows

### Windows folder and document styles

| Default · Zipped folders | Settings → Formats | Documents |
| --- | --- | --- |
| [![Nine archives as zipped folders](windows/10-folders.png)](windows/10-folders.png) | [![File Explorer icons menu](windows/12-choice.png)](windows/12-choice.png) | [![The same archives as documents](windows/13-documents.png)](windows/13-documents.png) |

1. On Windows 11 Enterprise 25H2 ARM64, install the per-user MSI from
   [the build of `707d5a635`](https://github.com/stokaro/arcforge/actions/runs/50696125769).
   Use the nine files described below and select ArcForge in Windows
   Default apps for 7z, BZ2, CAB, GZ, TAR, XZ and ZIP. LZMA and ZZ
   already use ArcForge on this image.
2. Open File Explorer. Large icons show the type at the lower right.
   In [Details](windows/11-folder-list.png), the small icons retain the
   zipper and the orange mark without the type label.
3. Open `Studio Pack.zip` and press Ctrl+, for Settings. Select Formats,
   tab to **File Explorer icons**, press Alt+Down and choose Documents.
   Switch to Explorer. Close ArcForge and reopen it to check the
   [saved choice](windows/14-reopened.png). Choose Zipped folders to
   [restore the default](windows/15-restored.png).

The [installed-app replay](https://github.com/stokaro/arcforge/actions/runs/50699826350)
at `1bbc8b5f9` checks both changes against all 56 registered icon groups.
Open commands and all 78 extension associations remained unchanged. The
1024 × 768 desktop used the light appearance at 96 dpi and Mesa for the
app. These are unedited desktop frames. The installer does not change an
existing default app to display the new icons. The style control applies
to a per-user installation. Portable and machine-wide installations explain
why the control is unavailable.

### Live previews in Windows Settings

| Folders on first open | Documents highlighted | Escape restores folders |
| --- | --- | --- |
| [![ZIP, 7z, and TAR folders](windows/16-folder-samples.png)](windows/16-folder-samples.png) | [![Documents in the open list](windows/17-document-preview.png)](windows/17-document-preview.png) | [![After Escape](windows/18-preview-canceled.png)](windows/18-preview-canceled.png) |
| **After restarting** | **Folders highlighted** | **After Enter** |
| [![Documents after restart](windows/19-document-samples.png)](windows/19-document-samples.png) | [![Folders in the open list](windows/20-folder-preview.png)](windows/20-folder-preview.png) | [![Folders after Enter](windows/21-folder-confirmed.png)](windows/21-folder-confirmed.png) |

1. Install the per-user MSI on a clean Windows desktop. Open the synthetic
   `Studio Pack.zip`, open Settings with Ctrl+, and select Formats.
2. Tab to **File Explorer icons**. Press Alt+Down, then Home. The ZIP, 7z,
   and TAR samples should change without changing Explorer. Press Escape.
   Reopen the list, press Home, then Enter. Quit and relaunch.
3. Return to Formats. Use End in the open list to preview folders, cancel,
   then repeat and confirm. Narrow the window. The [compact
   layout](windows/22-compact.png) puts the samples below the explanation.

The [build and first replay](https://github.com/stokaro/arcforge/actions/runs/50708277657)
used the app at [`312dd6369`](https://github.com/stokaro/arcforge/commit/312dd63699fa17b9e6359fd93dbc6cb5ad802dc1).
The [second replay](https://github.com/stokaro/arcforge/actions/runs/50710400968)
verified the same MSI by SHA-256. Its [driver](https://github.com/stokaro/arcforge/blob/ee68ce03a4fc366bc7283460580f343b6f683f50/scripts/probe_archive_previews.ps1)
captured the composited Settings frame directly, including native chrome.
These unedited images come from Windows 11 25H2 ARM64 build 26200.10251
at 96 dpi in light mode. The normal window measured 755 × 538 pixels and
the narrower one 522 × 611. Each sample measured 48 × 48. Across 11 frames
all 45,813 opaque pixels matched the corresponding 48 px exports exactly.
The replay checked both directions, including each canceled change,
all 56 icon groups and opening commands, and all 78 associations.
This setting is specific to Windows. The macOS and Linux surfaces above
and below are unchanged.

### Mouse previews at three display scales

| Point at Documents, 125% | Point at Zipped folders, 125% | Compact window, 150% |
| --- | --- | --- |
| [![Document samples while folders are saved](windows/23-hover-documents.png)](windows/23-hover-documents.png) | [![Folder samples while documents are saved](windows/24-hover-folders.png)](windows/24-hover-folders.png) | [![Three samples below the description](windows/25-compact-150.png)](windows/25-compact-150.png) |

Open the list as above and move the pointer to the other row without clicking.
The highlighted row drives all three samples. The field above it still shows
the saved style. Press Escape to return to the saved set. Repeat from the
other style, then narrow the window. The desktop capture includes the native
window frame and open list. The system pointer itself is absent.

These are unedited light-mode captures from Windows 11 25H2 ARM64 build
26200.10251. The [installer build](https://github.com/stokaro/arcforge/actions/runs/50725451525)
at [`c053d1953`](https://github.com/stokaro/arcforge/commit/c053d195316f5d2d52e5e9043cdf50b1364a32a8)
uses the same Windows form, icon resources and MSI rules as
[`2406808b3`](https://github.com/stokaro/arcforge/commit/2406808b3a8f7ec235a8ea07119a3367cd108751).
The first replay stopped at a focus query after building the installer.
The [updated driver](https://github.com/stokaro/arcforge/blob/18aa0236577e4a8488e38690e888a03deac39f38/scripts/probe_archive_previews.ps1)
used the MSI with SHA-256 `7534843dd0f687b1b3576d164d6c250ade89a68911c5a92df961888cc71014b2`.

| Scale | Normal window (px) | Compact window (px) | Icon (px) | Opaque pixels matched |
| --- | --- | --- | --- | --- |
| [100%](https://github.com/stokaro/arcforge/actions/runs/50727637338/job/156534005123) | 755 × 538 | 522 × 571 | 48 | 62,559 / 62,559 |
| [125%](https://github.com/stokaro/arcforge/actions/runs/50728060790) | 862 × 714 | 654 × 714 | 60 | 99,738 / 99,738 |
| [150%](https://github.com/stokaro/arcforge/actions/runs/50728060790) | 1,079 × 891 | 786 × 858 | 72 | 142,344 / 142,344 |

At each scale, compare the three native icon rectangles in each of 15 frames
with the ZIP, 7z, and TAR exports at the same size. Check the installed icon
groups during hover and after Escape, then verify both committed styles and
the original opening commands and associations. An earlier 125% run lost
focus to Windows setup. The table uses the clean rerun.

### Windows document icons and system surfaces

Scenes 01–09 predate the style choice. They show the Documents design,
the app's own icon and the original associations on a clean system.

| File Explorer | Taskbar and workspace | Start search |
| --- | --- | --- |
| [![File Explorer](windows/01-explorer.png)](windows/01-explorer.png) | [![Taskbar and workspace](windows/04-taskbar.png)](windows/04-taskbar.png) | [![Start search](windows/06-start.png)](windows/06-start.png) |

| Scene | What to look for |
| --- | --- |
| [01 · File Explorer](windows/01-explorer.png) | Nine associated types in File Explorer. The shape identifies the format and the small orange curl identifies ArcForge. |
| [02 · Details](windows/02-list.png) | The same nine files at the smallest size. Shape and color replace the type ribbon. |
| [03 · Extra large icons](windows/03-zoom.png) | Explorer shows the largest resources. Only the upper rows fit in this window. |
| [04 · Taskbar and workspace](windows/04-taskbar.png) | The active taskbar button shows the curled pangolin. The larger image is the file being previewed in the Inspector. |
| [05 · Alt+Tab](windows/05-switcher.png) | Switch between ArcForge and File Explorer while Studio Pack.zip is open. |
| [06 · Start search](windows/06-start.png) | Open Start and search for ArcForge. The match in the program list and the larger detail panel use the installed artwork. |
| [07 · Windows contrast theme](windows/07-contrast.png) | The orange artwork remains recognizable beside the dark background and the system selection color. |
| [08 · Microsoft Edge](windows/08-tab.png) | The real browser tab and the brand guide use the same curled silhouette. |
| [09 · Before changing defaults](windows/09-defaults.png) | A clean installation leaves the existing handlers in place. The Explorer view still has several system folder icons. |

### How to reproduce Windows scenes 01–09

Use Windows 11 Enterprise 25H2 ARM64, build 26200.10251, at 1024 × 768 and 96 dpi. Install the per-user MSI from the [packaging run](https://github.com/stokaro/arcforge/actions/runs/50609867022) at `5d87983d1`. The hosted session used Mesa 26.3.1 software rendering for the app. Explorer and Start render the shell resources. The [desktop replay](https://github.com/stokaro/arcforge/actions/runs/50623569528) supplies the Windows scenes except for [Alt+Tab](https://github.com/stokaro/arcforge/actions/runs/50622898676).

1. Create a ZIP with **Pangolin.png**, **Notes.txt** and **Drawings/Archive.txt**. Put the SVG in TAR, 7z and CAB archives. Compress short text into BZ2, GZ, LZMA, XZ and zlib (`.zz`) files. Check File Explorer before changing defaults. On this machine LZMA and ZZ already used ArcForge.
2. In Default apps, select ArcForge for ZIP, 7z, TAR, CAB, GZ, XZ and BZ2. Verify each class and its icon resource. Return to the maximized Explorer window and wait for the nine document icons to settle. Use large icons, Details and extra large icons. At the smallest size the glyph must work without the ribbon.
3. Fill the work area with ArcForge and select **Pangolin.png**. Wait for the loaded preview, open Alt+Tab with File Explorer running, then search Start for ArcForge. Repeat with a system contrast theme. The high-contrast frame tests the workspace and taskbar. File-type coverage is limited to the separate Explorer scenes.

## GNOME

| Files in light mode | Files in dark mode | Super+Tab |
| --- | --- | --- |
| [![Files in light mode](linux-gnome/01-documents.png)](linux-gnome/01-documents.png) | [![Files in dark mode](linux-gnome/02-dark.png)](linux-gnome/02-dark.png) | [![Super+Tab](linux-gnome/04-switcher.png)](linux-gnome/04-switcher.png) |

| Scene | What to look for |
| --- | --- |
| [01 · Files in light mode](linux-gnome/01-documents.png) | Optional Adwaita theme with the document family. The icons come from the file manager's MIME type lookup. |
| [02 · Files in dark mode](linux-gnome/02-dark.png) | The same directory in the dark theme. The edge of the white document remains visible. |
| [03 · Archive and Inspector](linux-gnome/03-running.png) | The workspace uses the desktop font and file icons. A PNG from the test archive is open in the Inspector. |
| [04 · Super+Tab](linux-gnome/04-switcher.png) | ArcForge and Files appear in the system switcher. |
| [05 · Applications and dash](linux-gnome/05-grid.png) | Open Show Applications with ArcForge running. The grid and dash show different sizes of the same icon. |

## KDE Plasma

| Dolphin in light mode | Breeze square variant | Application Launcher |
| --- | --- | --- |
| [![Dolphin in light mode](linux-kde/01-documents.png)](linux-kde/01-documents.png) | [![Breeze square variant](linux-kde/05-breeze.png)](linux-kde/05-breeze.png) | [![Application Launcher](linux-kde/07-launcher.png)](linux-kde/07-launcher.png) |

| Scene | What to look for |
| --- | --- |
| [01 · Dolphin in light mode](linux-kde/01-documents.png) | Optional Breeze theme with the document family. The icons come from the file manager's MIME type lookup. |
| [02 · Dolphin in dark mode](linux-kde/02-dark.png) | The same directory in the dark theme. The edge of the white document remains visible. |
| [03 · Archive and Inspector](linux-kde/03-running.png) | The workspace uses the desktop font and file icons. A PNG from the test archive is open in the Inspector. |
| [04 · Alt+Tab](linux-kde/04-switcher.png) | ArcForge and Dolphin appear in the system switcher. |
| [05 · Breeze square variant](linux-kde/05-breeze.png) | The alternate theme uses the archive seam and a square silhouette. It leaves more space for the format label. |
| [06 · Smaller tiles](linux-kde/06-small.png) | The square format system at a second zoom level in Dolphin. |
| [07 · Application Launcher](linux-kde/07-launcher.png) | Search for ArcForge in Plasma. Compare the application match with the running task in the panel. |

### How to reproduce the Linux scenes

Use Ubuntu 26.10 on ARM64. The Wayland sessions were GNOME Shell 51 with Files 51.0.1 (1500 × 900) and Plasma with KWin 6.7.5 and Dolphin 26.08.1 (1600 × 1000), both at 1×. These were isolated nested desktops on virtual displays. The app ran in a 1280 × 755 workspace. Build `cargo build --locked -p arcforge -p arcforge-cli` at `5d87983d1` on GNU Linux. The captures use this debug binary with the corresponding installed launcher and hicolor resources. The optional [icon themes](../../assets/brand/README.md#optional-linux-icon-themes) are from `533725b86`.

1. Make small valid ZIP, 7z and TAR archives and gzip, bzip2, xz and Zstandard variants of the TAR. Include aliases and repeated types to check consistency. Confirm that the file manager recognizes the MIME types, then view the folder in an icon grid with previews disabled.
2. Compare the desktop's default icons to **ArcForge Adwaita** or **ArcForge Breeze** in a test account. Wait for the file manager to refresh, switch between light and dark, then try **ArcForge Breeze Zip** at two zoom levels. The GNOME dark run also requested the dark scheme from libadwaita. The square variant fits Dolphin's native vocabulary and leaves more space for labels. The folded page is easier to match across platforms.
3. Open **Studio Pack.zip**, select the orange PNG and wait for the complete Inspector image. Open the desktop switcher with Files or Dolphin running. On GNOME open Show Applications. On Plasma search the Application Launcher for ArcForge.

The package installs **hicolor fallback icons**. A desktop theme can supply its own MIME icons first. On the unmodified test desktops Files kept its own icons and Dolphin showed ArcForge's for TAR.ZST only. The document grids show opt-in themes. Installing ArcForge does not select a global theme.

## Browser tabs

| Safari on macOS | Edge on Windows | Chrome on Linux |
| --- | --- | --- |
| [![Safari](macos/14-tab.png)](macos/14-tab.png) | [![Edge](windows/08-tab.png)](windows/08-tab.png) | [![Chrome](linux-chrome/01-tab.png)](linux-chrome/01-tab.png) |

Open the [local guide](../../assets/brand/guide/index.html) in a browser with the tab strip visible. Wait until both the title and favicon have settled. The [Linux run](https://github.com/stokaro/arcforge/actions/runs/50630203022) used Chrome 158.0.8127.88 on a 1440 × 900 desktop with two tabs. These are local pages. The guide cover uses a detailed illustration while the favicon uses fewer contours.

## Visual review

The closed curl and teal companion stay distinct at the captured switcher size. At 1×, the gold pull reads best in the large artwork. In the smallest rows the document glyph and color do more work than the miniature curl. Windows' largest view naturally extends below the window. The Mac side-by-side windows shorten long names. In the running-app scenes the toolbar, row selection and Inspector stay separate, and the large pangolin is the selected archive member. The system icon appears in the Dock, taskbar or switcher. Dates, installed apps, wallpaper and other shell details can vary.

The evidence covers desktop appearance. It does not certify high-density rendering on every display, accessibility, file-format support or distribution signing. ArcForge Unpacker Free ships as a separate application on macOS. Its export assets for other systems are design deliverables only.
