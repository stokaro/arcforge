# New Archive with pages

The window of New Archive (#1124) on each system. The
[decision](../../docs/decisions/new-archive-assistant.md) has the reasons for
the pages and their words.

`cargo xtask gui-capture` makes the scenes, and
[Native GUI captures](../../docs/native-captures.md#new-archive) describes
what the harness checks in each.

| Scene | macOS | Windows | Linux |
| --- | --- | --- | --- |
| Files: three items, and a note about a link to an absolute path (172) | [PNG](aarch64-apple-darwin/01-files.png) | [PNG](aarch64-pc-windows-msvc/01-files.png) | [PNG](x86_64-unknown-linux-gnu/01-files.png) |
| Purpose: Send it to anyone, a ZIP (173) | [PNG](aarch64-apple-darwin/02-purpose.png) | [PNG](aarch64-pc-windows-msvc/02-purpose.png) | [PNG](x86_64-unknown-linux-gnu/02-purpose.png) |
| Compression: the slider at Normal (174) | [PNG](aarch64-apple-darwin/03-compression.png) | [PNG](aarch64-pc-windows-msvc/03-compression.png) | [PNG](x86_64-unknown-linux-gnu/03-compression.png) |
| Protection: a password for the files is missing, and what a ZIP cannot do (175) | [PNG](aarch64-apple-darwin/04-protection.png) | [PNG](aarch64-pc-windows-msvc/04-protection.png) | [PNG](x86_64-unknown-linux-gnu/04-protection.png) |
| Parts: 10 MB for mail (176) | [PNG](aarch64-apple-darwin/05-parts.png) | [PNG](aarch64-pc-windows-msvc/05-parts.png) | [PNG](x86_64-unknown-linux-gnu/05-parts.png) |
| Save: name, folder, afterward and summary (177) | [PNG](aarch64-apple-darwin/06-save.png) | [PNG](aarch64-pc-windows-msvc/06-save.png) | [PNG](x86_64-unknown-linux-gnu/06-save.png) |
| The question about a name that is taken (178) | [PNG](aarch64-apple-darwin/07-name-taken.png) | [PNG](aarch64-pc-windows-msvc/07-name-taken.png) | [PNG](x86_64-unknown-linux-gnu/07-name-taken.png) |
| Save: one gzip file for each item (179) | [PNG](aarch64-apple-darwin/08-each.png) | [PNG](aarch64-pc-windows-msvc/08-each.png) | [PNG](x86_64-unknown-linux-gnu/08-each.png) |
| Parts of a RAR: recovery data and spare parts (180) | [PNG](aarch64-apple-darwin/09-recovery.png) | [PNG](aarch64-pc-windows-msvc/09-recovery.png) | [PNG](x86_64-unknown-linux-gnu/09-recovery.png) |
| Compression of a RAR 4 with Advanced open (181) | [PNG](aarch64-apple-darwin/10-advanced.png) | [PNG](aarch64-pc-windows-msvc/10-advanced.png) | [PNG](x86_64-unknown-linux-gnu/10-advanced.png) |
| Dark, a 7z: Files (182) | [PNG](aarch64-apple-darwin/11-dark-files.png) | [PNG](aarch64-pc-windows-msvc/11-dark-files.png) | [PNG](x86_64-unknown-linux-gnu/11-dark-files.png) |
| Dark, a 7z: Purpose (183) | [PNG](aarch64-apple-darwin/12-dark-purpose.png) | [PNG](aarch64-pc-windows-msvc/12-dark-purpose.png) | [PNG](x86_64-unknown-linux-gnu/12-dark-purpose.png) |
| Dark, a 7z: Compression (184) | [PNG](aarch64-apple-darwin/13-dark-compression.png) | [PNG](aarch64-pc-windows-msvc/13-dark-compression.png) | [PNG](x86_64-unknown-linux-gnu/13-dark-compression.png) |
| Dark, a 7z: Protection, where it is to hide the names and the password is missing (185) | [PNG](aarch64-apple-darwin/14-dark-protection.png) | [PNG](aarch64-pc-windows-msvc/14-dark-protection.png) | [PNG](x86_64-unknown-linux-gnu/14-dark-protection.png) |
| Dark, a 7z: Parts (186) | [PNG](aarch64-apple-darwin/15-dark-parts.png) | [PNG](aarch64-pc-windows-msvc/15-dark-parts.png) | [PNG](x86_64-unknown-linux-gnu/15-dark-parts.png) |
| Dark, a 7z: Save (187) | [PNG](aarch64-apple-darwin/16-dark-save.png) | [PNG](aarch64-pc-windows-msvc/16-dark-save.png) | [PNG](x86_64-unknown-linux-gnu/16-dark-save.png) |

![Purpose on macOS](aarch64-apple-darwin/02-purpose.png)

![Parts on macOS](aarch64-apple-darwin/05-parts.png)

![Parts on Windows](aarch64-pc-windows-msvc/05-parts.png)

![Parts on Linux](x86_64-unknown-linux-gnu/05-parts.png)

## Source and capture

The fixture is the one of the capture run: Agenda.txt, the folder Station Log
and the folder Linked Notes, which the harness writes. The window is a sheet
on macOS and a dialog on Windows. On Linux ArcForge draws it, and the harness
captures it with the frame of the window manager.

The images of macOS and Linux are from the
[run](https://github.com/stokaro/arcforge/actions/runs/52074119817) of commit
`91a13caf1` on the runners of CI, macOS 15 on Apple silicon and Ubuntu 24.04
with Openbox on X11, at 100%. The window did not change after that commit.

The images of Windows are from the
[run](https://github.com/stokaro/arcforge/actions/runs/52090440641) of commit
`47156cb21`, on Windows 11 on ARM64 at 100%.
