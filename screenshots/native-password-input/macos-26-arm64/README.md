# Japanese input in the macOS password sheet

This replay uses the macOS Apple silicon package from [PR #670 CI](https://github.com/stokaro/arcforge/actions/runs/48766904759),
built from `116db7128d58fe67555ffca33523a2ce26d0dca1`. The native GUI runs
on macOS 26.7.3 (25G342) at 1×. The Mac uses light appearance and the
1024 × 768 captures include system chrome. The [capture job](https://github.com/stokaro/arcforge/actions/runs/49471781750)
uses replay commit `74b33f7317323c4f419d7e20833c96226045893b`.

The synthetic `readme.txt` contains `ArcForge synthetic password input fixture.`
and a trailing newline. Start in New Archive, choose RAR,
and use Options → Password → Encrypt Files. Test the hidden field with
`abc`, reveal the value, and switch to Romaji using the macOS Input menu.
Type the reading for 日本, confirm it, try a second reading with Escape,
then hide a selected candidate with the native checkbox.

| Image | Observed state |
| --- | --- |
| [Hidden text](01-hidden-typing.png) | Three characters appear as bullets. Revealing the field returned `abc`. |
| [Candidate panel](02-japanese-candidates.png) | Japanese Romaji offers the synthetic password 日本. |
| [First Return](03-first-return-underlined.png) | The panel closes and 日本 is still underlined. |
| [Second Return](04-second-return-committed.png) | The underline is gone and the password sheet remains open. |
| [Escape](05-escape-preserved-password.png) | The pending second reading is gone. The first 日本 remains. |
| [Hide during composition](06-hide-during-composition.png) | The sheet stays open and the password is hidden. |
| [Reveal](07-toggle-retained-candidate.png) | AppKit committed the pending candidate, retaining 日本日本. |
| [Matching passwords](08-matching-passwords.png) | Both fields contain only 日本, “The passwords match.” appears, and OK is enabled. |

The packaged CLI verified the resulting RAR with the synthetic password.
A fresh ArcForge process reopened the archive and verified the member CRC32
when the password unlocked the preview. The input file and the archive
retained their original bytes after their respective operations.

| Image | Observed state |
| --- | --- |
| [Created archive](09-encrypted-archive-created.png) | ArcForge opens the resulting Locked.rar. |
| [Reopened preview](10-reopened-verified-preview.png) | The preview displays the original text and “43 bytes · CRC32 verified.” |

See the [replay report](replay.json) for the product and driver commits and
native observations.
