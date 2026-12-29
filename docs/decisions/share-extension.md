# Decision: a Share extension that hands files to New Archive

Status: implemented for #645, 17 December 2026.

## Problem

Share → ArcForge, in Finder or another app, should put the shared files into a
new archive without opening ArcForge first, the way BetterZip 6 offers a
Sharing extension. The user picks the format and folder in a native sheet, the
archive is written with progress and Stop, and the shared files stay as they
were.

## Options

- **Write the archive in the extension.** A Share extension runs in its own
  sandboxed process, which macOS may end once the request is done, and which
  can write only where the user chose a folder. It would need its own format,
  folder and password sheets, a second writer beside the application's, and a
  way to keep running for a large archive. Nothing would be shared with the
  application's New Archive.
- **Open the files in ArcForge.** The extension could ask Launch Services to
  open ArcForge with the files, but an open means "open this archive", and a
  shared photo is not one.
- **Call ArcForge's Compress service.** ArcForge already declares **Compress
  with ArcForge** in `NSServices` for Finder's Services menu (#635). It opens
  New Archive with the files the service's pasteboard holds. An extension
  calls a service with `NSPerformService`; AppKit runs it for a sandboxed
  caller through its own service runner and gives ArcForge access to the
  files with the pasteboard.

## Decision

The extension calls the Compress service
([crate README](../../crates/share-macos/README.md)).

- **One path.** The review, the format, the folder, the progress and Stop are
  those of New Archive. The extension only reads file URLs, and draws
  nothing; it ends the request as soon as ArcForge has the files.
- **Files only.** Its activation rule offers it for items with a file URL. A
  web link or text alone does not show it. More than 10,000 items, or none
  that is a local file, end the share with a message.
- **Sandboxed, nothing more.** Its one entitlement is the App Sandbox. It
  needs no file access of its own: the Share menu passes it the files, and the
  service passes them on.
- **A cold start.** On macOS 26.6, when ArcForge was not running,
  `NSPerformService` from the extension started it, but the request did not
  reach it: New Archive did not open. Finder's own Services menu started it
  and delivered the files. The extension therefore starts ArcForge itself,
  in the background, and calls the service once ArcForge has finished
  launching. Started in front, ArcForge took the focus from Finder, which
  ended the extension before the call. An ArcForge that the user has just
  opened and that is still launching is waited for the same way.
  `NSPerformService` can return before ArcForge reads the pasteboard.
  On macOS 27.3 this also happened with a document already open. Releasing
  the pasteboard at that point lost all four test file URLs. Leave an
  accepted pasteboard to the pasteboard server. It holds only file URLs.
  Release it immediately on failure. If the start fails, the extension
  stops waiting. The sandbox lets the extension start its own app
  without an exception.
- **Bring the draft forward.** On macOS 27.3 the running app received the
  four URLs but the draft could remain behind Finder after sharing.
  An activation request just after the service call could succeed and
  still leave Finder in front. Request activation in the Share completion
  handler, even if ArcForge appeared active during the transition.
  Require the same single running ArcForge at delivery and completion.
  Skip expired calls. Never repeat the service to regain focus.
- **Editions.** The free and paid direct downloads have it. The App Store
  editions leave it out until their signing is checked with the extension
  (#640).
- **Windows.** File Explorer's Compress with ArcForge… command (#56) covers
  the same need. A Share target on Windows needs package identity, which the
  MSI does not give; it belongs with a Store package.

## How macOS shows it

macOS registers the extension when ArcForge is first opened and leaves it
off, as BetterZip's is. The user turns it on or off in System Settings or
with Edit Extensions… in the Share menu; ArcForge does not turn it on
itself.

## Evidence

On macOS 26.6.2 (arm64, a Tart VM), with the packaged, ad hoc signed bundle
in /Applications, opened once: `pluginkit` listed `com.stokaro.arcforge.share`
off, and the Share menu had no ArcForge. Turned on with `pluginkit -e use`,
as the Sharing switch does, `NSSharingService.sharingServicesForItems` listed
ArcForge for a file URL and not for text or a web link. Finder → File →
Share… → ArcForge opened New Archive with "1 item selected" when ArcForge was
not running, and with "3 items selected" for two files and a folder when it
was. ArcForge's log shows it read the file URLs from the service's pasteboard
and consumed the sandbox extension that came with them. The shared files
were unchanged. The same replay on macOS 15.7.7 gave the same results. The
[screenshots](../../screenshots/share-extension/README.md) and the pull
request record both runs.

On macOS 27.3 (Apple silicon) an accepted service could read the
pasteboard late even with an open document. A request to activate the
app at that point could leave the draft behind Finder. The [four-file
replay](../../screenshots/macos-workspace/README.md#i17-and-i19-on-apple-silicon)
on the unmodified Full package from `3ad5e6a8d` passed twice in fresh
guests, each with a document open and then with ArcForge closed.
Each run required one foreground draft and compared all inputs after
Cancel. The package used an ad hoc signature.
