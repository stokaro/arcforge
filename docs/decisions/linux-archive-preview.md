# Linux archive previews and folder navigation

**Decision, December 16, 2026.** Keep the application available through Open With.
Do not install a Sushi renderer, replace a KIO worker or register a new scheme.
The [running prototype](../../research/linux-preview/README.md) shows that the
shared Rust tree works in Files. A viewer that takes over a different file type
after the first ZIP is unsuitable for distribution. Dolphin already provides
folder navigation. Adding a second provider would require a reliable way to
address the exact source and each member across operations.

This concludes the [Linux feasibility study](https://github.com/stokaro/arcforge/issues/14)
and its [GNOME](https://github.com/stokaro/arcforge/issues/121),
[KDE](https://github.com/stokaro/arcforge/issues/122) and
[prototype](https://github.com/stokaro/arcforge/issues/123) investigations.
It leaves the [application roadmap](https://github.com/stokaro/arcforge/issues/1)
open. The lab files are outside desktop packages. The
[gallery](../../screenshots/linux-archive-preview/README.md) includes conflicting
handlers, failed cases, native controls and the readings behind the decision.

## Which surface does the user get?

| Outcome | Files | Dolphin |
| --- | --- | --- |
| Interactive preview | Space activates the separate Sushi service. A GTK tree can expand in that window. | A KIO thumbnail job has no tree controls. No comparable maintained preview panel was established in this study. |
| Main folder navigation | No directory provider in the inspected Files extension interfaces. A new virtual filesystem would be a separate project. | The [archive folder option](https://docs.kde.org/stable_kf6/en/dolphin/dolphin/configuring-dolphin.html) and existing archive protocols already serve ordinary paths. |
| Static image or metadata | Info, columns and property models can describe a selection. Expensive metadata would still need asynchronous cancellation. | [PreviewJob](https://api.kde.org/kio-previewjob.html) returns pictures. A thumbnail creator under `kf6/thumbcreator` could supply an image, with no row selection. |
| Launch | The user's default or Open With starts a separate application. A menu provider could add another action inside Files. | Open With already works for registered applications. A [service menu](https://develop.kde.org/docs/apps/dolphin/service-menus/) under `kio/servicemenus` could restrict an extra action to one local URL. |

No new context action is justified by these findings. The host should keep its
current default. A launcher alone would duplicate Open With and would not solve
the preview or navigation gaps.

## Package evidence

These are the package candidates and installed artifacts inspected on the test
date. Version suffixes matter because the loader differs from upstream.
The two LTS rows use amd64 package indexes and extracted Sushi resources.
Only the last row ran the GTK study and Dolphin comparison, on arm64.

| Ubuntu | Files / Sushi | Runtime boundary | Plasma desktop / Dolphin / kio-extras | KIO / Qt Core |
| --- | --- | --- | --- | --- |
| [24.04.5 LTS](https://packages.ubuntu.com/noble/gnome-sushi) | 1:46.4-0ubuntu0.2 / 46.0-1 | GTK 3.24.41-4ubuntu1.3, GJS 1.80.2-1build2 | 4:5.27.12-0ubuntu0.1 / 4:23.08.5-0ubuntu4 / 4:23.08.5-0ubuntu5 | KF5 5.115.0-0ubuntu6 / 5.15.13+dfsg-1ubuntu1 |
| [26.04.1 LTS](https://packages.ubuntu.com/resolute/gnome-sushi) | 1:50.2.2-0ubuntu0.2 / 50.0-0ubuntu0.1 | GTK 3.24.52-0ubuntu1, GJS 1.88.0-1 | 4:6.6.7-0ubuntu0.1 / 4:25.12.3-0ubuntu1 / 4:25.12.3-0ubuntu1 | KF6 6.24.0-0ubuntu1 / 6.10.2+dfsg-7 |
| [26.10](https://packages.ubuntu.com/stonking/gnome-sushi) | 1:51.0.1-0ubuntu3 / 51.0-0ubuntu1 | GTK 4.24.1+ds-1, GJS 1.90.0-1, libadwaita 1.10.0-0ubuntu2 | Plasma workspace 4:6.7.5-0ubuntu1 / 4:26.08.1-0ubuntu1 / 4:26.08.1-0ubuntu1 | KF6 6.29.0-0ubuntu2 / 6.11.2+dfsg-4ubuntu2 |

To repeat the package check, run `apt-cache policy` for the named packages
against each distribution, then `apt download gnome-sushi` in a fresh directory.
Unpack with `dpkg-deb -x` and run `gresource list` on
`org.gnome.NautilusPreviewer.src.gresource` below `usr/share`. Read the
embedded `js/config.js` and selector with `gresource extract` on 51.
On the installed system check `dpkg -L` for the header and Qt plugin locations.
Use `dpkg-query -W` to identify the builds actually exercised.

On Ubuntu 26.10 amd64 the native preview service exposed
`org.gnome.NautilusPreviewer2` and the matching CLI listed a synthetic ZIP.
The [amd64](https://github.com/stokaro/arcforge/actions/runs/49516222866/artifacts/16868302741)
and [arm64](https://github.com/stokaro/arcforge/actions/runs/49516222866/artifacts/16869975698)
CLI builds from `6f7ea9582` both showed six stored records and two inferred
folders. The full example, handler interaction and screen captures are
verified on Linux arm64 only. No UI support claim extends to the LTS hosts,
other distributions, other CPU builds, sandboxed hosts or a full GNOME Shell
session.

## Files and Sushi

The installed `libnautilus-extension-dev` 1:51.0.1-0ubuntu3 headers supply
column, info, menu and properties model providers. These are native modules
in the Files process, tied to the extension ABI. On this host
`pkg-config --variable=extensiondir libnautilus-extension-4` points to
`/usr/lib/aarch64-linux-gnu/nautilus/extensions-4`. None of the four is
a preview canvas. The [API index](https://gnome.pages.gitlab.gnome.org/nautilus/)
can describe newer interfaces than the installed headers.

Sushi runs separately. The [51 plugin guide](https://github.com/GNOME/sushi/blob/51.0/plugins/Plugins.md)
describes the GTK 4 switch. In both LTS packages the resource under
`/usr/share/sushi` contains the older `js/ui/mimeHandler.js` and
`js/ui/renderer.js` with viewers, without the API 1 module. The old user
directory is `$XDG_DATA_HOME/sushi/viewers`. Do not copy the GTK 4 renderer
there. On 51 the Ubuntu resource under `/usr/share/gnome-sushi` exports
`resource://org/gnome/NautilusPreviewer/plugin-api-1.js`.
The actual load order here was built-ins, `/usr/lib/gnome-sushi/plugins-1`,
`$XDG_DATA_HOME/gnome-sushi/plugins-1`, then `$XDG_DATA_HOME/sushi/plugins-1`.
The system directory is configured even when absent. Upstream documents
`/usr/lib/sushi/plugins-1`. The user path defaults under `~/.local/share`.
Only the last, private user path was exercised.

Files sends the URI, parent handle, close-if-already-shown flag and activation
token to `ShowFile`. Sushi chooses the renderer. The GJS module updates GTK
on its main loop, calls `markReady` for loading and uses the
[renderer lifecycle](https://github.com/GNOME/sushi/blob/51.0/src/core/renderer.js)
to stop work. The native toolbar contains a working Expand all / Collapse all
command. In a separate attempt without a toolbar the 51.0 overlay intercepted
pointer events. Compare the [51.0 wrapper](https://github.com/GNOME/sushi/blob/51.0/src/widgets/rendererWrapper.js)
and [51.1 change](https://github.com/GNOME/sushi/blob/51.1/src/widgets/rendererWrapper.js).
The study used the unmodified distribution host.

### Coexistence failure

The study answers an exact ZIP predicate and defers to explicit handlers.
In a fresh service an explicit ZIP registration won. Opening a text-only
`application/java-archive` first showed the regular card. Opening the same
file after a ZIP routed it to the study. Its second type check refused the
file before starting a reader. The original card was still displaced.

The [51.0 selector](https://github.com/GNOME/sushi/blob/51.0/src/core/rendererSelector.js)
stores previous results in the map it searches for MIME ancestors **before**
asking predicates. The [51.2 selector](https://github.com/GNOME/sushi/blob/51.2/src/core/rendererSelector.js)
retains this behavior in source. The [public API](https://github.com/GNOME/sushi/blob/51.2/src/core/pluginApi.js)
has no supported way for that renderer to hand the selection back. An explicit
ZIP mapping would also compete for subtypes. Do not patch the host, import its
private fallback or claim all ZIP-derived formats. Only the JAR sequence was
verified here. The other handler combinations remain unknown.

## Dolphin and KIO

The installed archive worker and [protocol declarations](https://github.com/KDE/kio-extras/blob/v26.08.1/archive/archive.json)
cover read-only `zip`, `tar`, `sevenz` and `ar`. In Breeze Light on
Plasma Wayland the existing `zip:` URL opened the Plans folder, with
normal Dolphin navigation and host theming. The [archive build](https://github.com/KDE/kio-extras/blob/v26.08.1/archive/CMakeLists.txt)
installs `archive.so` in the Qt plugin root under `kf6/kio`.
On the tested system that root is `/usr/lib/aarch64-linux-gnu/qt6/plugins`.
The [thumbnail build](https://github.com/KDE/kio-extras/blob/v26.08.1/thumbnail/CMakeLists.txt)
installs `thumbnail.so` there and individual creators under `kf6/thumbcreator`.
These are compiled plugins. A candidate would need the host's Qt major,
KIO and Frameworks ABI, architecture, development packages and a native
package for the matching plugin root. A KF6 module cannot serve the KF5
baseline. No worker or thumbnail creator was built or installed.

Two cases expose a real reason to open ArcForge for inspection.

* **Repeated member.** The stock worker accepted an archive with Tuesday.txt
  and Holiday.txt. A second Tuesday.txt instead of Holiday.txt caused both
  Dolphin and `kioclient ls` to refuse the directory. An ASCII source name
  gave the same result. ArcForge kept records 1 and 4. The
  [directory implementation](https://github.com/KDE/karchive/blob/v6.29.0/src/karchive.cpp#L958)
  keys children by name and [ZIP parsing](https://github.com/KDE/karchive/blob/v6.29.0/src/kzip.cpp)
  uses that interface. A display path alone cannot select each occurrence.
* **Different source.** Files differing only by a raw byte 0xff and a UTF-8
  replacement character held Original.txt and Other.txt respectively.
  Their separately encoded URLs both produced Other.txt with status 0.
  The percent-sign and accented control succeeded. All six inputs remained
  byte-identical. The [worker](https://github.com/KDE/kio-extras/blob/v26.08.1/archive/kio_archivebase.cpp)
  uses a decoded QString path. This observation concerns the tested URL
  path through Qt and KIO. It does not isolate a particular conversion step
  or cover every file manager.

The [worker contract](https://api.kde.org/kio-workerbase.html) is more than
drawing a list. A new scheme would have to keep `listDir`, `stat` and
`get` consistent in a worker process over separate jobs. The stock code can
reuse the archive when the path and seconds-resolution modification time
match. A future adapter would need an owned source for each active job,
a stable source generation and opaque member identities that survive
reselection and distinguish duplicate siblings. Reject a changed source,
an expired grant, a lossy URL and any request to read unavailable content.
On job cancellation release the descriptor and terminate pending work.
Only publish results to the requesting generation. A partial metadata
page must not appear as a complete folder.

A dedicated opt-in scheme would isolate that contract from installed handlers.
It would still need navigation, keyboard and accessibility tests in Dolphin,
a grant lifetime model and a bounded content reader. The metadata prototype
cannot implement those operations. For now a second worker is unnecessary.
Leave the stock protocols and archive preference alone. No KDE preview panel
API was selected, and a service menu would not correct the worker's URL.

## Why the experiment used one child process

The [reader](../../crates/core/examples/linux_archive_preview.rs) uses the
[existing model](../native-preview-model.md) and a single lent descriptor.
The [renderer](../../research/linux-preview/arcforge.js) never parses ZIP
records. A direct FFI call would place the decoder in the host, require
another ABI and complicate cancellation. A resident service would introduce
a cross-client cache and identity protocol without a need for sharing. D-Bus
remains the Files-to-Sushi activation path. One child per request gives the
renderer a specific process to stop and a pipe it can discard.

1. GIO checks the native file, round-trip URI and local filesystem flag.
   Unknown and remote filesystems are refused. Pass the escaped URI as one
   argument without a shell. Rust decodes `file:///` segments once to Unix
   bytes. It rejects authorities, empty or dot segments, escaped separators,
   NUL, queries, fragments and malformed escapes. The visible title is never
   used to reopen a file.
2. Require a regular nonsymlink source with a ZIP signature. Open read-only
   with no final symlink following and nonblocking flags. Match device, inode,
   length, mtime and ctime including nanoseconds against the opened file and
   the final path. Lend positional reads with a file stamp to the core.
   Nonseekable inputs, self-extracting layouts and companion discovery are
   outside this study. No archive rewriting, extraction or member execution.
3. Return one versioned JSON reply on stdout. A reader error or excess data
   stops the request. The GTK main loop receives bounded chunks asynchronously
   and checks cancellation before replacing the loading state. Stop and cleanup
   cancel I/O and the source monitor, remove the timer and terminate a live
   child. Exit releases its descriptor. An observed file replacement invalidates
   even a displayed list. This does not guarantee identity across an unobserved
   change before opening or a change missed by the filesystem monitor.

| Bound | Study value |
| --- | --- |
| Source and indexing | 64 MiB file, 2,048 records, 2 MiB central directory, 4 MiB metadata, 16 MiB core reads, 2 s operation budget |
| Model | 256 stored records, 512 nodes, depth 12, 192 KiB text, 8,388,608 work units, 1 s model budget |
| Transport | 1 MiB output buffer and receiver cap, 16 KiB reads, 4 s renderer deadline |
| Contents | Zero lent-copy and payload budgets. No network acquisition or external helper for a codec. |

These are request limits. They do not cap total GTK or process RSS. The
four-byte signature check precedes the core read budget. A separate process
isolates parsing from the GTK thread but runs as the same user. The desktop
host can already have queried metadata before calling the renderer.

The tree uses native GTK ColumnView, TreeExpander, selection and check button
controls. Rows retain parent indexes and record ordinals. Display ordinals
start at 1. Inferred folders have no invented entry number, size or date.
Original byte counts cross the pipe as decimal strings to avoid JavaScript
rounding. The full count includes hidden records and excludes inferred nodes.
A partial result names the loaded and total counts. The hidden count covers
loaded records only. A dot-prefixed component or top-level `__MACOSX`
hides its subtree under the [shared policy](../native-preview-model.md#columns-hidden-items-and-totals).
Turning visibility on retains expansion and the selected duplicate. Invalid
paths stay ungrouped. Text escapes distinguish controls from actual line
breaks. The encrypted flag and unavailable method cases exercise metadata
only. A file row is no promise that its payload can be read.

### Packaging and revisit conditions

* **Native host.** The tested tools use an isolated account, matching CPU
  and a fresh service for each loader change. Keep the module and its
  executable together, update the pair with the service stopped and remove
  only the files owned by that package. Never replace another module or set a
  default. Removal was tested. In-place upgrades, packaging and coexistence
  with every third-party viewer were not. A future KIO package would own only
  a distinct protocol plugin, refresh the service cache and retest after
  worker restart and removal.
* **Sandbox.** An application bundle's private lib and data directories are
  not on the host search paths above. The [file chooser portal](https://docs.flatpak.org/en/latest/portals.html)
  can give an application access to a selection. That does not install a
  module in Files, offer the host an executable or guarantee that a grant
  survives another job. Neither Flatpak activation nor a document-portal
  mount was verified. Do not copy a renderer into the host from a sandbox.
* **Licenses.** The study uses original code, synthetic data and the existing
  locked Rust dependencies. No host code, binaries or icon assets were vendored.
  The installed package copyright files identify Files as GPL-3.0-or-later,
  Sushi as GPL-2.0-or-later (the [API source](https://github.com/GNOME/sushi/blob/51.0/src/core/pluginApi.js)
  names its GStreamer exception), GJS as Expat or LGPL-2.0-or-later,
  GTK and libadwaita as LGPL-2.1-or-later. Dolphin's package includes GPL
  and GFDL material. The [KIO archive worker](https://github.com/KDE/kio-extras/blob/v26.08.1/archive/kio_archive.cpp)
  and KArchive ZIP sources use LGPL-2.0-or-later. The Qt Core package
  includes LGPL-3 and GPL-2 options. Redistribution still needs its own review. Recheck individual files, linkage, notices
  and the delivery license before packaging any adapter.

**No implementation ticket follows either no-go.** For GNOME, revisit only
when a supported host preserves explicit ZIP handlers and the stock JAR result
in both orders. Repeat install, upgrade, removal, cancellation, byte-name,
light/dark and accessibility checks on packaged x86_64 and ARM64 hosts.
For KDE, reopen the decision if a concrete folder workflow warrants a
distinct scheme and a trial can prove lossless source identity, duplicate
navigation and bounded reads after cancellation and replacement. Any new
implementation would be scoped per host and linked to #1. Neither the
thumbnail nor launcher surface resolves those blockers.
