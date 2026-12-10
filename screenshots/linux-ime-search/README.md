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
| [02-composition.png](x11/02-composition.png) | `n i h o n n` with `mozc-jp` | AT-SPI reads にほん in the field and all four rows stay. Mozc's suggestion window covers the field ([#687](https://github.com/stokaro/arcforge/issues/687)) |
| [03-candidates.png](x11/03-candidates.png) | Space, Space, Up | The Mozc candidate window has 日本 selected and covers the field line (#687). All four rows stay |
| [04-committed-search.png](x11/04-committed-search.png) | Return | 日本 is committed, the field keeps focus, and only `日本-guide.txt` remains |
| [05-second-composition-outside-field.png](x11/05-second-composition-outside-field.png) | `k a n a` | **Fails:** the field still holds 日本; only Mozc's suggestion window shows かな ([#686](https://github.com/stokaro/arcforge/issues/686)) |
| [05-escape-cancels-composition.png](x11/05-escape-cancels-composition.png) | Escape | Mozc canceled the reading; the focused field holds 日本 |
| [06-escape-leaves-search.png](x11/06-escape-leaves-search.png) | `k a n a`, Return, BackSpace twice, Escape | The second commit arrived as 日本かな without its preedit. After BackSpace restored 日本, Escape left the field with the query and the single row kept |

The X11 replay fails on #686. Everything else in the contract holds on X11.
[gnome/replay.json](gnome/replay.json) and [x11/replay.json](x11/replay.json)
hold each step, the field text and rows after it, and the findings.

## Setup

| Item | GNOME Wayland | Openbox X11 |
| --- | --- | --- |
| Product source | `p1/accessibility` `cfad2ae9`, built from probe `c2af2411` | `p1/accessibility` `cfad2ae9`, built from probe `3976bbc2` |
| Desktop | Ubuntu 24.04.5 x86_64, GNOME Shell 46.0 and Mutter 46.2 nested in Xvfb 21.1.12 | Ubuntu 24.04.5 x86_64, Openbox 3.6.1 on Xvfb 21.1.12 |
| Input method | IBus 1.5.29, ibus-mozc 2.28.4715.102 through GNOME Shell | IBus 1.5.29 over XIM, ibus-mozc 2.28.4715.102 |
| Run | [48565727699](https://github.com/stokaro/arcforge/actions/runs/48565727699), job `gnome-ime` | [48568933965](https://github.com/stokaro/arcforge/actions/runs/48568933965), job `x11-ime` |

The probe commits match `cfad2ae9` in `crates`, `apps`, `vendor` and
`Cargo.lock`, and each `BUILD-INFO.json` reports a clean tree. Both use
`cargo xtask package --target x86_64-unknown-linux-gnu`, a checksum check
before launch, `scripts/run_linux_desktop_replay.sh` and
`scripts/check_linux_ime_search.py`. The window is 1040 × 700 in Light at
scale 1. Each frame is the whole 1600 × 1000 Xvfb screen with the native
window frame. The session script moves the pointer once to a corner before
launch; the replay sends no pointer input.

On main `ae347448` (run
[48559675991](https://github.com/stokaro/arcforge/actions/runs/48559675991))
the reading filtered the rows to none on both desktops, and on X11 the
second composition already failed as in #686. The PNGs are the original
captures, copied unaltered from the artifacts.
