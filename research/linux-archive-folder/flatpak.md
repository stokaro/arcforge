# Archive folders in Flatpak

**Decision accepted on December 21, 2026.** ArcForge will keep the Flatpak
sandbox intact. Opening an archive in a host file manager is optional. The
first Flatpak release can ship without it. ArcForge does not currently
distribute a Flatpak.

## What users see

ArcForge checks its running environment when the desktop installs its
folder actions. The native Linux packages can use the local `afc` helper.
The current Flatpak integration has no channel for mounting on the host.
The File menu displays **Open as Folder (no mount access in Flatpak)** as
a disabled item and omits the list of mounted archives.
[Compare the menus](../../screenshots/linux-archive-folder/README.md#file-menu-with-and-without-the-mount-helper).

A file manager request explains the limitation even if the open archive
has pending edits. ArcForge keeps the document and its edits. Users can
browse, edit supported formats and extract files as usual. Anyone who needs
a read-only mount can use the [AppImage, DEB or RPM](../../docs/automation.md#read-an-archive-as-a-folder-on-linux)
on a host with FUSE 3.

The [runtime check](../../crates/platform-fs/src/archive_folders.rs) uses
[`/.flatpak-info` and `FLATPAK_ID`](https://docs.flatpak.org/en/latest/flatpak-command-reference.html).
These identify the package environment. They grant no privileges.
Visibility of `/dev/fuse` alone would not demonstrate that a folder can
be published in the user's file manager. The desktop registers folder
actions separately from archive operations. The
[CLI](../../apps/arcforge-cli/src/mount.rs) rejects mount, list and
unmount requests before looking up the archive or any mount.

## Confined test installation

A [temporary package](https://github.com/stokaro/arcforge/actions/runs/50774059873/job/156683605914) opened
a ZIP in the desktop app and displayed the
[disabled command](../../screenshots/linux-archive-folder/README.md#confined-build).
The installed CLI listed the archive, renamed a folder in a new ZIP and
extracted all four files with the expected paths and bytes. The source
remained identical. Both a mount with `FLATPAK_ID` and a list request
with only `/.flatpak-info` returned exit code 4 and explained the
alternatives. The package had no `/dev/fuse` and no extra host file,
device, network or bus permissions.

The [replay](https://github.com/stokaro/arcforge/blob/e511f4b212dab0f5a57576f2ada92b64353353e6/scripts/check_flatpak_trial.sh)
used the app ID `com.stokaro.ArcForge` to match the prefix of the
desktop's per-profile D-Bus name. A [trial with an unrelated ID](https://github.com/stokaro/arcforge/actions/runs/50762072172/job/156643675733)
passed the CLI checks but failed to deliver the desktop open request.
Keep the name within the package's namespace. The test only uses X11
on a disposable display and files in the package's own data directory.
It does not cover the document portal, Wayland or a published package.

## Why this boundary matters

The [current desktop portals](https://flatpak.github.io/xdg-desktop-portal/docs/) let the user
[select a file](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.FileChooser.html), make authorized files
[available to an application](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Documents.html) and
[transfer files](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.FileTransfer.html) during a drop or paste.
They provide no operation for publishing a new archive filesystem on the
host. Granting access to all devices and allowing general host commands
would widen the permissions of every ArcForge session.
[Flatpak's sandbox guidance](https://docs.flatpak.org/en/latest/sandbox-permissions.html#d-bus-access) and the
[Flathub linter](https://docs.flathub.org/docs/for-app-authors/linter#finish-args-flatpak-spawn-access) explain these permissions.

## Future task — prototype an optional host service

**Open, outside the current release.** Test the following proposal on
GNOME and KDE before deciding whether to implement it in a shipped package.
No host service or new sandbox permission ships with this decision.

1. Offer a small, user-installed DEB or RPM companion that depends on
   FUSE 3 and runs as the ordinary user. Try [session bus activation](https://dbus.freedesktop.org/doc/dbus-specification.html#message-bus-starting-services)
   with a single exact `--talk-name` outside the Flatpak app's own
   namespace. Keep unrestricted device, bus, filesystem and command
   permissions out of the app.
2. On a worker, look for a running or [activatable service](https://dbus.freedesktop.org/doc/dbus-specification.html#bus-messages-list-activatable-names).
   Require a bounded handshake with a compatible protocol and live mount
   capability. Invalidate the result when the service owner changes. On
   timeout or a missing capability, keep the command disabled.
3. Require explicit user intent for each mount. Explain host visibility,
   temporary storage and how long the folder lasts. Bind a request to the
   unique sender and user. Verify the app identity through a trusted
   mechanism that handles the Flatpak bus proxy. [D-Bus credentials](https://dbus.freedesktop.org/doc/dbus-specification.html#bus-messages-get-connection-credentials)
   can omit fields and supply no standardized Flatpak ID.
   [The portal implementation](https://github.com/flatpak/xdg-desktop-portal/blob/383383e02538af1487e14b9e2acda7a3684bc410/shared/xdp-app-info-flatpak.c#L865-L903) illustrates the identity
   problem. Decline requests whose identity cannot be established.
4. Start with one read-only, seekable regular-file descriptor and bounded
   revision and format fields. Exclude credentials, client paths, commands
   and mount options. Let the host choose a private location and return
   an opaque handle scoped to the caller. Use
   [`FileManager1.ShowFolders`](https://www.freedesktop.org/wiki/Specifications/file-manager-interface/) with a URI generated by the
   host. [`OpenDirectory`](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.OpenURI.html) would reveal the containing
   directory instead of showing the archive contents.
5. Cancel pending work on disconnect. Keep a completed mount alive
   after a successful handoff and GUI exit. Preserve read-only access,
   cancellation, storage bounds, busy refusal and idle cleanup.

### Acceptance criteria

- [ ] A real Flatpak on GNOME and KDE keeps the same browse, edit and
      extract behavior with the service missing, incompatible or stopped.
      Verify the actual installed permissions.
- [ ] Denied consent, an ambiguous sender, an unexpected descriptor, a
      stale handle or a service restart leaves no usable mount or copy.
      One client cannot manage another client's handles.
- [ ] The chosen revision is still checked after the UI exits. Exercise
      source edits, truncation, replacement, revoked portal access and a
      portal restart. Fail closed if trusted identity cannot be established.
- [ ] Both file managers show the contents. Verify the same cache, busy
      and idle behavior as [native Linux mounts](README.md), unchanged
      source bytes and cleanup after cancellation or exit.

**First feasibility test.** An [open descriptor](https://man7.org/linux/man-pages/man2/open.2.html) continues
to reference the old file after a path replacement. Check whether a
portal-selected file can retain trusted name and revision checks for
the lifetime of a host mount. If that cannot be demonstrated without
wider access, keep the command disabled. Never reopen a host path
supplied by the client.
