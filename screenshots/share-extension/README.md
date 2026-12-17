# Share → ArcForge

[Issue #645](https://github.com/stokaro/arcforge/issues/645) adds ArcForge to the macOS Share menu. The extension hands the shared files to New Archive through the Compress with ArcForge service ([decision](../../docs/decisions/share-extension.md)).

## macOS 26

The full, ad hoc signed ARM64 `ArcForge.app` from `cargo xtask package --release` ran from /Applications in a disposable Tart VM with macOS 26.6.2 (25G83), light appearance. The frames are unedited 1920 × 1080 desktop PNGs at 1×, with the native menu bar and windows. The package was built from the working tree of the commit that adds the extension, before its documentation was final.

| Scene | Observed behavior |
| --- | --- |
| [Share menu before turning it on](macos-26-arm64/01-share-menu-before-turning-on.png) | ArcForge was opened once and quit. macOS registered the extension and left it off: Finder's Share menu for `notes.txt` has no ArcForge, and Edit Extensions… is where to turn it on. |
| [ArcForge in the Share menu](macos-26-arm64/02-share-menu-arcforge.png) | Turned on, as the Sharing switch does (`pluginkit -e use`), ArcForge is listed with the app's icon. |
| [Cold start](macos-26-arm64/03-cold-start-new-archive.png) | With ArcForge not running, choosing ArcForge starts it in the background, and New Archive opens with "1 item selected". |
| [Three items](macos-26-arm64/04-three-items-new-archive.png) | With ArcForge running, two files and a folder shared together open New Archive with "3 items selected". |

The replay also asked `NSSharingService` for the services of a file URL, a text and a web link: ArcForge was offered for the file only, and for none after `pluginkit -e ignore`. The shared files kept their size and dates. Each New Archive was canceled; writing the archive is New Archive's own path, covered by its tests and captures.

To reproduce, install the package's `ArcForge.app` in /Applications of a disposable macOS session, open and quit it, and turn the extension on in System Settings → General → Login Items & Extensions → Sharing. In Finder select a file, choose File → Share… → ArcForge with ArcForge closed, then again with two files and a folder while it runs. `log show --predicate 'process == "arcforge-share"'` shows the extension's steps as counts.

## macOS 15

The package from `dacdaee7d`, which has the same extension, in a disposable Tart VM with macOS 15.7.7 (24G720), light appearance; unedited 1920 × 1080 desktop PNGs at 1×. The replay gave the same results as on macOS 26: off after the first launch, offered for a file and not for text or a web link once turned on, New Archive with "1 item selected" from a cold start and "3 items selected" with ArcForge running, and not offered after `pluginkit -e ignore`. The signed extension's only entitlement is the App Sandbox.

| Scene | Frame |
| --- | --- |
| Share menu before turning it on | [01-share-menu-before-turning-on.png](macos-15-arm64/01-share-menu-before-turning-on.png) |
| ArcForge in the Share menu | [02-share-menu-arcforge.png](macos-15-arm64/02-share-menu-arcforge.png) |
| Cold start | [03-cold-start-new-archive.png](macos-15-arm64/03-cold-start-new-archive.png) |
| Three items | [04-three-items-new-archive.png](macos-15-arm64/04-three-items-new-archive.png) |

## Other systems

Windows has File Explorer's Compress with ArcForge… command ([#56](../desktop-file-actions/README.md)) instead; a Windows Share target needs package identity, which the MSI does not give. Linux desktops have no shared Share menu for files. Neither has a capture here.
