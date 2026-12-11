# Input methods in archive Search on Linux

The replays open `Input methods.zip`, press Ctrl+F and compose search text
through IBus with XTEST keys only. AT-SPI reads the search field text, its
focus and the archive rows after each step. The fixture holds
`日本-guide.txt`, `café-menu.txt`, `cafe-plain.txt` and `notes.txt`.

The contract from #675: an uncommitted reading or candidate does not filter
the rows; Return confirms the candidate and the field keeps focus; Escape
during a composition cancels only the composition; a second Escape leaves the
field and keeps the query.

## GNOME Shell Wayland: IBus Mozc

GNOME Shell starts IBus and selects Mozc from its input sources. ArcForge
receives the composition through `zwp_text_input_v3`.

| Frame | Keys | Observed |
| --- | --- | --- |
| [02-composition.png](gnome/02-composition.png) | `n i h o n n` | The underlined reading にほん is in the field and the shell's suggestion list is below it. All four rows stay |
| [03-candidates.png](gnome/03-candidates.png) | Space, Space, Up | The shell's candidate window lists 19 candidates with 日本 selected. All four rows stay |
| [04-committed-search.png](gnome/04-committed-search.png) | Return | 日本 is committed, the field keeps focus, and only `日本-guide.txt` remains |
| [05-escape-cancels-composition.png](gnome/05-escape-cancels-composition.png) | `k a n a`, Escape | The field showed 日本かな with かな composing, and the filter kept only `日本-guide.txt`. Escape restored 日本 in the focused field. The frame is byte-identical to 04 |
| [06-escape-leaves-search.png](gnome/06-escape-leaves-search.png) | Escape | The field lost focus; the query and the single row stay |

The client trace holds 297 `preedit_string` events and one `commit_string("日本")`.
No step changed the window title, opened or closed a window, or changed the
archive on disk.

## Openbox X11: dead keys and IBus Mozc

The session sets the `us intl` keymap and runs `ibus-daemon --xim`; ArcForge
uses XIM through `XMODIFIERS=@im=ibus`.

| Frame | Keys | Observed |
| --- | --- | --- |
| [01-dead-key-search.png](x11/01-dead-key-search.png) | `c a f`, dead acute, `e` with the IBus `xkb:us:intl:eng` engine | After the dead key the field read `caf´`; `e` composed café and only `café-menu.txt` remains |
| [02-composition.png](x11/02-composition.png) | `n i h o n n` with `mozc-jp` | The underlined reading にほん is in the field and Mozc's suggestion window opens below it ([#687](https://github.com/stokaro/arcforge/issues/687)). All four rows stay |
| [03-candidates.png](x11/03-candidates.png) | Space, Space, Up | The candidate window lists 日本 selected, below the field. All four rows stay |
| [04-committed-search.png](x11/04-committed-search.png) | Return | 日本 is committed, the field keeps focus, and only `日本-guide.txt` remains |
| [05-first-escape-keeps-reading.png](x11/05-first-escape-keeps-reading.png) | `k a n a`, Escape | The reading かな appeared after 日本 in the field ([#686](https://github.com/stokaro/arcforge/issues/686)) and the rows stayed filtered by 日本. Escape closed Mozc's suggestion window and kept the reading, as the GTK reference does |
| [05-escape-cancels-composition.png](x11/05-escape-cancels-composition.png) | Escape | The reading is canceled: the focused field holds 日本, with no U+001B, and only `日本-guide.txt` remains ([#694](https://github.com/stokaro/arcforge/issues/694)) |
| [05-third-composition.png](x11/05-third-composition.png) | `k a n a` | A new reading after the cancel reaches the field as 日本かな (#686). Escape twice cancels it again |
| [06-escape-leaves-search.png](x11/06-escape-leaves-search.png) | Escape | The field lost focus; the query 日本 and the single row stay |

AT-SPI and X window geometry put the field at 841,230 (360 × 28). The
suggestion window was at 841,256 (82 × 94) and the candidate window at
822,256 (183 × 234), both opening under the field text.

The GTK reference sends the same Mozc keys to a GTK 3 entry
(`scripts/linux_ime_reference_entry.py`) in the same IBus session. It runs
once with `GTK_IM_MODULE=xim`, which is ArcForge's path, and once with
`GTK_IM_MODULE=ibus`. It reads the preedit and the text from GTK's signals.
[native-reference.json](x11/native-reference.json) and the frames in
[reference/](x11/reference/) record each step:

| Step | ArcForge | GTK, XIM | GTK, IBus module |
| --- | --- | --- | --- |
| `k a n a` | 日本 + preedit かな | 日本 + preedit かな | 日本 + preedit かな |
| first Escape | 日本 + preedit かな | 日本 + preedit かな | 日本 |
| second Escape | 日本 | 日本 | 日本 |
| `k a n a`, BackSpace, BackSpace | not replayed | 日本 + preedit か | 日本 |

`scripts/linux_xim_record.py` recorded the XIM messages of both XIM clients
with the X RECORD extension (`checks.xim_sequence` in
[replay.json](x11/replay.json) and `modules.xim.xim_sequence` in
native-reference.json). Mozc consumes the first Escape and returns the second
one unhandled. ArcForge then sends `RESET_IC`, and ibus-x11 answers with an
empty `PREEDIT_DRAW` and `PREEDIT_DONE`, as it does for the GTK entry. The
next reading starts with a new `PREEDIT_START`.

Over XIM, deleting the last reading character with BackSpace leaves it on
screen: Mozc consumes the key, and ibus-x11 sends no preedit update. The GTK
XIM entry keeps か the same way. ArcForge kept 日本か in run
[48592409911](https://github.com/stokaro/arcforge/actions/runs/48592409911).
That is input method behavior, so the replay cancels its third reading with
Escape.

Earlier product states on X11:

- `0d61e398`, run [48695649146](https://github.com/stokaro/arcforge/actions/runs/48695649146), `2d9f65c1`, run [48687694496](https://github.com/stokaro/arcforge/actions/runs/48687694496), `c1596745`, run [48675516037](https://github.com/stokaro/arcforge/actions/runs/48675516037), `ac84fd7c`, run [48600309142](https://github.com/stokaro/arcforge/actions/runs/48600309142), and `ed1f4332`, run [48594795624](https://github.com/stokaro/arcforge/actions/runs/48594795624): the same result as `e1087158`, with no border around the focused field ([#740](https://github.com/stokaro/arcforge/issues/740)).
- `069f45cc`, run [48583955041](https://github.com/stokaro/arcforge/actions/runs/48583955041): the second Escape left 日本かな because nothing reset the input context.
- `1103b5ff`, run [48578252308](https://github.com/stokaro/arcforge/actions/runs/48578252308): winit committed the returned Escape as text, and the field read 日本 followed by U+001B.

The X11 replay passes. The reading and the candidate do not filter the rows
(#675), later readings reach the field (#686), the input method windows stay
off the field text (#687), and Escape cancels a reading as the GTK XIM entry
does (#694). [gnome/replay.json](gnome/replay.json) and
[x11/replay.json](x11/replay.json) hold each step, the field text and rows
after it, and the findings.

## Setup

| Item | GNOME Wayland | Openbox X11 |
| --- | --- | --- |
| Product source | `p1/accessibility` `cfad2ae9`, built from probe `c2af2411` | `feat/p1-closeout` `e1087158`, built from probe `3cce5ec6` |
| Desktop | Ubuntu 24.04.5 x86_64, GNOME Shell 46.0 and Mutter 46.2 nested in Xvfb 21.1.12 | Ubuntu 24.04.5 x86_64, Openbox 3.6.1 on Xvfb 21.1.12 |
| Input method | IBus 1.5.29, ibus-mozc 2.28.4715.102 through GNOME Shell | IBus 1.5.29 over XIM, ibus-mozc 2.28.4715.102; GTK 3 reference entry from Ubuntu 24.04 |
| Run | [48565727699](https://github.com/stokaro/arcforge/actions/runs/48565727699), job `gnome-ime` | [48707245878](https://github.com/stokaro/arcforge/actions/runs/48707245878), job `x11-ime` |

Each probe commit matches its product commit in `crates`, `apps`, `vendor`
and `Cargo.lock` (and `Cargo.toml` for `e1087158`), and each
`BUILD-INFO.json` reports a clean tree. Both use
`cargo xtask package --target x86_64-unknown-linux-gnu`, a checksum check
before launch, `scripts/run_linux_desktop_replay.sh` and
`scripts/check_linux_ime_search.py`. The window is 1040 × 700 in Light at
scale 1. Each frame is the whole 1600 × 1000 Xvfb screen with the native
window frame. The session script moves the pointer once to a corner before
launch; the replay sends no pointer input.

On main `ae347448` (run
[48559675991](https://github.com/stokaro/arcforge/actions/runs/48559675991))
the reading filtered the rows to none on both desktops, and on X11 the
second composition already failed as in #686. On `cfad2ae9` (X11 run
[48568933965](https://github.com/stokaro/arcforge/actions/runs/48568933965))
the second reading still stayed in Mozc's window (#686) and the Mozc windows
covered the field (#687). The PNGs are the original
captures, copied unaltered from the artifacts.
