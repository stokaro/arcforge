# ArcForge, ArcForge Pro and ArcForge Ultimate

ArcForge for the Mac has three levels. ArcForge without a purchase does a little more than the tools of macOS. ArcForge Pro has everything for ordinary archives. ArcForge Ultimate also opens the special formats: disks, installers, mail, firmware and games.

| | ArcForge | ArcForge Pro | ArcForge Ultimate |
| --- | --- | --- | --- |
| Open ZIP, TAR, TAR.GZ and TAR.XZ, also with a password and in several files | Yes | Yes | Yes |
| List, search, previews, Quick Look, Info, Test, Scan for Entries | Yes | Yes | Yes |
| Extract, also single files, by dragging and with Copy | Yes | Yes | Yes |
| Create ZIP, TAR, TAR.GZ and TAR.XZ | Yes | Yes | Yes |
| Rename or move the file of the archive, or put it in the Trash | Yes | Yes | Yes |
| Open RAR, 7z, TAR in other compression, single files such as GZ, ZST, BR and LZ4, CAB, WIM, ISO, DMG, DEB, RPM, PKG, CPIO, AR, XAR, Apple Archive, LHA, ARJ, ACE, ARC, StuffIt, BinHex, MacBinary, AppleSingle and CHM | | Yes | Yes |
| Create RAR, 7z, CAB, WIM, TAR in other compression and single compressed files | | Yes | Yes |
| Passwords, several files, recovery data and self-extracting archives when creating | | Yes | Yes |
| Add, delete, rename and move entries, edit a file in another app, change the password | | Yes | Yes |
| Repair Archive, Rebuild Volumes and Convert Archive | | Yes | Yes |
| Update from Disk, presets, filters, Collect Mode, Direct Mode and actions afterward | | Yes | Yes |
| Open disks of virtual machines, raw disks, partition tables and file systems by themselves, and discs with tracks (CUE, Nero, MDS, ISZ) | | | Yes |
| Open installers, programs, firmware and HEX files, object files, and the files in a PDF or an OLE document | | | Yes |
| Open mail (PST, OST, MBOX, EML, TNEF), and export messages | | | Yes |
| Open the archives of games, and open and change ASAR | | | Yes |

[Format support](formats.md#levels-of-the-app-for-the-mac) lists the level of each format.

- **A disk image is an ordinary archive.** A DMG or an ISO opens in ArcForge Pro with the partitions and file systems in it. The same file system on a raw disk or in the disk of a virtual machine needs ArcForge Ultimate.
- **What a ZIP needs depends on the ZIP alone.** A ZIP that ArcForge Pro made with a password or in several files opens without a purchase. So does the ZIP in a program that extracts itself.
- **An archive in an archive** needs the level of its own format.

## A file that needs a higher level

ArcForge says what kind of file it is and which level opens it. It says so once, when you open the file, and offers the trial if you have not used it. There are no other reminders, and no command is shown that your level does not have. The file is not changed. Quick Look shows such a file as if ArcForge were not there.

## When the level changes

Every window has the new level at once, without a restart. When a trial or a purchase ends, an archive that is open keeps its commands until you close it, so you can finish and save what you began. A task that runs is finished too.

Nothing that you made is lost with a level. Your presets and filters stay in the settings for when you have the level again.

## Where there are no levels

- **ArcForge for Windows and Linux** has everything.
- **`afc`, the command-line program, and the libraries** have everything on every system.
- **The macOS build on GitHub** has what ArcForge has without a purchase, and no store. The `afc` in it is complete. See [installing on macOS](install-macos.md).
- **ArcForge Unpacker** is a separate app that only unpacks. See [its page](unpacker.md).

The reasons are in the [decision](decisions/levels.md).
