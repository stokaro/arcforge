# ArcForge Share extension

`arcforge-share-macos` adds ArcForge to the Share menu on macOS (#645). Select
files or folders in Finder, or share a file from another app, choose
**Share → ArcForge**, and ArcForge opens New Archive with them. The user picks
the name, format and folder in ArcForge's review, and ArcForge writes the
archive with progress and Stop. The shared files are only read.

Why it works this way is in the
[decision record](../../docs/decisions/share-extension.md).

## How it reaches ArcForge

The extension draws nothing. macOS starts it with the shared items; it reads
the file URL of each, and hands the files to ArcForge's **Compress with
ArcForge** service, the one Finder's Services menu calls. That service opens
New Archive with the files, the same path as Finder's menu, and the archive is
written by the core's creation path. A shared web link or text has no file, so
the extension is offered only for items with a file URL. More than 10,000
items, or none that is a file on this Mac, end the share with a message.

If ArcForge is not running, the extension starts it in the background and
waits until it has finished launching before it calls the service; a
service call that has to start ArcForge itself starts it without the files.
Even an already running ArcForge can read the file URLs after the service
call returns. The extension releases the private pasteboard on failure
and leaves accepted requests to the pasteboard server.

The extension is sandboxed, as macOS requires: its only entitlement is the App
Sandbox ([`ArcForgeShare.entitlements`](ArcForgeShare.entitlements)). It
receives the shared files from the Share menu, and macOS passes ArcForge the
same access with the service's pasteboard. It writes nothing and reads no file
contents.

## Turn it on and off

macOS registers the extension the first time ArcForge is opened, and leaves
it off, as it does for other apps' sharing extensions. Turn it on under
**System Settings → General → Login Items & Extensions → Sharing** (on macOS
13 and 14, **Privacy & Security → Extensions → Sharing**; on macOS 11 and 12,
**System Preferences → Extensions → Share Menu**), or with **Edit
Extensions…** at the bottom of a Share menu. Turn it off the same way.

Check it from Terminal:

```sh
pluginkit -m -v -p com.apple.share-services | grep arcforge  # registered; + is on
pluginkit -e use -i com.stokaro.arcforge.share               # turn it on
pluginkit -e ignore -i com.stokaro.arcforge.share            # turn it off
log show --last 5m --predicate 'process == "arcforge-share"' | grep 'ArcForge Share'
```

The log lines carry counts, never names or paths.

## Editions

The free and paid direct downloads have it, at
`ArcForge.app/Contents/PlugIns/ArcForgeShare.appex`. The App Store editions do
not yet: the extension there needs that edition's signing to be checked first
([#640](https://github.com/stokaro/arcforge/issues/640)).

On Windows, File Explorer's **Compress with ArcForge…** command (#56) does the
same job. A Windows Share target needs an app with package identity, which the
MSI does not give; it would come with a Store package.

## License

This crate is under the [PolyForm Strict License 1.0.0](LICENSE), as the other
code only the macOS application uses. See the
[license decision](../../docs/decisions/licensing.md).
