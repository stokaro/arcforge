# Stokaro ArcForge for Linux

**325 states · 14 chapters · 8 storyboards · 2 control sheets**

[Compare commands](Commands.md) · [Acceptance plan](Acceptance.md) · [Check the inventory](verify.py) · [macOS design](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/README.md) · [Windows design](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/README.md) · [Credits](NOTICES.md)

The design goal is to complete the same archive work on Linux with the same control over data and results. ArcForge uses one consistent workspace. The shell, file chooser, accessibility service, credential store and file manager can vary. Availability follows capabilities of the installed package and current session. Treat the pictured window frames and external applications as context. Use the actual host implementations.

These PNGs are design studies. They contain existing behavior, proposed refinements and explicit failure cases. For evidence of a working build, use [the repository captures](../../../screenshots/README.md) and actual test results. No parity claim follows from a matching screen or menu count.

![B02 · A selected image, archive outline and File inspector](B02.png)

## Review a workflow

The same letter generally indicates related work across desktops. State numbers can differ. The Linux L chapter covers integration failures and the Mac L chapter covers distribution.

| Linux chapter | Count | Jump to a group | Related designs |
| --- | ---: | --- | --- |
| [A · Open, collect and recover](A.md) | 20 | [Empty window, Drop Bar and collection](A.md#a01) · [Choose, drop and unlock](A.md#a05) · [Missing, partial and ambiguous input](A.md#a10) · [Relocate, authorize or recover](A.md#a14) · [Paths, resource limits and recent archives](A.md#a18) | [Mac](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md) · [Windows](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md) |
| [B · Browse, search and select](B.md) | 26 | [Overview and five views](B.md#b01) · [Columns, selection and independent search](B.md#b08) · [Sidebar, commands, context and filters](B.md#b13) · [Sort, Inspector and Plasma menu placement](B.md#b19) · [History, results and large icons](B.md#b24) | [Mac](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md) · [Windows](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md) |
| [C · Inspect and preview files](C.md) | 29 | [Properties and verified digests](C.md#c01) · [Bytes, text and documents](C.md#c04) · [Read budgets, image preview and full screen](C.md#c08) · [Paged, partial and obsolete previews](C.md#c12) · [Open With, disclosure, names and folders](C.md#c17) · [PDF, Markdown and large-document proposal](C.md#c21) · [Fallback, deferred companions and keyboard entry](C.md#c27) | [Mac](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md) · [Windows](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md) |
| [D · Plan extraction](D.md) | 31 | [Scope, destination and expansion](D.md#d01) · [Resolve names before writing](D.md#d06) · [Empty input, presets, large plans and filters](D.md#d11) · [Metadata, shared folders and after-actions](D.md#d16) · [Source protection and collision policy](D.md#d21) · [Preset entry, output limits and restoration](D.md#d25) · [Access grants, local mappings and links](D.md#d29) | [Mac](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md) · [Windows](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md) |
| [E · Activity, cancellation and reports](E.md) | 16 | [Foreground, background and questions](E.md#e01) · [Stop, retained output and recovery](E.md#e06) · [History, unknown totals, metadata and missing services](E.md#e11) | [Mac](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/E.md) · [Windows](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/E.md) |
| [F · Create archives](F.md) | 27 | [Short form and GTK credentials](F.md#f01) · [All six assistant pages](F.md#f03) · [Reusable choices and verified publication](F.md#f09) · [Inputs, path bytes, encryption and RAR](F.md#f14) · [Batch output and opening the result](F.md#f20) · [KDE credentials, omissions and format limits](F.md#f25) | [Mac](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md) · [Windows](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/F.md) |
| [G · Edit, save and recover](G.md) | 32 | [Add, sync, rename and undo](G.md#g01) · [Closing, source changes and Direct Mode](G.md#g06) · [External editors and nested archives](G.md#g10) · [Save As, revert and member operations](G.md#g15) · [Direct saves, read-only children and transfers](G.md#g21) · [Conflicts, editor lifetime and recovery](G.md#g25) · [Clipboard boundaries, stale transfers and editor storage](G.md#g29) | [Mac](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md) · [Windows](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md) |
| [H · Tools, formats and files on disk](H.md) | 30 | [Test, repair, rebuild, convert and clean](H.md#h01) · [Encoding, limits and AppleDouble](H.md#h07) · [Encryption, listing export and mail](H.md#h11) · [Archive file operations, updates and credentials](H.md#h16) · [Damage, resource forks and incomplete output](H.md#h22) · [Unavailable keyring, Trash and locked store](H.md#h28) | [Mac](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md) · [Windows](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md) |
| [I · File managers, mounts and transfers](I.md) | 30 | [Attach, browse and unmount](I.md#i01) · [Slow reads, open handles and build restrictions](I.md#i06) · [Consent, invalidation, nesting and missing FUSE](I.md#i11) · [Files, Dolphin, Thunar, Nemo and drops](I.md#i16) · [URI transfer, hover, clipboard and Wayland](I.md#i21) · [Application handoff, folder limits and mount recovery](I.md#i26) | [Mac](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md) · [Windows](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md) |
| [J · Preferences, filters and presets](J.md) | 27 | [Appearance, toolbar, columns and defaults](J.md#j01) · [Formats, places, filters, presets and credentials](J.md#j07) · [Search, rules and importing presets](J.md#j13) · [Reset, consent and recovery](J.md#j17) · [Default apps, missing programs and invalid filters](J.md#j22) · [Secret Service and Plasma integration](J.md#j25) | [Mac](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md) · [Windows](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md) |
| [K · Help, diagnostics and setup](K.md) | 12 | [Support, diagnostics and command lookup](K.md#k01) · [Installation, clipboard, reveal and reporting](K.md#k06) · [Reduced services, command availability and profiles](K.md#k10) | [Mac](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/K.md) · [Windows](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/K.md) |
| [L · Desktop and filesystem failures](L.md) | 20 | [Portal, fallback, cancellation and failure](L.md#l01) · [Typed Save, lost service, grants and window ownership](L.md#l05) · [Disconnection, permissions, quotas and filename bytes](L.md#l11) · [Style changes, missing services and renderer fallback](L.md#l16) | [Mac setup](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/K.md) · [Windows](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md) |
| [M · Adaptive layout, keyboard and accessibility](M.md) | 16 | [Resizing and independent pane restoration](M.md#m01) · [Compact mode, long names, Orca and focus](M.md#m05) · [Outside release and maximization](M.md#m10) · [Window switching, contrast, scale and multi-selection](M.md#m13) | [Mac](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/M.md) · [Windows](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md) |
| [N · Session and document lifetime](N.md) | 9 | [Activation, toolbar and directory refresh](N.md#n01) · [Hidden filesystem entries and identical archive paths](N.md#n05) · [Close and Quit with live work](N.md#n07) | [Mac](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/N.md) · [Windows](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md) |

## Storyboards

Read left to right, then down. Each linked step opens the full-resolution study with its trigger and next action. These are checkpoints through a scenario. They can span retries and alternate outcomes. Individual chapters contain the intermediate states.

### [S01 · Open, inspect and preview](S01.png)

[A01 · Start in an empty window](A.md#a01) → [A05 · Choose Field notes.zip](A.md#a05) → [B01 · Review the archive totals](B.md#b01) → [B02 · Select Alpine lake.png](B.md#b02) → [C10 · Press Space to preview](C.md#c10) → [C11 · Enter full screen and move right](C.md#c11)

![S01 · Open, inspect and preview](S01.png)

### [S02 · Extract a selection safely](S02.png)

[D01 · Keep the three selected files](D.md#d01) → [D03 · Check the proposed output](D.md#d03) → [D06 · Expand the complete file plan](D.md#d06) → [D07 · Resolve the existing names](D.md#d07) → [D09 · Handle a late name collision](D.md#d09) → [E08 · Review the completed result](E.md#e08)

![S02 · Extract a selection safely](S02.png)

### [S03 · Create a split ZIP](S03.png)

[F01 · Choose a name and destination](F.md#f01) → [F03 · Review the input list](F.md#f03) → [F07 · Set the volume size](F.md#f07) → [F08 · Check the complete set](F.md#f08) → [F11 · Resolve a conflict on one part](F.md#f11) → [F12 · Write and verify before publishing](F.md#f12)

![S03 · Create a split ZIP](S03.png)

### [S04 · Rename a member and save a copy](S04.png)

[G03 · Press F2 in the outline](G.md#g03) → [G04 · Review staged changes](G.md#g04) → [G05 · Undo, then choose Redo](G.md#g05) → [G06 · Try to close the edited document](G.md#g06) → [G07 · Handle a changed source](G.md#g07) → [G15 · Review a different Save As target](G.md#g15)

![S04 · Rename a member and save a copy](S04.png)

### [S05 · Browse a read-only archive folder](S05.png)

[I01 · Choose Open as Folder](I.md#i01) → [I02 · Prepare the mount](I.md#i02) → [I03 · Request one member in Files](I.md#i03) → [I04 · Inspect GUI and CLI mounts](I.md#i04) → [I07 · Resolve a busy mount](I.md#i07) → [I05 · Unmount the last folder](I.md#i05)

![S05 · Browse a read-only archive folder](S05.png)

### [S06 · Keep a request in the right window](S06.png)

[L01 · Start an Open request](L.md#l01) → [L02 · Fall back if the portal cannot start](L.md#l02) → [L03 · Cancel back to the original row](L.md#l03) → [L04 · Handle both backends failing](L.md#l04) → [A18 · Try Open by Path instead](A.md#a18) → [A06 · Open the selected local archive](A.md#a06)

![S06 · Keep a request in the right window](S06.png)

### [S07 · Follow an operation to its result](S07.png)

[E01 · Confirm the reviewed plan](E.md#e01) → [E02 · Continue in the background](E.md#e02) → [E03 · Inspect running and waiting work](E.md#e03) → [E05 · Answer a different archive’s question](E.md#e05) → [E06 · Request a stop once](E.md#e06) → [E07 · Find the files that remain](E.md#e07)

![S07 · Follow an operation to its result](S07.png)

### [S08 · Navigate without a mouse](S08.png)

[M05 · Use a compact window](M.md#m05) → [M06 · Reach hidden commands](M.md#m06) → [M08 · Read archive rows with Orca](M.md#m08) → [M16 · Move focus within a range](M.md#m16) → [M09 · Move to the Inspector with F6](M.md#m09) → [C29 · Focus Open Preview Window](C.md#c29)

![S08 · Navigate without a mouse](S08.png)

## Controls

Use a system font, semantic foreground colors and theme-aware symbols with application fallbacks. Focus, selected, inactive and unavailable are different states. Show the explanation for a blocked action through keyboard and assistive routes too. Keep each result understandable in monochrome. These two sheets isolate controls that need not occur together.

![S09 · Light control states](S09.png)

![S10 · Dark control states](S10.png)

## Review boundaries

- [Desktop command mapping](Commands.md) records intended equivalents for 124 Linux, 123 Windows and 149 Mac rows. [Review data](parity.json) and [image digests](images.json) are checked by [verify.py](verify.py). The checker never starts a desktop application.
- [Acceptance.md](Acceptance.md) names the sessions, actions, fixtures, output comparisons, negative tests and evidence needed to prove parity.
- The [Linux preview decision](../../decisions/linux-archive-preview.md) keeps system handlers in place. The [Flatpak decision](../../decisions/flatpak-host-service.md) rules out a separate host mounting service.
- Preserve the existing short forms, full assistant, worker limits and late collision checks. Review the complete pre-write plan in D03–D09 and more detailed diagnostics as design work. The proposed full large-PDF viewer journey in C24–C26 needs explicit implementation evidence. C28 remains deferred under [#885](https://github.com/stokaro/arcforge/issues/885).
- This work is pinned to [1106d2c4791f](https://github.com/stokaro/arcforge/commit/1106d2c4791f419b27187d34ae30fa0b817fdcfe). Record the actual build, fixture, package, desktop and backend beside every replay. Never pass off a screenshot from one host as another.
