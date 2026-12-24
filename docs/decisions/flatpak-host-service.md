# A host service for archive folders in Flatpak

Decision for [#902](https://github.com/stokaro/arcforge/issues/902), December 24, 2026.

**No go. ArcForge ships no host service for its Flatpak.** The Flatpak keeps
**Open as Folder** disabled with its reason. Users who want an archive as a
folder install the DEB or RPM, or run the AppImage.

A prototype shows that the service would work. It is not worth a package,
because anyone who can install it can install the ArcForge package instead.
That package does more. The dialog in which the desktop asks for a program can
pass an archive from the Flatpak to it.

## What was compared

All three were tried with a Flatpak of ArcForge on GNOME 51 and Plasma 6.7.
[The study](../../research/linux-archive-folder/flatpak.md#prototype-of-a-host-service)
has the design, the results and the scripts.

| | Companion package with a service | Host only mounts, sandbox serves the files | ArcForge package next to the Flatpak |
| --- | --- | --- | --- |
| Folder in Files and Dolphin | yes | not tried, a host program read a test file | yes |
| New permission of the Flatpak | one bus name | one bus name | none |
| Folder stays after the application quits | yes | no | yes |
| Archive reader outside the sandbox | yes | no | yes |
| Download, installed size (DEB, arm64) | 9.7 MB, 29 MB | not packaged | 31.7 MB, 105 MB |
| Packages it adds to a desktop | 1 | not packaged | 1 |
| Needs an administrator | yes | yes | yes, the AppImage does not |
| What ArcForge would have to build | service, client, dialogs, package | the same, and FUSE in the application | nothing, or one command that passes the archive on |

## Why not

**The same effort for the user, for less.** Both packages install and go away
in a few seconds. Neither pulls in another package on a desktop that runs
Flatpak ([measurements](../../research/linux-archive-folder/flatpak.md#cost)).
On an image-based system such as Fedora Silverblue, a layered package
[takes effect after a restart](https://github.com/coreos/rpm-ostree/blob/main/docs/administrator-handbook.md)
in both cases. The AppImage needs neither the restart nor an administrator.

**The desktop already has the narrow request.** The Flatpak can call
[`OpenURI.OpenFile`](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.OpenURI.html)
without any permission. The desktop shows the installed programs, and the user
picks one. On both desktops the ArcForge package then opened the original
file, with **Open as Folder** in its menu. The portal does the work that a
service would repeat: it knows the caller, asks the user and finds the file.
In the test a small client made the call. ArcForge has no command yet that
passes on the open archive. For a published Flatpak, that command is the
smaller addition.

![GNOME asks which program opens Field Notes.zip, and lists the installed ArcForge](../../screenshots/linux-archive-folder/36-portal-handoff-gnome.png)

**Two parts that update separately.** The Flatpak and the companion would come
from different sources at different times. The service compares the listing
revision of the application with its own. A change in how ArcForge computes
the revision would stop the command until both are updated.

**No public way to ask the user.** The question has to come from the host. A
sandboxed program that can mount without one could fill the file manager with
folders the user never asked for. The desktops' own dialog belongs to
`org.freedesktop.impl.portal.Access`, a private interface between the portal
and its backends. On GNOME it appears only for the window in front, and it
stays on the screen after the request was canceled. A product would need its
own dialog for each desktop.

**Little gain in safety.** The archive reader would run outside the sandbox
again, on a file that the sandboxed program picked.

## What a service would look like

This is the smallest interface that passed the tests, for whoever takes it up
again. The bus name must be outside the namespace of the application ID, or
the application could own it.

- `Hello() → (protocol, unavailable)`. An empty text means that a folder can
  be opened. The application waits at most 5 seconds and asks again when the
  owner of the name changes.
- `Open(token, archive, revision) → omitted`. `archive` is a read-only
  descriptor of a file from the document portal. There is no path, command,
  password, format or mount option.
- `Close(token)` cancels a request or closes the folder. A token belongs to
  the application ID.

The study lists the [checks](../../research/linux-archive-folder/flatpak.md#checks)
of the caller and the file, and who
[owns a folder and when it ends](../../research/linux-archive-folder/flatpak.md#ownership-and-lifetime).

## When to decide again

1. xdg-desktop-portal gets a portal that mounts a FUSE file system for a
   sandboxed program. [The request](https://github.com/flatpak/xdg-desktop-portal/issues/695)
   is open since January 2022 without a reply. ArcForge could then serve the
   folder from inside the sandbox, with no package on the host.
   [broker.py](../../research/linux-archive-folder/flatpak-host/broker.py)
   shows the mechanism with one file.
2. ArcForge publishes a Flatpak, and its users ask for the folder although the
   DEB, the RPM and the AppImage are available to them.
