# Decision: inspect macOS metadata stored in an archive

Status: decided and implemented, 2026-12-06. Issue: #554, on the shared
recognition and association of #553. Contracts:
[macOS metadata in archives](../apple-double.md),
[design reference](../reference/betterzip-6.md#macos-metadata-in-the-inspector--2026-12-06).

The owner asked for the interaction to be designed, with three designs
compared before one is chosen. This page records the comparison, the
choice and its fit with the File, Info, Hex and detached preview workflow.
The mockups below are design work drawn in text, not captures of the
running application; the captures are listed under
[evidence](#evidence).

## Tasks and sizes used for the comparison

Every design was walked through the same archive, the `ditto` ZIP of
[the fixtures](../apple-double.md#fixtures) (`Notes/a.txt` with Finder
info and an extended attribute, `Notes/b.txt` with a resource fork,
`Notes/Sub/d.txt` with Finder tags and a download source, folders with
their own metadata, all under `__MACOSX`), plus an orphan `._lonely` and an
ambiguous pair, at the inspector's default width (a third of a 1280-point
window) and its narrowest width (280 points):

1. Does `a.txt` carry macOS metadata, and what? (A user who has never
   heard of `._` files.)
2. What is `__MACOSX/Notes/._a.txt`? (A user who found the row.)
3. Which tags and download source does `d.txt` have, as text to copy?
4. Save the 8 bytes of `b.txt`'s resource fork to a file.
5. What is `._lonely`, which describes nothing in the archive?
6. Two `._a.txt` files describe `a.txt`: which applies?
7. A 16 MiB resource fork in a solid RAR: look at it without waiting for
   it on every selection.

## The three designs

| | A. The `._` file | B. The described item | C. Hybrid |
| --- | --- | --- | --- |
| Task 1 | Fails without knowing the convention: nothing on `a.txt` says it has metadata | A section on `a.txt` | A section on `a.txt` |
| Task 2 | Its decoded contents | The row stays a plain file; Kind says "Plain text" | The same section, headed **Metadata for “a.txt”**, with Show “a.txt” |
| Tasks 3, 4 | Possible once the file is found | Possible | Possible from either |
| Task 5, orphan | Natural | Nowhere to show it: there is no item | On the `._` file: **No matching item** |
| Task 6, ambiguous | Each file alone; the conflict is invisible | Two sources on one item, or one chosen arbitrarily | Both: the item lists both sources and says neither is applied; each file says which other file competes |
| Task 7, large values | One place to load | Loads whenever the item is selected | One loader, keyed by the `._` file, for both entry points |
| Provenance | Exact | Hidden unless added | A source line on the item, a target line on the file |
| Risk | Discovery | Orphans and ambiguity have no home; values look applied to the item | Two entry points could drift apart |

A fails task 1, the most common one. B fails tasks 5 and 6 and, worse,
presents metadata stored in an archive as if it were a property of the
item, which the issue forbids. C keeps the strengths of both; its risk,
two drifting views, is removed by building both from one core result
(`inspect_apple_double`) and one UI function that draws it, so both entry
points show the same groups, values and source identity by construction.

## Decision: hybrid, one presentation with two entry points

**On a file or folder** that an AppleDouble file describes, the inspector
shows a **macOS Metadata** disclosure under the property card, above
"Filename and archive metadata", open by default; once closed, it stays
closed for the next item until it is opened again. It first says where the metadata is stored: "Stored in the
archive in `__MACOSX/Notes/._a.txt`" with **Show AppleDouble File**. Then a
summary line says what is stored (for example "Finder info · 2 attributes ·
Resource fork 8 bytes"), followed by the groups below. The File tab keeps
up to 30% of its height for the section, so its heading, source and summary
show without scrolling at the default window size; the preview shrinks
toward its floor to make room, and a longer section scrolls with the tab.

**On the `._` file**, the Kind is **AppleDouble file**, and the extension's
kind only when its bytes turn out not to be AppleDouble. An earlier version
said **macOS metadata (AppleDouble)** once the bytes were verified. The
native captures showed why that was wrong: the Kind of the selected file
changed while its unread siblings kept the old one, the longer label was cut
off in the Kind column, and a sort by Kind moved the row. Finder never
changes a Kind when an item is selected, and the File tab already says what
the bytes hold. The File tab, which for
any other file previews its content, shows the same groups under the
heading **Metadata for “a.txt”** with **Show “a.txt”**; an orphan says
**No matching item**, an ambiguous one names the other files. The Hex tab
and the detached preview keep showing the complete raw file, unchanged.

The groups, in this order, each a quiet list of name and value:

- **Finder Info**: Type, Creator (or the window of a folder), Label, Flags
  by name with unknown bits as "other bits 0x…", Location, Extended
  flags, Put-away folder; each field's exact bytes in its tooltip and
  in Copy. All zero says "Nothing set".
- **Extended Attributes**: one row per attribute with its exact name, its
  form (Text, Property list, Binary) and size. Disclosing a row shows the
  value: selectable text; a property list as an indented tree; bytes as hex
  rows. Known names add their meaning in words: Finder tags with colors,
  where a download came from, the quarantine record, the last-opened
  date. An attribute extraction never sets (quarantine, ACLs, system
  attributes) says so, and stays inspectable.
- **Resource Fork**: its size, and its bytes as hex.
- **Other records** and **Problems**: what the member holds that macOS
  keeps no attribute for, and what could not be read. A member that
  extraction treats as an ordinary file says why, while everything that
  can be read is still shown.

Every value row has a context menu with **Copy Name**, **Copy Value**
(text, the tree as text or the hex) and **Export Value…**, which writes the
value's original bytes to a file chosen in the native save panel. The
heading says the metadata is **stored in the archive**; nothing in the
section implies that it is set on a file on disk, and it is the same under
Apply to Files, Keep as ._ Files and Leave Out.

Selection rules:

- One selected item: its metadata. Several selected: "Select one item to
  see its macOS metadata." No selection: the archive overview, unchanged.
- Show AppleDouble File and Show “a.txt” select the other row, opening its
  folder and clearing a search that hides it; the inspector follows the
  selection, so the return path is the same button on the other side.
- The `._` rows stay in the list. Hiding or grouping them would be a
  separate decision; nothing hides them because of the extraction choice.

## Reading, states and large values

The `._` file is read through the archive's normal session, on a thread of
its own, never the item it describes. A file of at most 1 MiB that an
automatic preview could read within its budget is read when it is
selected, or when its item is; a larger one, or one behind a large solid
prefix, shows **Read Metadata**, which reads it with progress and Cancel,
under no size limit beyond the 32 MiB that makes a `._` file metadata at
all. What was read stays for the open document; a selection that changes
while a read runs, or a file operation that starts, cancels it, and a
result for another document or generation is dropped. A read that
finished stays valid for its file.

| State | Shown |
| --- | --- |
| No `._` file names the item | No section |
| Not read yet, too large for an automatic read | The summary from the listing, if any, why it waits, and Read Metadata |
| Reading | Progress, or the solid data decoded before it, and Cancel |
| Canceled | "Reading was canceled." and Read Metadata |
| Encrypted, no password | "Encrypted." and Enter Password…, which reads it once the archive is unlocked |
| Too large (over 32 MiB) | "Larger than 32 MiB, more than macOS metadata takes, so it is an ordinary file."; the Hex tab still reads it |
| Damaged or not only metadata | Everything readable, the problems, and why extraction treats it as a file |
| Read failed | "The metadata could not be read.", the reason, and Try Again |
| Not AppleDouble | "Its data is not AppleDouble, so it is an ordinary file."; Kind and preview from its extension |
| Orphan | No matching item |
| Ambiguous | The competing files, and that none is applied |

Values are shown whole up to 64 KiB of text or 4 KiB of hex; past that, the
view pages through the rest, 64 KiB of text or 4 KiB of hex at a time, with
Previous and Next and the range it shows. A property list tree shows at
most 2,000 values and says when more follow; Copy Value copies all of
them. The complete value is always one Export away.

## Mockups (design work, not runtime evidence)

Normal width, `a.txt` selected, File tab:

```text
┌──────────────────────────────────────────────┐
│               [ text preview ]               │
│  a.txt                                       │
│  Path        Notes                           │
│  Kind        Plain text                      │
│  Size        6 bytes                         │
│  …                                           │
│  ▾ macOS Metadata                            │ ← disclosure, open by default
│    Stored in the archive in                  │ ← provenance first
│    __MACOSX/Notes/._a.txt                    │
│    [Show AppleDouble File]                   │ ← keyboard focusable
│    Finder info · 2 attributes                │ ← summary, in view
│    FINDER INFO                               │
│    Type        “TEXT”                        │
│    Creator     “ttxt”                        │
│    Label       None                          │
│    EXTENDED ATTRIBUTES                       │
│    ▸ com.example.note       Text · 14 bytes  │
│    ▸ com.apple.provenance   Binary · 11 bytes│ ← "not set by extraction"
│  ▸ Filename and archive metadata             │
└──────────────────────────────────────────────┘
```

Narrowest width, `__MACOSX/Notes/Sub/._d.txt` selected: names above
values, sizes on the second line, the meaning wraps.

```text
┌─────────────────────────┐
│ Metadata for “d.txt”    │
│ [Show “d.txt”]          │
│ EXTENDED ATTRIBUTES     │
│ ▾ com.apple.metadata:   │
│   _kMDItemUserTags      │
│   Property list · 52 B  │
│   Tags: Red (Red), Work │
│   ▾ Array (2)           │
│       “Red⏎6”           │
│       “Work”            │
│ ▸ com.apple.metadata:   │
│   kMDItemWhereFroms     │
└─────────────────────────┘
```

Orphan, `._lonely` selected:

```text
│ Metadata for “lonely”                 │
│ No matching item: nothing named       │
│ “Notes/lonely” is in the archive.     │
│ EXTENDED ATTRIBUTES                   │
│ ▸ com.example.x            Text · 1 B │
```

## Fit with the existing workspace

- **File, Info and Hex tabs** (Windows, Linux and macOS with the native
  toolbar): the item's section is in the File tab's overview, where its
  properties are; the `._` file's File tab shows the decoded metadata and
  Hex the raw file. The Info tab stays about the archive.
- **macOS without tabs**: the section is in the Info pane above the
  preview; the preview pane shows the `._` file's bytes as for any file.
- **Detached preview**: unchanged; it shows the raw file.
- No new permanent tab and no new window: a tab would hold nothing for most
  rows, and a window would separate the values from the selection they
  belong to. The value view pages inside the disclosure instead.
- Every control is egui inside the inspector, where the platform has no
  native equivalent for an inspector's contents; the save panel for Export
  Value… is the platform's own.

## Evidence

Core tests check the decoded values, their byte ranges and exact export
bytes; UI tests check the entry points, reveal, selection changes, loading,
cancellation and locked and damaged members, and that the heading and
summary are in view at the capture's window size. Native capture scenes 101
to 104 ([native captures](../native-captures.md)) take the item, the
narrowest dark layout, the `._` file and the orphan on macOS, Windows and
Linux in CI; the galleries are committed from those runs.
