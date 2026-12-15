# Japanese input in the GNOME password dialog

The [native replay](https://github.com/stokaro/arcforge/actions/runs/49476992706)
uses Ubuntu 24.04.5 x64, GNOME Shell 46.0 on Wayland, GTK 4.14.5, and
IBus Mozc 2.28.4715.102. ArcForge uses Light appearance and a configured
1100 × 640 window. The 1600 × 1000 desktop captures include the system chrome
and a 1440 × 900 GNOME display at 1×.

The main app and CLI are the checksum-verified Linux package from
[PR #670 CI](https://github.com/stokaro/arcforge/actions/runs/48766904759),
source `116db7128d58fe67555ffca33523a2ce26d0dca1`. The replay rebuilt and
installed only the GTK alert helper from
`3e5529d4b95ae6b777d35f24f19001889c20e767`. The helper's source matches the
password change in the PR. Before running the native replay, CI ran
`cargo clippy --locked -p arcforge-alert-gtk --all-targets -- -D warnings`,
`cargo test --locked -p arcforge-alert-gtk` and
`cargo build --locked -p arcforge-alert-gtk`.

The synthetic `readme.txt` contains `Password input method test file.` and
a trailing newline. In New Archive, choose the input through the native
Open dialog, set the format to RAR, then choose Options → Password →
Encrypt Files.

| Image | Observed state |
| --- | --- |
| [Hidden field](01-hidden.png) and [revealed value](peek-revealed.png) | The protected field takes three ASCII keys. Revealing it shows `abc`. |
| [Mozc candidate](02-candidate.png) | Mozc is active in the deliberately revealed field. 日本 is underlined as marked text. |
| [After one Return](03-return-1.png) | The underline is gone, 日本 remains, and the password dialog stays open. |
| [Before Escape](04-before-escape.png) and [after Escape](04-after-escape.png) | Escape removes the marked にほん and leaves the first 日本. |
| [Before hiding](05-before-hide.png), [hidden](05-hidden-during-composition.png), and [revealed again](05-revealed-after-composition.png) | Hiding the field commits the pending hiragana reading. Revealing shows 日本にほん with the earlier text intact. |
| [Hidden input restored](05-rehidden-ascii.png) | The hidden field switches to the US keyboard and accepts three more ASCII keystrokes while preserving the previous text. |
| [Matching passwords](06-passwords-match.png) | Both fields contain only 日本. The match hint appears and OK is enabled. |
| [Created archive](07-created.png) and [reopened preview](08-unlocked-preview.png) | The CLI verifies the encrypted archive. A new ArcForge process accepts the same password and displays the original text with a verified CRC32. |

The replay checks that creation preserves the input file and that unlocking
preserves the archive. The [machine report](replay.json) has the original
capture inventory, including intermediate tooltip frames retained in the CI
artifact. The states listed above were also reviewed in the original PNGs.
