# Linux archive preview study

[Decision and shipping limits](../../docs/decisions/linux-archive-preview.md) ·
[Build, inputs and replay](../../research/linux-preview/README.md)

![A real ZIP listing in Sushi over Files on Wayland](sushi-wayland/01-nested.png)

The prototype shows a nested archive inside the preview service. It remains
outside the product. Compare the [ordinary JAR card](sushi-x11/18-jar-first.png)
with the [same file after previewing a ZIP](sushi-x11/19-jar-after-zip.png)
to see the conflict that prevents distribution.

## What was recorded

All frames are unedited PNGs of running applications in isolated Ubuntu 26.10
ARM64 sessions on December 16, 2026. The synthetic ZIPs use the
[fixture generator](../../research/linux-preview/test_preview.py) and the
[KIO comparison](../../research/linux-preview/kio_probe.py). The study sources
at `ea9d3db09f7c56319e4ff766a254600fa766b1f2` match the captured files.
The build used `cargo build --locked -p arcforge-core --example linux_archive_preview`
with dev debug information disabled. The Rust reader is unchanged since
`2035bb23370ff232f2e6b32f1f05a1d3266e966c`. The GNOME host used
Files 51.0.1, Sushi 51.0, GTK 4.24.1, libadwaita 1.10.0 and GJS 1.90.0.

**Wayland.** These are 1280 × 900 full desktop captures at 1×, including
window decorations, in KWin 6.7.5 and Plasma 6.7.5 nested on Xvfb with software
rendering. Files ran with `DISPLAY` unset. Space activated Sushi, which
reported a Wayland parent handle. The dark GTK preview above shows both
expanded folders, one hidden record and duplicate rows #2 and #5.
AT-SPI invoked both disclosures and found Report.pdf and #5. A separate
Mutter 51.0 headless Wayland session with X11 disabled confirmed both
disclosures through the service. No frame or GNOME Shell shortcut result
is attributed to that second session.

**X11.** The light GTK frames below include the Sushi client-side header
captured with `import -window` on Xvfb 21.1.24, Openbox 3.6.1, 1280 × 900,
96 dpi at 1×. Frames 01–13 are 956 × 634. Frames 14, 15 and 17 are 650 × 506,
16 and 18 are 410 × 476, and 19 is 340 × 294. Host sizes, the system clock,
the stock timestamp and hover controls can vary. The automated replay
used Space and Right in Files and the native ShowFile call for individual
test cases.

| Frame | Action and visible result |
| --- | --- |
| [01](sushi-x11/01-folders.png) | Open the selected ZIP with Space. Three root rows are visible, with six stored entries and one hidden. |
| [02](sushi-x11/02-nested.png) | Expand Plans and Archive, select the second Tuesday, then turn on Show hidden. Entry #5 stays selected. |
| [03](sushi-x11/03-next.png) | Press Right in Files. Two.zip replaces the old list with a February folder. |
| [04](sushi-x11/04-names.png) | Open Names.zip. Two invalid paths stay at the root. The line break and direction override render as escapes. |
| [05](sushi-x11/05-encrypted-flag.png) | Set the encryption bit in a synthetic record. The row reads Encrypted file. |
| [06](sushi-x11/06-unknown-codec.png) | Set the method to an unsupported value. Metadata remains visible. The footer limits the claim to listing. |
| [07](sushi-x11/07-partial.png) | Open 260 records. The header reports a partial list of 256. |
| [08](sushi-x11/08-empty.png) | Open the valid zero-entry ZIP. The window says Empty archive. |
| [09](sushi-x11/09-damaged.png) | Truncate the directory trailer. The window reports a damaged index. |
| [10](sushi-x11/10-too-many.png) | Open 2,049 entries. The index limit stops the request. |
| [11](sushi-x11/11-changed.png) | Replace the selected source. Old rows disappear and the viewer asks to reopen. |
| [12](sushi-x11/12-byte-path.png) | Offer two files whose display names can look identical. The unrepresentable byte selects Only this file.txt. |
| [13](sushi-x11/13-lookalikes.png) | Open two identical labels and a third containing a literal number. Entry remains a separate column. |
| [14](sushi-x11/14-loading.png) | Delay the worker in the timeout case. The loading state is visible before a reply. |
| [15](sushi-x11/15-timeout.png) | Leave the same delayed request open. The time limit replaces the loading state with a reason. |
| [16](sushi-x11/16-stock.png) | Before adding the study, press Space on the same ZIP. The regular card appears. |
| [17](sushi-x11/17-explicit-handler.png) | Install the control renderer alongside the study. Its explicit ZIP mapping wins. |
| [18](sushi-x11/18-jar-first.png) | Open the text-only JAR first. The regular card says Java archive. |
| [19](sushi-x11/19-jar-after-zip.png) | Open that JAR after a ZIP in the same service. The study declines it, displacing the regular card. |

The ordinary ZIP card after removal was byte-identical to frame 16. The
default ZIP handler stayed `org.gnome.Nautilus.desktop` throughout. The
[session observations](observations.txt) include four separate checks that
the delayed child exited. Only the timeout case supplies the loading frames.

## Dolphin baseline

| Breeze Light, Dolphin 26.08.1 | Result |
| --- | --- |
| [Normal source](dolphin-wayland/01-normal.png) | Open the stock `zip:` URL at Plans. Both text files and the Archive folder are accessible. |
| [Repeated name](dolphin-wayland/02-duplicate.png) | Change Holiday.txt to a second Tuesday.txt. The stock worker refuses the archive. |

Dolphin ran on Wayland with Qt 6.11.2, KIO 6.29.0, kio-extras 26.08.1 and
KArchive 6.29.0. No ArcForge worker was installed. The original CLI from
`6f7ea958212e4592fc1da0a10409274ef26a9964` listed both records. Three
fresh D-Bus sessions gave identical [KIO results](kio.jsonl) when checked
against the Rust example. The comparison uses zero-based record indexes.

## Visual review

The native header, disclosure arrows, selection and entry numbers remain
distinct at the two recorded expanded widths. The entry number is separate
from the name, so a literal number cannot impersonate the selected record.
The light header labels and footer are faint. There are small stray marks
beside the count in frame 03. The compact error page keeps its reason visible
even in frame 19. Long names and smaller widths still need a layout pass
before any distribution. These frames cover the research window and stock file
managers only. They do not measure screen reader speech, HiDPI layouts,
the ArcForge Inspector, another CPU or another operating system.
