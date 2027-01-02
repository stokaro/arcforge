# Decision: Windows installer

Status: the installer technology is the owner's decision of 9 December 2026;
the rest was decided in [#59](https://github.com/stokaro/arcforge/issues/59).
Signing is [#61](https://github.com/stokaro/arcforge/issues/61) and
[#572](https://github.com/stokaro/arcforge/issues/572); Explorer preview
registration is [#98](https://github.com/stokaro/arcforge/issues/98).
Contract: [Windows installer](../release.md#windows-installer).

## Decision

1. **One MSI per architecture, built with WiX Toolset 5.** `cargo xtask
   package` builds `arcforge-{version}-{target}.msi` for x64 and ARM64 from
   the same staged files as the portable ZIP, which stays. WiX is pinned to
   5.0.2 in [`.config/dotnet-tools.json`](../../.config/dotnet-tools.json).
   The packager checks the SHA-256 of the restored NuGet package and that
   every file of the extracted tool, which `dotnet tool run` loads, equals
   that package's entry. Never
   move to WiX 6 or later: those releases carry the Open Source Maintenance
   Fee for commercial use. Both packages share one UpgradeCode, so either
   architecture's package replaces the other; an ARM64 PC should get the
   ARM64 package, but the x64 one also runs there under emulation.
2. **No WiX code ships in the package.** The MSI holds Windows Installer
   tables, the embedded cabinet and nothing else: no WixUI, no WiX
   extensions, no custom action DLLs, so no Binary table. WiX is MS-RL
   licensed, and its custom action DLLs would put MS-RL binaries into the
   product. The lifecycle check rejects an embedded binary or an
   executable action outside the single finish-page action below. No notice
   for WiX is needed in [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md).
3. **Native Windows Installer dialogs.** On double-click, the user chooses
   Start menu (initially checked) and Desktop (initially clear) independently.
   The package remembers both choices in the installation's registry hive
   even when neither shortcut is installed. Commands can explicitly set
   `START_MENU_SHORTCUT` and `DESKTOP_SHORTCUT` to 0 or 1.
   Only the successful first installation offers **Choose file types**.
   The button invokes the installed `arcforge.exe --choose-file-types` in
   the user's UI. This immediate action uses a fixed file ID and argument
   and has no sequence entry. Its result cannot undo a completed install.
   It opens ArcForge's page in Default apps on supported Windows versions.
   Older systems may show the Default apps list. Close skips the choice.
   Upgrades, repairs, removals and unattended installations never open Settings.
4. **Per user by default, per machine on request.** The package is
   `perUserOrMachine` (ALLUSERS=2, MSIINSTALLPERUSER=1). Without elevation it
   installs to `%LOCALAPPDATA%\Programs\ArcForge`, adds the selected shortcuts
   for the user and writes only HKCU. `MSIINSTALLPERUSER=""` installs for all
   users to `%ProgramFiles%\ArcForge`, which needs an administrator; the
   registry goes to HKLM. `INSTALLFOLDER` chooses another folder, kept for
   repairs and upgrades. Windows Installer treats the two contexts as
   separate installations: an upgrade finds only the installation of its
   own context. An administrator therefore upgrades a per-machine
   installation with `MSIINSTALLPERUSER=""` again. Without it, a launch
   condition stops the installation with a message that names the
   property, rather than installing a second, per-user copy that later
   upgrades would treat separately. The reverse is allowed: a per-machine
   installation cannot see other users' per-user installations, and they
   coexist. To switch contexts, uninstall first. None of the properties
   that keep or choose the folder is Secure, so a restricted elevated
   installation (`AlwaysInstallElevated`, or a managed per-machine
   installation a user starts) drops them from a standard user's command
   line instead of installing for all users into a folder that user
   controls.
5. **The CLI goes on PATH only when asked.** `ADD_CLI_TO_PATH=1` adds the
   installation folder to the user's PATH (per user) or the system PATH (per
   machine). An upgrade keeps the choice without the property, as it keeps
   the folder: it reads both from `Software\Stokaro\ArcForge` before it
   removes the older version. `ADD_CLI_TO_PATH=0` with
   `REINSTALL=ALL REINSTALLMODE=omus` removes it; uninstallation always
   removes it. The default is off because a PATH entry changes how every
   shell resolves `afc`, and most users start the desktop
   application. The folder goes at the end of PATH, so another program
   called `afc` keeps its place; `afc doctor` names the one a shell runs.
6. **Open with, never the default.** Each eligible archive format gets its own
   ProgID (`ArcForge.zip`, `ArcForge.7z` and so on) with its name, icon and
   open command. A `RegisteredApplications` entry with
   `Capabilities\FileAssociations` names the ProgID of every extension: that
   puts ArcForge among the recommended programs of Open with and in Default
   apps of Settings. ArcForge also registers `App Paths` and the name, icon
   and supported types under `Applications\arcforge.exe`. Windows creates
   that last key itself, with an open command, when the user browses to a
   portable `arcforge.exe` in Open with, and a default the user chose may
   name it. The package therefore writes no open command there and removes
   only its own values, never the key. The package never writes an
   extension's default value, `UserChoice` or anything under `FileExts`. The
   formats come from `afc formats --json` of the build being
   packaged. The MSI and the preview DLL both exclude
   [Windows and document types](../../release/windows/reserved-types.txt)
   such as `.msi`, `.exe`, `.iso` and `.chm`. Users may still inspect those
   files inside ArcForge. Uninstallation
   removes all of these keys and values; another application's default and
   `OpenWithProgids` entries stay as they were. An extension lists its
   ProgID under `OpenWithProgids` only when it has no class default, the
   user's or the machine's, at the time of the installation. ArcForge then
   opens the type, such as `.lz`, with its name and icon. Where a default
   exists and the user never confirmed it, a second ProgID in that list
   makes Windows drop the default: the type loses its name and icon, and the
   next double click asks for a program (#748). On Windows 11 and Windows
   Server 2025 that would happen to `.7z`, `.rar`, `.tar`, `.gz` and the
   other types Windows opens itself (`ArchiveFolder`). A probe compared the
   ways to register on both: `SupportedTypes` and `Capabilities` change no
   default, `OpenWithProgids` does, and neither `NeverDefault` on the class
   nor listing `ArchiveFolder` again prevents it. A repair and an upgrade
   look for a default again. Windows Installer cannot list the values of a
   key, so a type that another program claims only under `OpenWithProgids`,
   without a class default, still makes Windows ask once. Where the user
   chose a program (`UserChoice`), files keep opening with it. After
   uninstallation every type opens as before. The installer sends no shell
   change notification, because that takes custom action code; a program
   that read the Open with lists before the installation may show ArcForge
   only after it restarts.
   In File Explorer, archives associated with ArcForge use yellow zipped
   folders by default. **Settings → Formats → File Explorer icons** switches
   the current user's installed ArcForge classes to **Documents** or back.
   The per-machine installation retains the installer default. A portable
   copy has no registration to change. Neither case creates a shadow key
   in the user's profile. Windows may cache an icon until Explorer refreshes.

   The installer reads the previous style marker and ZIP icon during
   AppSearch. Only an installation that offered the choice and still uses
   the document resource for ZIP selects series 1 on upgrade or repair.
   Older installs that always showed documents get the new series 2.
   Only the two literal series numbers can reach the formatted resource
   value. The executable path always comes from the current install folder.
   The setting changes no extension, command, application or preview handler.
   See [the adapter boundary](../../crates/platform-windows/README.md) and
   [Windows file icons](../design/icons.md#windows-file-explorer).

7. **Upgrades replace the whole product inside one transaction.**
   `MajorUpgrade` removes the old version after `InstallInitialize`, so a
   failed upgrade rolls back to the old version. Equal versions upgrade each
   other, so development builds of one version replace one another; an older
   version is refused. Settings live in `%APPDATA%\ArcForge` and are never
   part of the package, so upgrades and uninstallation keep them, and user
   archives are never touched.
8. **A running ArcForge closes for an upgrade and comes back.** Windows
   Installer asks Restart Manager to close applications that hold files.
   ArcForge closes on `WM_ENDSESSION` as from its close box, asking about
   unsaved changes, and registers with `RegisterApplicationRestart` so it
   starts again, with an empty window, after the update. With unsaved
   changes the window stays open on its question, and the installer
   finishes the update when Windows restarts. At a logoff or shutdown
   Windows may end a process soon after `WM_ENDSESSION`, before the user
   answers, so with unsaved changes ArcForge answers `WM_QUERYENDSESSION`
   with a shutdown block reason and shows its question; Windows lists
   ArcForge and the user can cancel and save. Without unsaved changes it
   never holds up a logoff.
9. **The C runtime is linked statically.** Windows builds use `+crt-static`,
   so the package needs no Visual C++ Redistributable. The packager rejects a
   Windows binary that imports `vcruntime`, `msvcp`, `ucrtbase` or the
   `api-ms-win-crt-*` sets.
10. **Windows 10 version 1809 (build 17763) or later.** It is the oldest
    release Microsoft still services, as LTSC 2019. The launch condition
    refuses older builds.
11. **The desktop never opens a console.** `arcforge.exe` is a Windows-
    subsystem executable; when its window cannot start it shows a task
    dialog with the reason and the error, and exits with code 1. The
    dialog names the Arm graphics package whenever Windows runs on Arm,
    also for the x64 build under emulation. A process without a visible
    window station, such as a service, shows nothing and exits with code 1
    at once. The CLI stays a console executable with its streams and exit
    codes.
12. **Archive previews in File Explorer are a feature of their own, on by
    default** (#98). The package writes the registry values that
    `regsvr32 arcforge_preview.dll` writes, under HKCU or HKLM as the
    installation's context says, so Windows Installer removes them on
    uninstallation and puts them back on a rollback, without custom action
    code. They go under `SystemFileAssociations`, never under an extension's
    ProgID, so no default program changes. `REMOVE=ExplorerPreview` turns the
    previews off and `ADDLOCAL=ExplorerPreview` on again; an upgrade keeps
    the choice. A separate feature rather than a property, because Windows
    Installer then keeps, repairs and migrates the choice by itself.
    An upgrade while Explorer shows a preview succeeds without a restart:
    Windows Installer moves the loaded DLL aside and puts the new one in its
    place, the running preview host goes on with the old one until it ends,
    and Windows deletes the old file at the next restart.
13. **Another program's preview handler stays.** Every extension is a
    component of its own with a condition on the handler it already has. A
    per-user installation gives way to the user's and the machine's handler,
    a per-machine one to the machine's, because a user's own handler wins
    over it anyway. The conditions are read again by an upgrade and a repair,
    so ArcForge takes an extension when the other handler is gone. Windows
    Installer removes a registry value by its name, whatever it holds, so the
    key of each association ends in a property: when another program has taken
    the extension since, the property names a key that does not exist and the
    other handler survives the uninstallation.

## Archive folders

The [read-only view](../automation.md#read-an-archive-as-a-folder-on-windows)
lives in the ArcForge desktop. The Windows Installer adds a classic,
single-selection **Open as folder with ArcForge** verb under
`SystemFileAssociations` for the ZIP, 7z and TAR associations with a
shipped extractor. The verb is never the default. It runs the installed
executable with `--open-as-folder -- "%1"`. Launching from Explorer and
the File menu use the same document checks. No parser loads into Explorer.
The feature needs no new MSI custom action, service or kernel driver.

The optional Windows 11 command uses an
[identity package with external location](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/grant-identity-to-nonpackaged-apps)
and a [packaged Explorer command](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/integrate-packaged-app-with-file-explorer).
Its [manifest](../../integrations/windows/folder-command/AppxManifest.xml)
registers a single COM class in a surrogate. The class checks the selection
and passes one absolute `.zip`, `.7z` or `.tar` path to the executable beside
its DLL, as a separate argument. The shell decides where to display the
command. The extension takes no ownership of file associations.

The optional identity uses a
[write virtualization exclusion](https://learn.microsoft.com/en-us/windows/msix/desktop/flexible-virtualization)
for `%LOCALAPPDATA%\ArcForge`. Explorer and the helper need the same
physical parent, including `.archive-folders.lock`, `Archive folders`
and any numbered replacement root. Excluding only the first root left
Explorer unable to see a folder the helper had opened. The exclusion
covers this application's local directory. Other directories and the
registry keep their default virtualization rules. The
[registration replay](../../scripts/check_windows_folder_command.ps1)
compares the default application and open command for ZIP, 7z and TAR
before registration, with the command active and after removal.

The standard MSI and ZIP work independently of the identity package.
Do not install an unsigned identity or change trust policy on a customer
machine. The separate package needs its own trusted signature and a
matching executable manifest before registration. Remove that registration
before replacing or removing its external files. See [building and verifying
the extension](../development.md#windows-archive-folders). Signing the
distributed files and shipping the optional identity are separate release
work in [#572](https://github.com/stokaro/arcforge/issues/572).

The desktop owns the [per-user root](../architecture.md#read-only-archive-folders-on-windows).
Close readers and exit ArcForge before uninstall. After a crash, open a
folder again in ArcForge and close it normally first. The installer cannot
safely identify foreign files or stop every user session. It removes its
own verbs and binaries and leaves data recovery to the owner.

## Portable mode

The ZIP is the portable mode. Unpacking and running it writes no registry
key, file association, shortcut or PATH entry, and installs nothing for
other users. ArcForge's settings still go to `%APPDATA%\ArcForge`. Running
`regsvr32` on the preview DLL is a manual, per-user step outside this mode.
It gives way to other programs' handlers as the installer does.

## Rejected alternatives

| Option | Why not |
| --- | --- |
| Inno Setup | An EXE installer outside Windows Installer: no MSI repair, transactional rollback or administrative deployment with msiexec properties and Group Policy. Administrators expect an MSI. |
| NSIS | The same as Inno Setup, and its scripts are harder to review. |
| WiX 6 or 7 | The Open Source Maintenance Fee applies to commercial use. WiX 5 is enough for this package. |
| MSIX | Needs a trusted signature even to install, outside Developer Mode, and runs the application with package identity and a virtualized registry and AppData; associations and the preview handler would need their own manifest. It may be a later, additional channel. |
| WixUI dialogs | Dated, fixed-DPI dialogs, and an MS-RL custom action DLL in the package. |
| A default PATH entry | Changes every shell for every user who did not ask for it. |
| Becoming the default for archives | Windows reserves that choice for the user, and writing `UserChoice` is both blocked by its hash and hostile to other applications. |

## Signing readiness (#61)

Signing adds Authenticode signatures and changes file digests, so it must
happen in this order:

1. Sign `arcforge.exe`, `afc.exe` and `arcforge_preview.dll` in the
   staging folder, with SHA-256 and an RFC 3161 timestamp, before the ZIP and
   the MSI are made from it. Both then carry the same signed binaries.
2. Build the ZIP and the MSI. The cabinet is embedded, so the MSI is one
   file.
3. Sign the MSI with SHA-256 and a timestamp. Windows shows the publisher in
   the elevation prompt and SmartScreen judges this signature.
4. Write the `.sha256` files and run `verify-package` and `verify-msi` on the
   signed files, so the evidence names the signed digests.

The packager already writes the checksums after the MSI is built and the
lifecycle check reads only the delivered MSI, so these steps go between
packaging and verification without other changes.
