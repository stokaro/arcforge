# Japanese input in the Windows password dialog

The [native replay](https://github.com/stokaro/arcforge/actions/runs/49480153531)
uses Windows Server 2025 Datacenter 24H2 (26100.33828) x64, with the Microsoft
Japanese IME. It runs on an isolated 1024 × 768 CI desktop in Light appearance.
The images retain the desktop pixels and the native dialog and window frames.

The ZIP package comes from
[PR #670 CI](https://github.com/stokaro/arcforge/actions/runs/48766904759),
source `116db7128d58fe67555ffca33523a2ce26d0dca1`. Its checksum and
`BUILD-INFO.json` were verified before launch. The driver is
`7de5db643435de802d8930e90d9aeda3f15a8bbf`.

The synthetic `readme.txt` contains `ArcForge synthetic password input fixture.`
and a trailing newline. In New Archive, add that file, choose RAR, then choose
Options → Password → Encrypt Files.

| Image | Observed state |
| --- | --- |
| [Hidden field](01-hidden-ascii.png) | Three ASCII keystrokes appear as bullets. Revealing the field returned `abc`. |
| [Japanese candidate](02-japanese-candidate.png) | Microsoft IME offers 日本 as marked text in the revealed field. |
| [After one Return](03-return-1.png) | 日本 is committed, the underline clears, and the dialog stays open. |
| [Before Escape](04-before-escape.png), [first Escape](04-escape-1.png), and [second Escape](04-escape-2.png) | The first Escape dismisses the prediction list. The second clears the pending にほん and leaves the committed 日本. |
| [Before hiding](05-reading-before-hide.png), [hidden](06-hidden.png), and [revealed again](07-revealed.png) | The prediction list overlaps the checkbox caption. Clicking the visible checkbox hides the field. Revealing it shows 日本にほん, with the first 日本 intact. |
| [Matching passwords](08-passwords-match.png) | Both fields contain only 日本. The match hint appears, and OK is enabled. |
| [Created archive](09-created.png) and [reopened preview](10-reopened-preview.png) | ArcForge creates the encrypted archive. A fresh process accepts the same password and displays the original text with a verified CRC32. |

The replay checks that creation preserves the input file and that unlocking
preserves the archive. The [machine report](replay.json) records the package,
driver, desktop, key counts, and verified source preservation.
