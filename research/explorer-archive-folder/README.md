# Opening an archive as a folder in Windows Explorer

Research for [#880](https://github.com/stokaro/arcforge/issues/880). The
macOS counterpart is [#879](https://github.com/stokaro/arcforge/issues/879).
All links were checked on 2026-12-19. The prototype lives on the branch
[`probe/explorer-archive-folder`](https://github.com/stokaro/arcforge/tree/probe/explorer-archive-folder),
which is not merged; this report cites it at commit `d32b2b512`. The
measured results are in [`results/`](results/).

## Summary

Build **Open as Folder** on the **Cloud Files API**: ArcForge serves the
archive read-only from its own process into a folder of placeholder files,
and Explorer, file dialogs and every other program see ordinary files that
fill when they are opened. Do not take over the archive types Windows
already opens as folders, and do not ship a shell namespace extension or a
file system driver now.

The Cloud Files API is the only candidate that needs nothing installed,
worked for a standard account without elevation, keeps ArcForge's code out
of Explorer, and shows
Explorer's own progress and cancel for slow reads. On GitHub's Windows
Server 2025 (x64) and Windows 11 (Arm64) runners the probe served ZIP, TAR,
TAR.GZ, solid 7z and solid RAR archives; a read cost what ArcForge's decoder
costs plus 30 to 200 ms (0.44 to 0.49 s for the last 4 MiB file of a 64 MiB
solid 7z). Its price is that every listed entry becomes an NTFS file: a
folder of 100,000 files took 11 to 37 s to list the first time (Explorer: 17
to 23 s), used about 130 MiB of the volume and 25 to 46 s to remove.
Ordinary folders of a few hundred entries cost milliseconds.

ProjFS was faster in every measurement (100,000 entries in 0.1 to 0.24 s,
Explorer in 1.3 to 1.8 s, nothing written to disk) but needs an administrator to
enable an optional Windows component, which ArcForge's per-user MSI cannot
do, and gives no progress for slow reads. A namespace extension is the only
way to make the archive file itself a folder, as Windows does for ZIP, but
it runs inside Explorer and every file dialog, needs x86, x64 and Arm64X
builds of a COM DLL and an undocumented file-type binding. WinFsp and Dokany
need a kernel driver installed by an administrator; WinFsp's license would
also cost USD 3,000 to 24,000 per three years for the PolyForm build.

## The candidates

| | Where the folder appears | Runs in | Install needs | Standard user | License for ArcForge |
| --- | --- | --- | --- | --- | --- |
| Shell namespace extension (NSE) | The archive file itself, in place, like a ZIP today | Every process that shows the shell namespace: Explorer and the file dialogs of all programs | COM registration (HKCU or HKLM); x64, x86 and Arm64X builds of the DLL | Yes, per-user registration; elevated programs ignore it | Own code |
| Cloud Files API (cfapi) | A real NTFS folder (a sync root) that holds placeholders | ArcForge's own process; the in-box `cldflt.sys` filter | Nothing; the filter ships with Windows 10 1709 and later | Yes: a new standard account registered, served and removed a root | Own code |
| Projected File System (ProjFS) | A real NTFS folder that holds placeholders | ArcForge's own process; the `prjflt.sys` filter | The optional component `Client-ProjFS`, which needs an administrator to enable | Yes, once an administrator has enabled the component | Own code |
| WinFsp | A drive letter, or a new folder as a mount point | ArcForge's process; a third-party kernel driver | The WinFsp MSI with a driver, as an administrator | Mounting yes, installing no | GPLv3 with a FLOSS exception that a PolyForm build cannot use; commercial license USD 3,000 to 24,000 per 3 years |
| Dokany | A drive letter, or an empty NTFS folder | ArcForge's process; a third-party kernel driver | The Dokan MSI with a driver, as an administrator; a reboot after uninstall | Mounting yes, installing no | LGPL for the driver and the library |
| Windows itself | The archive in place (`CompressedFolder` for ZIP, `ArchiveFolder` for libarchive formats) | Explorer and file dialogs, in process | Nothing | Yes | Not ArcForge's |

A namespace extension was studied but not prototyped; WinFsp and Dokany
were studied from their documentation only. The Cloud Files API and ProjFS
were prototyped and measured.

## What Windows does itself

### ZIP: Compressed Folders

Explorer's ZIP folder is a shell namespace extension in `zipfldr.dll`, the
class `{E88DCCE0-B7B3-11d1-A9F0-00AA0060FA31}`. The file type is bound to it
through `HKCR\SystemFileAssociations\.zip\CLSID`, not only through the `.zip`
ProgID, so the folder view stays when another program owns `.zip`
([zabkat](https://www.zabkat.com/blog/disable-zipfolder-exploring.htm),
[winshl-kb](https://winshl-kb.readthedocs.io/en/latest/sources/shell-folders/e88dcce0-b7b3-11d1-a9f0-00aa0060fa31.html)).
The probe dumped the registration on both runners: `.zip` has the ProgID `CompressedFolder`, and
`SystemFileAssociations\.zip\CLSID` names `{E88DCCE0-B7B3-11d1-A9F0-00AA0060FA31}`
([`file-types.json`](results/x64/file-types.json)).

Raymond Chen wrote that the code was licensed from a third party and "has not
been actively developed" since Windows XP. It does not read AES-encrypted
entries; Unicode names came with Windows 7
([2018](https://devblogs.microsoft.com/oldnewthing/20180515-00/?p=98755)).
Legacy ZipCrypto passwords work and are cached per path until sign-out
([2025](https://devblogs.microsoft.com/oldnewthing/20250902-00/?p=111544)).
Entries with a leading slash or a drive letter are refused
([2012](https://devblogs.microsoft.com/oldnewthing/20121010-00/?p=6363)), and
the refusal covers the whole archive: Explorer did not open the probe's
`names.zip` at all and reported that the folder "is invalid"
([screenshot](results/x64/builtin-names-root.png)).
A double-click on a file inside the folder extracts it to a new folder
under `%TEMP%` and opens that copy; a program or script gets the whole
archive extracted
([DEVCORE, 2025](https://devco.re/blog/2025/02/12/from-convenience-to-contagion-the-half-day-threat-and-libarchive-vulnerabilities-lurking-in-windows-11-en/)).
Microsoft documents no rule for when those copies are removed.

Explorer shows only the type's generic icon for files inside a ZIP folder,
because a per-item icon handler would need the file extracted first
([Chen, 2012](https://devblogs.microsoft.com/oldnewthing/20120718-00/?p=7103)).

### Other formats: ArchiveFolder and libarchive

Windows 11 reads more formats through a fork of libarchive (`archiveint.dll`).
The feature was announced at Build 2023, appeared in Dev build 23493 with
`.tar`, `.tar.gz`, `.tar.bz2`, `.tar.zst`, `.tar.xz`, `.tgz`, `.tbz2`,
`.tzst`, `.txz`, `.rar` and `.7z`, and reached 22H2 and 23H2 with the October
2023 update
([build 23493](https://blogs.windows.com/windows-insider/2023/06/29/announcing-windows-11-insider-preview-build-23493/)).
The April 2026 update added uu, cpio, xar and nupkg
([KB5083631 preview](https://blogs.windows.com/windows-insider/2026/04/17/releasing-windows-11-builds-26100-8313-and-26200-8313-to-the-release-preview-channel/)).
Windows 11 24H2 can also create 7z and TAR archives
([build 25992](https://blogs.windows.com/windows-insider/2023/11/08/announcing-windows-11-insider-preview-build-25992-canary-channel/),
[build 22635.3640](https://blogs.windows.com/windows-insider/2024/05/17/announcing-windows-11-insider-preview-build-22635-3640-beta-channel/)).
Explorer opens these formats as folders through the class `ArchiveFolder`,
which is separate from the ZIP code
([DEVCORE](https://devco.re/blog/2025/02/12/from-convenience-to-contagion-the-half-day-threat-and-libarchive-vulnerabilities-lurking-in-windows-11-en/)).
On both runners `.7z`, `.rar`, `.tar`, `.tgz`, `.gz`, `.bz2`, `.xz` and
`.zst` have the ProgID `ArchiveFolder`, and
`SystemFileAssociations\.ext\CLSID` names `{0C1FD748-B888-443D-9EC3-AD7E22D48808}`.
`.cab` still uses the old Cabinet folder `{0CD7A5C0-9F37-11CE-AE65-08002B2E1262}`,
and `.iso` mounts as a drive (`Windows.IsoFile`).
ArcForge's own installer work found the same class on Windows 11 and
Windows Server 2025 ([installer decision](../../docs/decisions/windows-installer.md)).
Windows 10 has `tar.exe` (bsdtar) since build 17063 but no archive folders
in Explorer.

What it does not do:

- Encrypted archives: "it does not support operations on encrypted archive
  files" ([Microsoft support](https://support.microsoft.com/en-us/windows/zip-and-unzip-files-8d28fa72-f2f9-712f-67df-f80cf89fd4e5)).
- Solid archives are slow. Microsoft listed "Copying files out of large
  archives or using Extract All might be slower than expected for solid .7Z
  or .rar archives" as a known issue, and improved it in June 2025
  ([26100.4482](https://blogs.windows.com/windows-insider/2025/06/19/releasing-windows-11-build-26100-4482-to-the-release-preview-channel/)).
  With the probe's 64 MiB fixtures it is no longer slow: copying the last
  4 MiB file out of the solid 7z took 0.39 to 0.41 s, about what ArcForge's
  own decoder needs ([measurements](#measurements)).
- Solid RAR 4: libarchive cannot open it; ArcForge's core already warns about
  this when it writes one (`SOLID_RAR4_WARNING`).
- Volumes (`.7z.001`, `.part1.rar`): not recognized (secondary reports).
- There is no policy to turn the archive folders off
  ([Q&A, not staff](https://learn.microsoft.com/en-us/answers/questions/5929544/)).

Windows enables every libarchive reader and filter, so the parser surface
is wider than the list of extensions (DEVCORE). The NVD lists a steady run
of fixes: CVE-2023-36396, CVE-2024-20696, CVE-2024-20697, CVE-2024-26185,
CVE-2024-26256, CVE-2024-38165 and CVE-2024-43495, and in 2026
CVE-2026-69445, CVE-2026-69496, CVE-2026-70019, CVE-2026-69639,
CVE-2026-69968, CVE-2026-69973, CVE-2026-69985, CVE-2026-70062 and
CVE-2026-122583. Several are path traversal or link following on the
double-click path.

### Should ArcForge take these types over?

No. Windows' folders cover the common case, browsing a ZIP or a TAR.GZ, at
no cost, and the [installer decision](../../docs/decisions/windows-installer.md)
already keeps ArcForge out of the defaults: it never writes `UserChoice`
or an extension's default, and Windows 10 and later do not allow a program
to set a default without the user
([default apps](https://learn.microsoft.com/en-us/windows/apps/develop/windows-integration/default-apps-platform)).
Taking over `SystemFileAssociations\.ext\CLSID` would replace Microsoft's
folder for every user of the machine, which is the same overreach in
another key. ArcForge should add its own command, **Open as Folder**, next
to Windows' folder, and be better where Windows is weak: encrypted entries,
solid 7z and RAR, solid RAR 4, the formats libarchive lacks, and safe
names.

## Current tools

| Tool | How it shows an archive | Notes |
| --- | --- | --- |
| 7-Zip 26.06 | Own file manager, context menu | Drag-out extracts to `%TEMP%` first, because only Explorer knows the drop target ([FAQ](https://www.7-zip.org/faq.html)). 64-bit builds also ship a 32-bit shell extension DLL ([history](https://www.7-zip.org/history.txt)). |
| WinRAR 7.30 | Own window, context menu | Files opened in other programs go to `%TEMP%` and are removed on a later run if at least an hour old ([FAQ](https://www.win-rar.com/leave-artifacts-temp-folder.html)). 6.23 fixed starting the wrong file after a double-click in a crafted archive ([changes](https://www.rarlab.com/rarnew.htm)). |
| Bandizip 8.02 | Own window, context menu with an archive preview | The preview menu is owner-drawn; Bandisoft documents dark mode and high-DPI faults with "no perfect solution" ([help](https://en.bandisoft.com/bandizip/help/context-menu-problem/)). |
| PeaZip 11.5.0 | Own file manager | Optional "fast drag and drop" avoids a temporary copy and leftover unencrypted data in `%TEMP%` ([help](https://peazip.github.io/how-to-extract-selected-files-from-archive.html)). |
| NanaZip 7.0 | MSIX-packaged 7-Zip derivative; context menu | Packaged apps cannot register an NSE ([Microsoft](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/integrate-packaged-app-with-file-explorer)). |
| WinZip | Own window, context menu | No folder view or mount found. |
| Total Commander 11.58, Directory Opus 13.25 | Archives as folders inside their own file managers | Plugins (WCX) are 32/64-bit DLLs in process ([WCX SDK](https://ghisler.github.io/WCX-SDK/overview.htm)). |
| TC4Shell | A namespace extension: archives and disk images as folders in Explorer | Lists Windows XP to 10; no current Windows 11 statement. |
| Pismo File Mount (build 26X, 2026-12-03) | Kernel driver; mounts ZIP, ISO and CISO in place, ZIP read-only | Every program sees real files. Runtime redistribution needs a per-application license ([Pismo](https://pismotec.com/pfm/)). |
| Simple Zip Drive 3.1.6 | Dokan or WinFsp; ZIP, 7z, RAR, TAR as a drive or folder, read-only | Files of 512 MB and more are cached on disk ([README](https://github.com/drpetersonfernandes/SimpleZipDrive)). |
| WinAVFS | Dokany and 7z.dll, read-only volume | Extracts a file only when it is read; no releases ([README](https://github.com/DeepAQ/WinAVFS)). |
| cram | ProjFS; ZIP and ISO lazily, 7z, TAR and RAR decoded fully into RAM (up to 2 GiB) | A mount does not survive a restart; files list at their sizes and fail to open until re-mounted ([README](https://github.com/lukr54/cram)). Closest prior art. |
| ZipMagic (1997) | A system-wide driver that made every ZIP a folder | Zipping system or program folders broke Windows and programs ([review](https://www.kaisernet.org/library/1997/0701/winla113.htm)). |

No current archiver was found that uses the Cloud Files API. What works:
in-place folders through a namespace extension (Windows, TC4Shell), and
read-only mounts that extract on demand (Pismo, Simple Zip Drive, WinAVFS,
cram). What to avoid: temporary copies with no clear cleanup (Windows,
WinRAR, 7-Zip drag-out), owner-drawn shell menus (Bandizip), writing
`UserChoice`, kernel drivers ArcForge would have to ship and keep safe, a
transparent system-wide layer (ZipMagic), weak path checks on the
double-click path (CVE-2024-26185, CVE-2024-38165), and managed code in
process.

## The candidates in detail

The numbers quoted here are from the [measurements](#measurements).

### Shell namespace extension

An NSE is an in-process COM server. With the system folder view (DefView)
it must implement `IShellFolder`, `IShellFolder2`, `IPersistFolder` and
`IPersistFolder2`, plus `IEnumIDList`
([implementing](https://learn.microsoft.com/en-us/windows/win32/shell/nse-implement)).
A useful one also needs `IExtractIcon`, `IContextMenu`, `IQueryInfo`,
`IDataObject` with `CFSTR_FILEDESCRIPTOR` and `CFSTR_FILECONTENTS` streams for
copying out, `IDropTarget`, and `BindToHandler` for `IStream` so programs can
read an item ([clipboard formats](https://learn.microsoft.com/en-us/windows/win32/shell/clipboard),
[drag and drop](https://learn.microsoft.com/en-us/windows/win32/shell/dragdrop)).
Items carry `SFGAO_STREAM` and `SFGAO_FOLDER`, as a ZIP does
([SFGAO](https://learn.microsoft.com/en-us/windows/win32/shell/sfgao),
[Chen](https://devblogs.microsoft.com/oldnewthing/20171101-00/?p=97325)).

- **Opening and closing.** A double-click opens the archive in place, in the
  same window, if the class is bound to the file type the way Windows binds
  its own (`SystemFileAssociations\.ext\CLSID`, confirmed on both runners).
  Microsoft documents only a rooted view started by a verb
  (`explorer.exe /e,/root,{CLSID},"%1"`) for a file's content
  ([rooted view](https://learn.microsoft.com/en-us/windows/win32/shell/how-to-display-a-rooted-view-of-a-file));
  the in-place binding is not a documented contract. The folder closes when
  Explorer releases it; there is no mount to remove. File dialogs of other
  programs browse it too. They get a stream, or with `FOS_FORCEFILESYSTEM`,
  which WinForms always sets, a copy in the Internet cache
  ([dialog options](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/ne-shobjidl_core-_fileopendialogoptions),
  [WinForms source](https://source.dot.net/System.Windows.Forms/System/Windows/Forms/Dialogs/CommonDialogs/FileDialog.Vista.cs.html)).
- **The archive changes or moves.** The folder is the file's path, so a move
  ends the view. A change must be noticed by the extension (file ID, size,
  time) and the view refreshed with `SHChangeNotify`.
- **Speed.** Only as fast as the extension. Explorer asks for the listing on
  its own threads; a 100,000-entry archive needs an index kept between calls
  (ArcForge built one in 0.8 to 1.5 s on the runners), and a read from a solid block blocks
  the caller unless the data object streams asynchronously.
- **Memory and disk.** The index lives in every process that browses the
  archive; "high resource consumption in a single extension can quickly
  multiply into high resource consumption across the entire system"
  ([Microsoft](https://learn.microsoft.com/en-us/windows/win32/shell/shell-and-managed-code)).
  The probe's provider needed 150 to 190 MiB for the 100,000-entry index.
  No disk is used until something is copied out or opened.
- **Search and thumbnails.** Explorer searches a namespace folder by walking
  it, not through the index; indexing needs a protocol handler and a Shell
  data source ([protocol handlers](https://learn.microsoft.com/en-us/windows/win32/search/-search-3x-wds-extidx-prot-implementing)).
  Thumbnails come only from the extension; Windows' own ZIP folder shows
  generic icons.
- **Names and safety.** Display names are free text, so names NTFS cannot
  hold can be shown as they are; they still need mapping when copied out.
  A crash or hang is Explorer's crash or hang, and the same in every program
  with an open file dialog.
- **Writing.** Possible through `IDropTarget` and the data object, the part
  Microsoft calls "one of the trickier aspects".
- **Install.** HKCU registration works for Explorer
  ([cloud provider guide](https://learn.microsoft.com/en-us/windows/win32/shell/integrate-cloud-storage));
  elevated processes ignore per-user COM registration
  ([UAC](https://learn.microsoft.com/en-us/previous-versions/bb756926(v=msdn.10))).
  A 32-bit program's file dialog needs a 32-bit DLL, and on Windows on Arm
  the DLL must be Arm64X to load into both x64 and Arm64 processes
  ([Arm64X](https://learn.microsoft.com/en-us/windows/arm/arm64x-pe)).
  An MSIX package cannot carry an NSE
  ([packaged apps](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/integrate-packaged-app-with-file-explorer)).
- **Isolation.** Microsoft lists no out-of-process form for `IShellFolder`.
  The documented pattern for other handlers is a thin in-process object that
  forwards to a local server
  ([Chen, 2025](https://devblogs.microsoft.com/oldnewthing/20250917-29/?p=111604)).
  That moves archive parsing out of Explorer, but the DLL and COM reentrancy
  stay in process
  ([Chen, 2011](https://devblogs.microsoft.com/oldnewthing/20111114-00/?p=9123)).
  "Launch folder windows in a separate process" protects the taskbar, not
  the window.
- **Rust.** `windows-rs` has `IShellFolder` bindings and `#[implement]`.
  ArcForge already ships a Rust COM DLL, the
  [preview handler](../../crates/preview-windows/README.md), which catches
  panics at every export. No Rust NSE was found.
- **License.** ArcForge's own code; Microsoft's Explorer Data Provider sample
  shows the structure.

The prototype did not build an NSE. It would take a large share of the
final feature's work before the first number, and the questions this
research had to settle (a standard user, speed, cleanup, safety) are
answered by the two file system options.

### Cloud Files API

A provider registers a sync root, connects to it and answers callbacks from
`cldflt.sys`: `FETCH_PLACEHOLDERS` to list a folder and `FETCH_DATA` to fill
a file ([build a sync engine](https://learn.microsoft.com/en-us/windows/win32/cfapi/build-a-cloud-file-sync-engine)).
It needs NTFS and Windows 10 1709 or Windows Server 2019 and later, which
covers every Windows ArcForge supports. The provider is an ordinary desktop
process.

- **Opening and closing.** ArcForge creates a folder, registers it, connects
  and opens Explorer there. Registration with
  `StorageProviderSyncRootManager.Register` took 50 to 120 ms and added a
  navigation pane node ("names.zip (archive)" in the
  [screenshot](results/x64/cfapi-shell-names-root.png)); `CfRegisterSyncRoot` alone
  took 3 ms, writes no `SyncRootManager` key and gives Explorer no node or
  state icons. A small archive was ready to browse within 0.1 s of the
  command, a 100,000-entry archive within 0.8 to 1.3 s. Sync roots cannot
  overlap, and registering inside another provider's root raises a fail-fast
  exception ([kDrive](https://github.com/Infomaniak/desktop-kDrive/pull/2532)),
  so the folder must not sit under OneDrive. Because it is an NTFS folder,
  every program and every file dialog sees ordinary paths, and a dialog
  that needs a real file gets the filled file, not a copy; the probe did
  not drive a file dialog, so this follows from the design, not from a
  test. Closing disconnects,
  unregisters and deletes the folder; `CfUnregisterSyncRoot` deletes the
  placeholders that were never filled
  ([unregister](https://learn.microsoft.com/en-us/windows/win32/api/cfapi/nf-cfapi-cfunregistersyncroot)).
  That took 13 to 18 ms for a small archive and 25 to 46 s after 100,000
  placeholders; the folder must not be removed from Explorer's view before
  then, or ArcForge has to finish it in the background.
- **The provider stops.** Explorer kept running. The listed folder still
  showed all its entries, files already read stayed readable, and other
  files failed to open with error 0x801F0005 ("An invalid name request was
  made"). Unregistering the left-over root and deleting it from a new
  process took 17 to 22 ms.
- **The archive changes or moves.** The folder does not follow the archive,
  and the provider did not stop the user: with the folder open, the archive
  could be renamed, changed and deleted. ArcForge's core noticed each
  change, and the next file that had not been filled failed with "archive
  source changed; reopen it before continuing"; programs saw error 389.
  For the ZIP every later read failed, even after the archive was renamed
  back; for the 7z the read after renaming back worked. Files that were
  already filled kept their old content. A product has to watch the
  archive and close or reload the folder when it changes.
- **Speed.** Listing a folder creates a placeholder file for every entry in
  it, because partial population is not supported
  ([population policy](https://learn.microsoft.com/en-us/windows/win32/api/cfapi/ne-cfapi-cf_population_policy_primary)).
  That costs 0.1 to 0.4 ms per entry: 10.7 to 36.5 s for 100,000 files in
  one folder across runs, and Explorer showed "100,000 items" after 17 to
  23 s. Afterwards the folder lists like any other (31 to 306 ms). Reads
  cost ArcForge's decoder plus 30 to 200 ms.
- **Progress and cancel.** Hydration that "takes more than a few seconds"
  shows Explorer's copy progress or a toast, and the user can cancel or
  block a program in Settings. Every callback has a fixed 60-second timeout
  that `CfReportProviderProgress` or a transfer resets
  ([callback types](https://learn.microsoft.com/en-us/windows/win32/api/cfapi/ne-cfapi-cf_callback_type)).
- **Memory and disk.** Filled files are stored in the folder on disk;
  hydration is always the whole file (`PARTIAL` is not supported, `FULL`
  fills it before the first read completes)
  ([hydration policy](https://learn.microsoft.com/en-us/windows/win32/api/cfapi/ne-cfapi-cf_hydration_policy_primary)).
  Nothing goes to `%TEMP%`. Closing the folder removes the data; "Free up
  space" in Explorer and Storage Sense can remove it earlier. The 100,000
  placeholders took about 130 MiB of the volume, mostly MFT records that
  NTFS keeps after the files are gone.
- **Search and thumbnails.** "Explorer knowingly avoids hydrating an
  online-only file for thumbnails and properties" (Microsoft Q&A staff,
  [2026](https://learn.microsoft.com/en-us/answers/questions/5981350/how-to-hydrate-a-projected-file-system-file-projfs)).
  In the probe's large-icon view Explorer requested no data for the
  pictures and showed type icons, but that test was not conclusive
  ([below](#thumbnails-and-search)). Thumbnails without filling the file need
  the provider's own thumbnail handler. The indexer can find files by name
  without filling them.
- **Names and safety.** Placeholders are real NTFS names, so ArcForge maps
  names Windows refuses ([below](#names-and-safety)). Links are not created.
- **Writing.** There is no create or write callback. The probe refused
  delete and rename in `NOTIFY_DELETE` and `NOTIFY_RENAME` (Windows reports
  "The cloud operation was unsuccessful", error 389) and made files
  read-only, but new files and folders could still be created. Nextcloud
  blocks them with a deny ACE
  ([issue](https://github.com/nextcloud/desktop/issues/11378)).
- **Install.** Nothing beyond ArcForge. A new account in the Users group
  only, with no administrator rights, registered a root both ways (54 to
  114 ms through WinRT, 2 to 3 ms with `CfRegisterSyncRoot`), listed it,
  read files through it, and unregistered and deleted it; the WinRT
  registration showed under `HKLM\...\SyncRootManager` while it was open
  and was gone afterwards. Its provider also served an administrator's read
  of a file in that folder. Microsoft
  says sync engines are "designed to use the Desktop Bridge", but also that
  unpackaged apps must unregister their roots when uninstalled
  ([Unregister](https://learn.microsoft.com/en-us/uwp/api/windows.storage.provider.storageprovidersyncrootmanager.unregister)),
  and the unpackaged registration worked on both runners. ArcForge's MSI
  runs no custom action code, so the application must remove its root
  itself.
- **Known faults.** Several placeholders in one `CfCreatePlaceholders` call
  can be corrupted (error 363), reproduced by Microsoft Q&A staff in
  November 2026
  ([Q&A](https://learn.microsoft.com/en-us/answers/questions/6057324/cfapi-cfcreateplaceholders-returns-s-ok-but-create));
  the probe's batches of 8,192 through `TRANSFER_PLACEHOLDERS` showed no
  failures. Without `DISABLE_ON_DEMAND_POPULATION`, Explorer and the indexer
  ask for the same folder again and again
  ([Q&A](https://learn.microsoft.com/en-us/answers/questions/67054/cfapi-cf-callback-type-fetch-placeholders-calls-ba)).
  The November 2026 update has an open known issue with grown cloud files
  ([KB5132061](https://support.microsoft.com/en-us/servicing/os/windows-11/2026/11/kb5132061-windows-11-24h2-25h2-26h2-security-update)).
- **Rust.** Raw bindings in `windows`; the `cloud-filter` crate (MIT) is
  marked experimental.
- **License.** ArcForge's own code over a Windows API.

### Projected File System

A provider marks a folder as a virtualization root and answers
enumeration, placeholder and file data callbacks from `prjflt.sys`
([ProjFS](https://learn.microsoft.com/en-us/windows/win32/projfs/projected-file-system)).
Microsoft says it is "designed for use with high-speed backing data
stores" without progress reporting or online state, and points to the
Cloud Files API for those.

- **Opening and closing.** Like cfapi, a real folder that ArcForge creates
  and opens in Explorer, without a navigation pane node and without status
  icons. Starting took under 10 ms after the archive was open. A folder that
  was listed becomes a placeholder that cannot be listed once the instance
  stops (`ERROR_FILE_SYSTEM_VIRTUALIZATION_UNAVAILABLE`), so the first probe
  version could not delete it; the provider now empties the folder with
  nothing projected and deletes allowed, then stops and deletes the folder
  with the tombstones ProjFS leaves for deleted items. That took 5 to 6 ms,
  but it took three probe versions to get right.
- **The provider stops.** Explorer kept running. The folder showed only the
  files already read, and every other path failed with error 369 ("The
  provider that supports file system virtualization is temporarily
  unavailable"). A new instance on the same folder could not delete it
  (error 369 again); a plain recursive delete with no instance running
  could.
- **The archive changes or moves.** As with cfapi: the archive could be
  renamed, changed and deleted, the core refused the next read, and
  programs saw error 1359 ("An internal error occurred").
- **Speed.** Listing is answered from the provider's index without creating
  files: 0.1 to 0.24 s for 100,000 entries, and Explorer showed "100,000
  items" after 1.3 to 1.8 s. Reads cost ArcForge's decoder plus under
  10 ms.
- **Progress and cancel.** None. A slow read blocks the reading program
  without a sign of why; `CancelCommand` arrives only when that I/O is
  canceled.
- **Memory and disk.** Listing used no disk. Files that were read are
  stored in the folder until it closes.
- **Search and thumbnails.** "Within ProjFS the shell treats a placeholder
  like a regular local file": thumbnail and property handlers fill files
  (Microsoft Q&A staff, link above). The probe's pictures were not filled
  in large-icon view, so this was not confirmed
  ([below](#thumbnails-and-search)).
- **Names and safety.** As for cfapi.
- **Writing.** `PRE_DELETE`, `PRE_RENAME`, `PRE_SET_HARDLINK` and
  `FILE_PRE_CONVERT_TO_FULL` can be refused, and were ("Access is denied");
  new files and folders could still be created
  ([notifications](https://learn.microsoft.com/en-us/windows/win32/projfs/file-system-operation-notifications)).
- **Install.** `Client-ProjFS` is off by default and needs an elevated
  `Enable-WindowsOptionalFeature`
  ([enabling](https://learn.microsoft.com/en-us/windows/win32/projfs/enabling-windows-projected-file-system)).
  On the runners it took 4.3 s (Server 2025) and 23 s (Windows 11) and
  needed no restart. ArcForge's MSI is per-user by default and runs no
  custom action code, so it cannot enable it. Once it was enabled, a
  standard account started an instance, listed and read through it, and
  served an administrator's read; deleting its folder after stopping
  failed once more with error 369.
  Hyper-V containers of Windows Server Core have no ProjFS
  ([Windows-Containers #268](https://github.com/microsoft/Windows-Containers/issues/268)).
- **Rust.** Raw bindings in `windows`; `windows-projfs` is GPL-2.0.
- **License.** ArcForge's own code over a Windows API.

### WinFsp and Dokany

Both are FUSE-like kernel drivers, listed for comparison and not
prototyped.

WinFsp 2.2 (2026-11-19) fixed about ten vulnerabilities, one a kernel heap
overflow that could lead to privilege escalation
([release](https://github.com/winfsp/winfsp/releases/tag/v2.2)). Its drivers
are signed only with Microsoft's attestation signature, which Microsoft now
files under testing and which Windows Server does not accept
([signing offerings](https://learn.microsoft.com/en-us/windows-hardware/drivers/dashboard/driver-signing-offerings)).
Install and uninstall need no reboot since 2.0. The license is GPLv3 with
an exception for FLOSS programs that are "not linked or distributed with
proprietary (non-FLOSS) software"
([License.txt](https://raw.githubusercontent.com/winfsp/winfsp/master/License.txt)).
ArcForge's Windows GUI crates are under PolyForm Strict, so the Windows
edition would need WinFsp's commercial license: USD 3,000 for an individual
up to USD 24,000, each for three years ([pricing](https://winfsp.dev/com/)).
A drive letter or a new folder is the mount point. Search on WinFsp volumes
is a known gap ([#222](https://github.com/winfsp/winfsp/issues/222)), and
network-mode volumes get no thumbnails.

Dokany 2.3.1 (2025-09-28) puts an LGPL driver in `System32\drivers` and
needs a reboot after uninstall
([installation](https://github.com/dokan-dev/dokany/wiki/Installation)). Its
default 15-second timeout unmounts the volume when a callback is late
([options](https://dokan-dev.github.io/dokany-doc/html/group___d_o_k_a_n___o_p_t_i_o_n.html)),
which a large solid block can exceed. Both projects fixed blue screens in
2025 and 2026.

Either would need an administrator and a separate driver installer, which
ArcForge's per-user MSI without custom actions cannot run, and would make
ArcForge responsible for a kernel driver on users' machines.

## The prototype

`research/explorer-archive-folder/probe` on the probe branch builds
`archive-folder-probe.exe`. It is research code with its own lints, not a
product crate.

- `fixtures` writes the test archives: 100,000 small files in one folder
  (`flat-100k.zip` stored, `flat-100k.tar`), sixteen 4 MiB text files as
  `big.tar.gz`, a solid `solid.7z` (level 5), a solid RAR 5 (level 3) and
  `big.zip` (Deflate), all with ArcForge's writers, and `names.zip` and
  `names.tar` with awkward names, an AES entry, links, a nested ZIP and
  three 64 x 64 bitmaps.
- `tree.rs` builds the folder tree from ArcForge's entry list and maps names
  (below). It is portable and unit-tested.
- `cfapi` serves an archive through the Cloud Files API, registered either
  with `StorageProviderSyncRootManager` (`--shell`, with a navigation pane
  node) or with `CfRegisterSyncRoot` only. Folders are filled on first
  listing in batches with `DISABLE_ON_DEMAND_POPULATION`, files are
  `READONLY`, delete and rename are refused, and data streams from
  ArcForge's decoder in 1 MiB transfers with progress reports and cancel.
- `projfs` serves the same through ProjFS, sorted with `PrjFileNameCompare`,
  with the negative path cache, and refuses delete, rename, hard links and
  conversion to a full file.
- `list`, `read` and `try-write` measure from the outside; `decode` and
  `index` measure ArcForge's readers alone.
- `run.ps1` runs all scenarios, drives Explorer and captures its window,
  and compares Windows' own folders through `Shell.Application`.
- The workflow `probe-explorer-archive-folder.yml` runs it on GitHub's
  `windows-2025` (x64) and `windows-11-arm` runners, which have a desktop
  session. Hyper-V containers on Windows Server Core have neither
  `cldflt.sys` nor ProjFS nor `zipfldr.dll`, so the containers served only
  for smoke tests of the binary.

Every read goes through `begin_stream` and `copy_entry` of the core, so only
the requested entry is decoded; for a solid block the decoder runs from the
block's start, and the probe reports the bytes it discarded.

## Measurements

Measured on GitHub-hosted runners on 2026-12-19, in run
[50538213409](https://github.com/stokaro/arcforge/actions/runs/50538213409)
at probe commit `06f7d6cb5`, unless a row says otherwise. Run
[50513234449](https://github.com/stokaro/arcforge/actions/runs/50513234449)
(commit `1e251f28e`) used the same provider code for listing and reading,
and runs 50518966294 to 50532686803 repeated parts of it; ranges below
cover these runs. The JSON results of the cited run are in
[`results/x64`](results/x64) and [`results/arm64`](results/arm64), with
runner paths, user names and security identifiers removed.

| | x64 runner (`windows-2025`) | Arm64 runner (`windows-11-arm`) |
| --- | --- | --- |
| System | Windows Server 2025 Datacenter 24H2, build 26100.34034 | Windows 11 Enterprise 25H2, build 26200.10251 |
| Account | Elevated administrator, desktop session 1024 x 768 | Same |
| Defender real-time protection | Off | On |
| Windows Search service | Stopped, disabled | Running |
| Enabling `Client-ProjFS` | 3.8 to 4.3 s, no restart | 23 to 27 s, no restart |

The Arm64 runner shows Windows' first-run privacy screen over the desktop,
so its window captures show that screen; its numbers are still valid
because Explorer was measured through UI Automation, not the picture.
Screenshots below are from the x64 runner. Times vary between runs: the
first cfapi listing of 100,000 files took 11.6 to 36.5 s on x64 and 12.5
to 16.2 s on Arm64 across four runs.

### 100,000 files in one folder

`flat-100k.zip` (stored) and `flat-100k.tar`, each with 100,000 files of
about 1 KB in one folder. "Listing" is `FindFirstFile`/`FindNextFile` over
the folder from a separate process; "Explorer" is the time from starting
`explorer.exe` with the folder's path to its window, and to its status bar
showing "100,000 items".

| | x64 | Arm64 |
| --- | --- | --- |
| ArcForge opens the archive and builds the folder tree, ZIP / TAR | 0.89 s / 0.84 s | 1.5 s / 0.96 s |
| cfapi: first listing, ZIP / TAR | 22.5 s / 17.7 s | 16.2 s / 12.7 s |
| cfapi: second listing | 36 to 38 ms | 46 to 47 ms |
| cfapi: Explorer window / "100,000 items" | 0.31 s / 23.2 s | 0.44 s / 17.1 s |
| ProjFS: first listing, ZIP / TAR | 105 ms / 113 ms | 224 ms / 230 ms |
| ProjFS: second listing | 104 ms | 228 to 236 ms |
| ProjFS: Explorer window / "100,000 items" | 0.94 s / 1.3 s | 1.5 s / 1.8 s |
| Windows' ZIP folder: Explorer window / "100,000 items" | 14.5 s / 16.5 s | 27.3 s / 29.3 s |
| Windows' TAR folder: Explorer window / "100,000 items" | 0.98 s / 1.8 s | 1.5 s / 2.2 s |
| Explorer window process working set after the listing (cfapi, ProjFS, ZIP, TAR) | 173, 171, 196, 178 MiB | 195, 192, 218, 194 MiB |
| Provider peak working set, cfapi / ProjFS | 181 / 157 MiB | 182 / 154 MiB |
| cfapi: volume space used while open | 124 MiB (run 1) | 133 MiB |
| cfapi: closing (disconnect, unregister, delete the folder) | 45 s (25 to 45 s) | 46 s (42 to 46 s) |
| ProjFS: volume space used while open / closing | 0 / 5 ms | 0 / 6 ms |
| Read one 11-byte file, cold, ZIP / TAR (cfapi) | 195 ms / 3 ms | 390 ms / 5 ms |
| Read one 11-byte file, cold, ZIP / TAR (ProjFS) | 195 ms / 5 ms | 427 ms / 13 ms |

Explorer asked the cfapi provider for the folder once and the provider
created the 100,000 placeholders in 21.9 s (x64) and 15.1 s (Arm64);
Explorer showed its window at once and the items when the callback
returned. The
space cfapi used is mostly MFT records, which NTFS keeps: a later 100,000
placeholder listing on the same volume used only 23 to 30 MiB more. The
x64 free-space reading was disturbed by other activity in some runs (one
showed 790 MiB) and is not used. A small read from the 100,000-entry ZIP
costs about 0.2 to 0.4 s because ArcForge's ZIP stream start checks the
whole central directory again on every new stream; TAR does not. A
product keeps one stream session per open archive.

![cfapi, 100,000 files](results/x64/cfapi-shell-flat-100k.png)

The same folder through [ProjFS](results/x64/projfs-flat-100k.png),
[Windows' ZIP folder](results/x64/builtin-flat-100k.png) (with its
"Extract all" button and password column) and
[Windows' TAR folder](results/x64/builtin-flat-100k-tar.png).

### Reading one file

`big.tar.gz`, `solid.7z` (one solid block), `solid.rar` (solid RAR 5) and
`big.zip` (Deflate), each with sixteen 4 MiB text files. `part15` is the
last file, so a solid archive or a gzip stream has to decode 60 MiB before
it; `part00` is the first. "Reader alone" is ArcForge's `begin_stream` and
`copy_entry` writing to a sink, without a file system. "Windows' folder" is
`Shell.Application` `CopyHere` of `part15` to a normal folder.

| Archive | Reader alone, `part15` | cfapi `part15` cold / again | cfapi `part00` | ProjFS `part15` cold / again | ProjFS `part00` | Windows' folder, copy `part15` |
| --- | --- | --- | --- | --- | --- | --- |
| big.tar.gz, x64 | 131 ms | 270 ms / 3 ms | 47 ms | 124 ms / 3 ms | 12 ms | 120 ms |
| solid.7z, x64 | 404 ms | 442 ms / 3 ms | 66 ms | 413 ms / 3 ms | 32 ms | 405 ms |
| solid.rar, x64 | 108 ms | 159 ms / 3 ms | 51 ms | 112 ms / 3 ms | 15 ms | 259 ms |
| big.zip, x64 | 10 ms | 55 ms / 3 ms | 56 ms | 13 ms / 3 ms | 13 ms | 40 ms |
| big.tar.gz, Arm64 | 150 ms | 195 ms / 11 ms | 46 ms | 156 ms / 11 ms | 23 ms | 160 ms |
| solid.7z, Arm64 | 428 ms | 486 ms / 11 ms | 92 ms | 444 ms / 11 ms | 42 ms | 410 ms |
| solid.rar, Arm64 | 74 ms | 279 ms / 11 ms | 81 ms | 79 ms / 11 ms | 23 ms | 309 ms |
| big.zip, Arm64 | 20 ms | 69 ms / 11 ms | 58 ms | 25 ms / 11 ms | 24 ms | 70 ms |

The reader skipped 62.9 MB of decoded data before `part15` in each solid
archive and in the gzip stream, and none in the ZIP: only the requested
entry is decoded, as the core promises. cfapi adds 30 to 200 ms to the
decoder, ProjFS under 10 ms. A second read is served from the filled
placeholder in 3 to 11 ms. Windows' folders are as fast for these sizes;
they copied, not opened, the file, and Windows' solid RAR reader was the
slowest. None of the reads took long enough to show Explorer's progress.

### Writing, the archive changing, and a killed provider

Both providers allowed a new file and a new folder to be created in the
folder (they stay behind as local files) and refused overwriting
("Access is denied"), deleting and renaming (cfapi: error 389, "The cloud
operation was unsuccessful"; ProjFS: "Access is denied").

With the folder open, the archive itself could be renamed, changed and
deleted; the results are under [Cloud Files API](#cloud-files-api) and
[ProjFS](#projected-file-system).

The killed-provider scenario opened `names.zip`, read one file, killed the
provider process and looked again:

| | cfapi | ProjFS |
| --- | --- | --- |
| Listing after the kill | All 19 root items | Only the 1 file read before |
| The file read before | Readable, same bytes | Readable, same bytes |
| Any other file | Error 0x801F0005, "An invalid name request was made" | Error 369, "The provider ... is temporarily unavailable" |
| Explorer | Showed the folder ([screenshot](results/x64/cfapi-shell-killed.png)), did not hang or crash | Showed 1 item, did not hang or crash |
| Cleanup from a new process | Unregister and delete: 17 to 22 ms | A new instance could not delete the folder (error 369); a plain recursive delete with no instance running worked in run 1 (2 to 3 ms) |

### Thumbnails and Search

`names.zip` has three 64 x 64 bitmaps and a PPM in `Photos`. With the
folder open in Explorer's large-icon view, neither provider received a
data request from Explorer or a thumbnail process on either runner;
Explorer showed type icons, as it did for Windows' own TAR folder
([cfapi](results/x64/cfapi-shell-names-photos.png)). cfapi files carried
the online-only status icon. This is not conclusive: the x64 runner is a
server image whose Explorer may show icons instead of thumbnails, and the
Arm64 window sat under the first-run screen. Microsoft states that
Explorer avoids hydrating cloud files for thumbnails and that ProjFS
placeholders are treated as local files (Q&A link above). Search was not
measured: the x64 runner has Windows Search disabled.

### A standard user

Run [50548200075](https://github.com/stokaro/arcforge/actions/runs/50548200075)
(commit `627c51134`) ran only this scenario. The script created a local
account in the Users group, started each provider as that account, listed
and read as that account, read another file as the administrator, and
removed the account and its profile. The numbers are from x64; Arm64 gave
the same results, including the ProjFS folder that stayed.

| | cfapi, WinRT registration | cfapi, `CfRegisterSyncRoot` | ProjFS |
| --- | --- | --- | --- |
| Register or start, as the user | 99 ms | 2.9 ms | 7 ms |
| List the 19 root items, as the user | 14 ms | 11 ms | 6 ms |
| Read `Read me.txt`, as the user | 14 ms | 4 ms | 14 ms |
| Read `Photos\red.bmp`, as the administrator | 34 ms | 23 ms | 20 ms |
| Folder removed when the provider stopped | Yes | Yes | No, error 369; the script removed it afterwards |

The account's first process took 14 to 26 s while Windows created its
profile.

## Names and safety

The probe applies these rules, all reversible by a lookup table kept with
the tree, and records each change:

| Archive entry | Shown as | Why |
| --- | --- | --- |
| `Report: Q1?.txt`, `pipe\|star*.txt` | `Report： Q1？.txt`, `pipe｜star＊.txt` | `< > : " \ \| ? *` become their full-width forms; control characters become U+2400 + code |
| `CON.txt`, `aux` | `CON_.txt`, `aux_` | Reserved device names, with any extension |
| `trailing dot.`, `trailing space ` | `trailing dot．`, `trailing space␠` | Windows strips them |
| `..` as a component, `/absolute/path` | `．．`, shown under the root | No traversal out of the folder |
| `Case.txt` and `case.txt` | `Case.txt` and `case (2).txt` | Case collision; folders with colliding names (`Folder/`, `folder/`) merge |
| A name over 255 UTF-16 units | Cut to 250 units plus `~1` | NTFS limit |
| Symbolic link, device, FIFO | Left out, listed in the report | Never followed; links can point out of the folder |
| Hard link (TAR) | A file with the target's data | Reads the target entry |
| Encrypted entry | Listed; a read fails with access denied | The prototype asks for no password |
| Nested archive | A plain file | Opening it is a second Open as Folder |

Both providers showed the same 19 root items for `names.zip` and
`names.tar` ([screenshot](results/x64/cfapi-shell-names-root.png)), opened renamed files by their shown names
and returned the original bytes, and served the nested ZIP as a plain
145-byte file. Reading the AES-256 entry failed in the provider with "entry
is encrypted and needs a password"; programs saw error 389 ("The cloud
operation was unsuccessful") through cfapi and "Access is denied" through
ProjFS. The TAR's hard link showed as an empty file, because the probe took
the size from the link's own header; a product has to show the target's
size and data. Windows' ZIP folder refused the whole `names.zip` (above).
Windows' TAR folder opened `names.tar`
([screenshot](results/x64/builtin-names-tar-root.png)) and showed 21 items:
`Case` and `case` side by side, and `Folder` and `folder` as two folders,
which cannot both be copied to an NTFS folder; `CON` and `aux` as they are;
`:`, `?`, `|` and `*` replaced by `_`; `back\slash.txt` as a folder
`back`; both symbolic links as 0 KB `.symlink` files; the hard
link as an empty file; and one entry, apparently `../escape.txt`, under the
name and icon of "This PC".

A product version should ask for a password in ArcForge's own window when
an encrypted entry is read, keep the mapping in the provider so a folder
can be refreshed, and show the left-out and renamed entries in ArcForge.

## Recommendation

Use the Cloud Files API for Open as Folder in the Windows edition, read-only
first.

- **Where.** One sync root per user, registered with
  `StorageProviderSyncRootManager` so Explorer shows it in the navigation
  pane, outside any other provider's root. Each open archive is a folder in
  it. The probe registered one root per archive; one root avoids a node per
  archive and the 50 to 120 ms registration on every open.
- **Who serves it.** A small ArcForge helper process, started on demand and
  ended when the last folder closes, with the Win32 code in the private
  module of `crates/platform-windows` and the folder model in the core. A
  fault ends the helper, not Explorer; the probe showed what users then
  see, and the next start removes what is left.
- **How it opens.** An Open as Folder command in ArcForge and in Explorer's
  context menu. Windows 11 shows third-party commands in its first-level
  menu only through `IExplorerCommand` with package identity, which an
  unpackaged program gets from a sparse package; otherwise the command sits
  under "Show more options"
  ([context menu](https://blogs.windows.com/windowsdeveloper/2021/07/19/extending-the-context-menu-and-share-dialog-in-windows-11/)).
  A double-click keeps doing what the user chose.
- **How it closes.** From ArcForge, from the folder's context menu, when
  ArcForge quits, and at sign-out. Removing a folder of many placeholders
  runs in the background after the window has gone.
- **Which types.** All formats ArcForge reads, including those Windows opens
  itself: Windows' folders stay the default, and Open as Folder is the
  choice for encrypted entries, solid archives, solid RAR 4 and the formats
  libarchive lacks.
- **What it costs.** Huge flat folders list slowly the first time and leave
  MFT growth behind. That is acceptable for an explicit command; ArcForge
  should say so when an archive has tens of thousands of entries in one
  folder.

ProjFS can be reconsidered as a faster second backend if huge flat archives
turn out to matter and the component is already enabled. A namespace
extension can be reconsidered after Open as Folder ships, if users want
in-place browsing for formats Windows does not open; it would forward to
the same helper. Writing back through ArcForge's safe save is a separate
decision after the read-only version.

## Follow-up tasks

Each is a candidate issue for epic #1; none has been filed.

1. **Folder provider for Windows.** Serve open archives read-only through
   the Cloud Files API from an ArcForge helper process, with the Win32
   calls in the private module of `crates/platform-windows`.
2. **Folder view model in the core.** Move the probe's tree and name rules
   into `crates/core` as a portable, tested model that maps entries to
   names Windows can hold and back, and gives hard links their target's
   size and data.
3. **Reusable stream sessions.** Keep one stream session per open archive,
   so a read from a large ZIP does not validate the whole central
   directory again (0.15 to 0.45 s per read at 100,000 entries).
4. **Open as Folder command.** Add the command to ArcForge's menus and to
   Explorer's context menu, through `IExplorerCommand` with a sparse
   package for the Windows 11 menu and a classic verb elsewhere.
5. **Sync root lifecycle.** Register one root per user on first use,
   remove each archive's folder when it closes, clean up after a crash on
   the next start, and let the application remove the root before
   uninstallation, since the MSI runs no custom action code.
6. **Read-only folder.** Refuse delete and rename with a clear message and
   block new files and folders with a deny ACE, as Nextcloud does.
7. **Passwords for encrypted entries.** Ask in ArcForge's window when an
   encrypted entry is hydrated, and fail the read cleanly on cancel.
8. **Archive changes and moves.** Watch the archive file and close or
   refresh its folder when the file changes, moves or disappears.
9. **Progress and cancel for long reads.** Report progress for slow solid
   blocks, honor `CANCEL_FETCH_DATA`, and show long reads in ArcForge.
10. **Large folders.** Measure placeholder creation with real-time
    protection on, on a hard disk and with parallel batches, and decide
    what ArcForge shows while a folder of tens of thousands of entries is
    created.
11. **Desktop evidence.** Test the provider on Windows 10 22H2 and
    Windows 11 x64 and Arm64 desktops as a standard user, with file
    dialogs of other programs, Windows Search, real photos for thumbnails,
    and native screenshots for the design review.
12. **Writing back (research).** Decide whether edits in the folder should
    go through ArcForge's safe save, after the read-only version ships.
    [Decided](../../docs/decisions/windows-folder-edits.md): the folder
    stays read-only.

## Sources

All checked on 2026-12-19. Quotations and figures above link to the page
they come from; these are the main ones.

Microsoft, shell and namespace extensions:

- [Implementing the basic folder object interfaces](https://learn.microsoft.com/en-us/windows/win32/shell/nse-implement)
- [How to display a rooted view of a file](https://learn.microsoft.com/en-us/windows/win32/shell/how-to-display-a-rooted-view-of-a-file)
- [Guidance for implementing in-process extensions](https://learn.microsoft.com/en-us/windows/win32/shell/shell-and-managed-code)
- [Shell clipboard formats](https://learn.microsoft.com/en-us/windows/win32/shell/clipboard)
- [SFGAO](https://learn.microsoft.com/en-us/windows/win32/shell/sfgao)
- [FILEOPENDIALOGOPTIONS](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/ne-shobjidl_core-_fileopendialogoptions)
- [Integrate a cloud storage provider](https://learn.microsoft.com/en-us/windows/win32/shell/integrate-cloud-storage)
- [Arm64X PE files](https://learn.microsoft.com/en-us/windows/arm/arm64x-pe)
- [Extending the context menu in Windows 11](https://blogs.windows.com/windowsdeveloper/2021/07/19/extending-the-context-menu-and-share-dialog-in-windows-11/)
- [Default apps platform](https://learn.microsoft.com/en-us/windows/apps/develop/windows-integration/default-apps-platform)

Microsoft, Cloud Files API and ProjFS:

- [Build a cloud sync engine that supports placeholder files](https://learn.microsoft.com/en-us/windows/win32/cfapi/build-a-cloud-file-sync-engine)
- [CF_CALLBACK_TYPE](https://learn.microsoft.com/en-us/windows/win32/api/cfapi/ne-cfapi-cf_callback_type),
  [CF_HYDRATION_POLICY_PRIMARY](https://learn.microsoft.com/en-us/windows/win32/api/cfapi/ne-cfapi-cf_hydration_policy_primary),
  [CF_POPULATION_POLICY_PRIMARY](https://learn.microsoft.com/en-us/windows/win32/api/cfapi/ne-cfapi-cf_population_policy_primary),
  [CfUnregisterSyncRoot](https://learn.microsoft.com/en-us/windows/win32/api/cfapi/nf-cfapi-cfunregistersyncroot),
  [StorageProviderSyncRootManager.Unregister](https://learn.microsoft.com/en-us/uwp/api/windows.storage.provider.storageprovidersyncrootmanager.unregister)
- [Projected File System](https://learn.microsoft.com/en-us/windows/win32/projfs/projected-file-system),
  [Enabling ProjFS](https://learn.microsoft.com/en-us/windows/win32/projfs/enabling-windows-projected-file-system),
  [File system operation notifications](https://learn.microsoft.com/en-us/windows/win32/projfs/file-system-operation-notifications)
- Microsoft Q&A, answers by Microsoft staff:
  [Explorer and hydration](https://learn.microsoft.com/en-us/answers/questions/5981350/how-to-hydrate-a-projected-file-system-file-projfs),
  [CfCreatePlaceholders corruption](https://learn.microsoft.com/en-us/answers/questions/6057324/cfapi-cfcreateplaceholders-returns-s-ok-but-create),
  [repeated FETCH_PLACEHOLDERS](https://learn.microsoft.com/en-us/answers/questions/67054/cfapi-cf-callback-type-fetch-placeholders-calls-ba)
- [KB5132061 known issues](https://support.microsoft.com/en-us/servicing/os/windows-11/2026/11/kb5132061-windows-11-24h2-25h2-26h2-security-update)

Microsoft, Windows' own archive folders:

- [Zip and unzip files](https://support.microsoft.com/en-us/windows/zip-and-unzip-files-8d28fa72-f2f9-712f-67df-f80cf89fd4e5)
- Windows Insider builds [23493](https://blogs.windows.com/windows-insider/2023/06/29/announcing-windows-11-insider-preview-build-23493/),
  [25992](https://blogs.windows.com/windows-insider/2023/11/08/announcing-windows-11-insider-preview-build-25992-canary-channel/),
  [22635.3640](https://blogs.windows.com/windows-insider/2024/05/17/announcing-windows-11-insider-preview-build-22635-3640-beta-channel/),
  [26100.4482](https://blogs.windows.com/windows-insider/2025/06/19/releasing-windows-11-build-26100-4482-to-the-release-preview-channel/),
  [26100.8313](https://blogs.windows.com/windows-insider/2026/04/17/releasing-windows-11-builds-26100-8313-and-26200-8313-to-the-release-preview-channel/)
- Raymond Chen, The Old New Thing:
  [Zip folders history](https://devblogs.microsoft.com/oldnewthing/20180515-00/?p=98755),
  [ZIP passwords](https://devblogs.microsoft.com/oldnewthing/20250902-00/?p=111544),
  [absolute paths](https://devblogs.microsoft.com/oldnewthing/20121010-00/?p=6363),
  [icons inside ZIP folders](https://devblogs.microsoft.com/oldnewthing/20120718-00/?p=7103),
  [file system and folder attributes](https://devblogs.microsoft.com/oldnewthing/20171101-00/?p=97325),
  [out-of-process plug-ins](https://devblogs.microsoft.com/oldnewthing/20250917-29/?p=111604),
  [moving extensions out of process](https://devblogs.microsoft.com/oldnewthing/20111114-00/?p=9123)

Others:

- [DEVCORE: libarchive in Windows 11](https://devco.re/blog/2025/02/12/from-convenience-to-contagion-the-half-day-threat-and-libarchive-vulnerabilities-lurking-in-windows-11-en/)
- [WinFsp license](https://raw.githubusercontent.com/winfsp/winfsp/master/License.txt),
  [release 2.2](https://github.com/winfsp/winfsp/releases/tag/v2.2),
  [commercial license](https://winfsp.dev/com/)
- [Dokany installation](https://github.com/dokan-dev/dokany/wiki/Installation)
- [kDrive nested sync roots](https://github.com/Infomaniak/desktop-kDrive/pull/2532),
  [Nextcloud deny ACE](https://github.com/nextcloud/desktop/issues/11378)
- [cram](https://github.com/lukr54/cram), [Simple Zip Drive](https://github.com/drpetersonfernandes/SimpleZipDrive),
  [WinAVFS](https://github.com/DeepAQ/WinAVFS), [Pismo File Mount](https://pismotec.com/pfm/)
- [7-Zip FAQ](https://www.7-zip.org/faq.html), [WinRAR temporary files](https://www.win-rar.com/leave-artifacts-temp-folder.html),
  [Bandizip context menu](https://en.bandisoft.com/bandizip/help/context-menu-problem/),
  [PeaZip drag and drop](https://peazip.github.io/how-to-extract-selected-files-from-archive.html)

For GPL and LGPL projects this report relies only on their documentation,
READMEs, changelogs and license files.
