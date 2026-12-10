# Installing ArcForge on macOS

ArcForge runs on macOS 11 Big Sur and later, on Apple silicon and Intel
Macs. Each architecture has its own disk image:
`arcforge-{version}-aarch64-apple-darwin-unsigned.dmg` for Apple silicon and
`arcforge-{version}-x86_64-apple-darwin-unsigned.dmg` for Intel. The
development images come from CI (the `arcforge-{target}` artifacts); the
signed and notarized image is not available yet
([#61](https://github.com/stokaro/arcforge/issues/61)).

## Install

1. Open the disk image. Finder shows ArcForge beside the Applications folder.
2. Drag ArcForge onto Applications.
3. Eject the image (the eject button beside "ArcForge Unsigned" in the
   Finder sidebar).

The development image is not signed or notarized, so the first time you
open ArcForge macOS refuses it with "“ArcForge” Not Opened: Apple could not
verify “ArcForge” is free of malware that may harm your Mac or compromise
your privacy." Choose Done, not Move to Trash, which is the default button.
Then open System Settings → Privacy & Security, find "“ArcForge” was
blocked" and choose Open Anyway. macOS asks once more; after that ArcForge
opens normally. On macOS 14 and earlier, Control-click
ArcForge in Applications, choose Open, then Open in the alert. A notarized
release will not ask.

ArcForge then appears in Finder's Open With menu for the archive formats it
reads. It does not replace the app a format opens with by default, such as
Archive Utility for ZIP; to make ArcForge the default for a format, select a
file, choose File → Get Info, pick ArcForge under Open with and choose
Change All. A format no app on the Mac opened before, such as RAR on a new
Mac, opens in ArcForge on double-click.

The Quick Look extension comes with the app: select an archive and press
Space. On macOS 15 and later, System Settings → General → Login Items &
Extensions → Quick Look turns it on or off; earlier releases list it under
Extensions.

## Use the command-line tool

The CLI is inside the app and needs nothing else installed. Make a link to
it in a folder on your `PATH`:

```sh
mkdir -p ~/.local/bin
ln -s /Applications/ArcForge.app/Contents/MacOS/arcforge-cli ~/.local/bin/arcforge-cli
arcforge-cli --version
```

Add `~/.local/bin` to `PATH` in `~/.zshrc` if it is not there
(`export PATH="$HOME/.local/bin:$PATH"`). To make the tool available to
every account instead, link it into `/usr/local/bin` with `sudo`. The link
keeps working after an upgrade. Remove it with `rm ~/.local/bin/arcforge-cli`.

## Upgrade

Open the newer disk image and drag ArcForge onto Applications again; choose
Replace. Your settings stay. Quit ArcForge first if it is running.

A development build is signed ad hoc, so each build is a different app to
the keychain: after an upgrade, macOS asks once before ArcForge can read an
archive password it saved. Choose Always Allow. Signed releases will not
ask.

## Uninstall

Quit ArcForge and move it from Applications to the Trash. macOS then stops
offering it in Open With, gives each format back the default it had before
ArcForge was installed, and removes its Quick Look extension, already while
the app is in the Trash. Archives you opened or created are not touched.

ArcForge and macOS keep a few files in your Library, which stay until you
remove them:

| What | Where |
| --- | --- |
| Settings, once you change one | `~/Library/Application Support/ArcForge` |
| Preferences macOS keeps for the app, such as window sizes | `~/Library/Preferences/com.stokaro.arcforge.plist` |
| The Quick Look extension's sandbox folders | `~/Library/Containers/com.stokaro.arcforge.quicklook` and `~/Library/Application Scripts/com.stokaro.arcforge.quicklook` |
| Saved archive passwords | Keychain Access, items named `org.stokaro.arcforge.archive-password` |
| A CLI link you made | `~/.local/bin/arcforge-cli` or `/usr/local/bin/arcforge-cli` |

To remove everything:

```sh
rm -rf ~/Library/"Application Support"/ArcForge \
  ~/Library/Containers/com.stokaro.arcforge.quicklook \
  ~/Library/"Application Scripts"/com.stokaro.arcforge.quicklook
defaults delete com.stokaro.arcforge
rm -f ~/.local/bin/arcforge-cli
```

and delete the password items in Keychain Access. macOS may refuse to
delete the extension's folders while Quick Look still uses them; log out
and in, then remove them.
