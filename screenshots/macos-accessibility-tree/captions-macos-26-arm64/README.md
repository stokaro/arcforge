# VoiceOver captions at High and Low verbosity

These images show the packaged ArcForge application on the macOS 26.7.3
(25G342) hosted Apple silicon desktop, VirtualMac2,1. The desktop capture is
1024 × 768 at 1×. ArcForge uses Light appearance and a 900 × 660 window.
The reference package is the verified DMG from
[PR #670 CI](https://github.com/stokaro/arcforge/actions/runs/48766904759),
source `116db7128d58fe67555ffca33523a2ce26d0dca1`. The
[High-verbosity capture run](https://github.com/stokaro/arcforge/actions/runs/49468881779)
uses replay source `65308ec571393ed3f7783f7687483a7911562a9c`. The
[Low-verbosity capture run](https://github.com/stokaro/arcforge/actions/runs/49473037837)
uses replay source `38970f27ba0130e712b253cdabcdabb031ad5751`.

The synthetic ZIP contains `readme.txt` and a 31,457,280-byte `large.txt`.
With VoiceOver and its caption panel on, select the readme, open the
Information tab, and open the checksum pop-up with VO-Space. Choose SHA-256,
then return to Overview. Before each of three trials, select the readme and
then the large file again. Route the VoiceOver cursor to **Load Full Preview**,
activate it with VO-Space, and leave the input idle.

| Image | Observed state |
| --- | --- |
| [CRC32 button caption](01-crc32-caption.png) | VoiceOver identifies CRC32 and the checksum pop-up. |
| [Checked native menu](02-crc32-checked-menu.png) | CRC32 has the check mark and SHA-256 is available. |
| [SHA-256 selected](03-sha256-caption.png) | The checksum changes to SHA-256. |
| [First preview result](04-preview-first-caption.png) | The caption displays “Previewed 31457280 bytes · CRC32 verified.” |
| [First preview follow-up](05-preview-first-caption-replaced.png) | “Inspector, group” replaces the full caption about 0.17 seconds later. |
| [Second preview result](06-preview-second-caption.png) | The entire preview result appears after “Inspector, group.” |
| [Third preview result](07-preview-third-caption.png) | The entire preview result appears after “Inspector, group.” |
| [Low verbosity setting](08-low-utility-confirmed.png) | VoiceOver Utility confirms the switch from High to Low. |
| [CRC32 at Low](09-low-crc32-caption.png) | The caption retains the current CRC32 value and the name Checksum algorithm. |
| [SHA-256 at Low](10-low-sha256-caption.png) | The caption retains the new SHA-256 value. |
| [Low preview trial 1](11-low-preview-1.png) | The full CRC32-verified caption appears after VO-Space. |
| [Low preview trial 2](12-low-preview-2.png) | The full CRC32-verified caption appears after VO-Space. |
| [Low preview trial 3](13-low-preview-3.png) | The full CRC32-verified caption appears after VO-Space. |
| [Window Spots rotor](14-low-window-spots-rotor.png) | The list shows the toolbar, path list, search field and verified-preview group. Right Arrow left this list visible across ten captures. |

The recordings contain screen video and captions. Audio completion was not
measured. Braille was not tested.
