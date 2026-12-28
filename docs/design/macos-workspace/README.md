# Stokaro ArcForge for macOS

**300 proposed states in 14 chapters · 8 six-step storyboards · 2 control sheets · [149 menu entries](Commands.md)**

Use this gallery to design and review a Mac workflow. The PNGs are interface mockups. They show intended behavior, recovery paths and examples of system integration. The [existing native captures](../../../screenshots/README.md) and [desktop captures](../../../screenshots/p1-desktop/README.md) document actual builds. Review implementation evidence separately.

[Start with the selected image](B.md#b02) · [Inspect a PDF](C.md#c21) · [Try a late conflict](D.md#d09) · [Open a volume in Finder](I.md#i01) · [Quit safely](N.md#n09) · [Windows design](https://github.com/stokaro/arcforge/issues/1200)

![B02 · A single member in the archive outline](B02.png)

## Chapters

Choose a chapter for full-size states. The Windows column points to the related work in the other platform's gallery. Compare user outcomes and safety decisions. Use each system's own presentation and authorized services.

| Chapter | States | What to check | Related Windows chapter |
| --- | --- | --- | --- |
| [A · Launch and open archives](A.md) | 20 | [Empty window, Drop Bar and collection](A.md#a01) · [Choose, drop and unlock](A.md#a05) · [Missing, partial and ambiguous input](A.md#a10) · [Relocate, authorize or recover](A.md#a14) · [Paths, open-file limits and recent documents](A.md#a18) | [A](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md) |
| [B · Browse, search and select](B.md) | 26 | [Overview and five views](B.md#b01) · [Columns, hidden selections and search](B.md#b08) · [Sidebar, commands, contextual scope and filters](B.md#b13) · [Sort, Inspector and toolbar labels](B.md#b19) · [History, results and large icons](B.md#b24) | [B](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md) |
| [C · Inspector, Quick Look and external viewers](C.md) | 29 | [Properties and verified digests](C.md#c01) · [Bytes, text and documents](C.md#c04) · [Read budgets, image preview and full screen](C.md#c08) · [Paged, partial and obsolete previews](C.md#c12) · [Open With, disclosure, names and folders](C.md#c17) · [PDF, RTF and viewer handoff](C.md#c21) · [Fallback, deferred companions and keyboard entry](C.md#c27) | [C](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md) |
| [D · Plan extraction](D.md) | 28 | [Scope, destination and expansion](D.md#d01) · [Resolve names before writing](D.md#d06) · [Empty input, presets, large plans and filters](D.md#d11) · [Metadata, quarantine and follow-up actions](D.md#d16) · [Source protection and collision policy](D.md#d21) · [Preset entry, output limits and restoration](D.md#d25) | [D](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md) |
| [E · Activity, cancellation and results](E.md) | 14 | [Foreground, background and questions](E.md#e01) · [Stop, retained output and recovery](E.md#e06) · [History, unknown totals and secondary failures](E.md#e11) | [E](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/E.md) |
| [F · Create archives](F.md) | 24 | [Short form and password validation](F.md#f01) · [All six assistant pages](F.md#f03) · [Reusable choices and verified publication](F.md#f09) · [Inputs, free creation, encryption and RAR](F.md#f14) · [Batch output and opening the result](F.md#f20) | [F](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/F.md) |
| [G · Edit and save](G.md) | 28 | [Add, sync, rename and undo](G.md#g01) · [Closing, source changes and Direct Mode](G.md#g06) · [External editors and nested archives](G.md#g10) · [Save As, revert and member operations](G.md#g15) · [Direct saves, read-only children and transfers](G.md#g21) · [Conflicts, editor lifetime and recovery](G.md#g25) | [G](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md) |
| [H · Tools, format decisions and file operations](H.md) | 27 | [Test, repair, rebuild, convert and clean](H.md#h01) · [Encoding, limits and Mac metadata](H.md#h07) · [Encryption, listing export and mail](H.md#h11) · [Archive file operations, updates and Keychain](H.md#h16) · [Damaged entries, resource forks and incomplete output](H.md#h22) | [H](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md) |
| [I · Finder, Quick Look extension and automation](I.md) | 25 | [Attach, browse and eject](I.md#i01) · [Slow reads, open handles and build restrictions](I.md#i06) · [Finder preview and configuration](I.md#i11) · [Services, Share, drag and Spotlight](I.md#i16) · [Shortcuts and noninteractive errors](I.md#i20) · [Drop files, select destinations and share](I.md#i23) | [I](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md) |
| [J · Settings, filters and presets](J.md) | 24 | [Appearance, toolbar, columns and defaults](J.md#j01) · [Formats, places, filters, presets and credentials](J.md#j07) · [Search, rules and importing presets](J.md#j13) · [Reset, consent and recovery](J.md#j17) · [Default apps, sandbox and invalid filters](J.md#j22) | [J](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md) |
| [K · Help, diagnostics and installation](K.md) | 10 | [Support, diagnostics and command lookup](K.md#k01) · [Command-line tool and Spotlight importer](K.md#k06) | [K](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/K.md) |
| [L · Mac App Store, direct builds and Unpacker](L.md) | 20 | [Free, format gates and trial terms](L.md#l01) · [Pending, verified, offline and refunded purchases](L.md#l05) · [Restore, failed verification and GitHub builds](L.md#l10) · [ArcForge Unpacker](L.md#l15) | Mac distribution rules |
| [M · Adaptive layout, keyboard and accessibility](M.md) | 16 | [Resizing and independent pane restoration](M.md#m01) · [Compact mode, long names and focus](M.md#m05) · [Outside release and full screen](M.md#m10) · [Window switching, contrast, Retina and VoiceOver](M.md#m13) | [I](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md) |
| [N · Application menus and document lifetime](N.md) | 9 | [Menu ownership, toolbar and appearance](N.md#n01) · [Hidden entries and duplicate identities](N.md#n05) · [Close and Quit with live work](N.md#n07) | [E](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/E.md) · [G](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md) |

## Storyboards

Read left to right, then down. These are checkpoints. A storyboard can skip intermediate panels. The linked chapter captions give the actual triggers and branch conditions. S07 uses illustrative transaction data, prices and dates from a test storefront. No retail pricing decision is implied.

### [S01 · Open an archive and preview a file](S01.png)

[A01 · Start in an empty window](A.md#a01) → [A05 · Choose Field notes.zip](A.md#a05) → [B01 · Review the archive totals](B.md#b01) → [B02 · Select Alpine lake.png](B.md#b02) → [C10 · Press Space to preview](C.md#c10) → [C11 · Enter full screen and move right](C.md#c11)

![S01 · Open an archive and preview a file](S01.png)

### [S02 · Extract a selection safely](S02.png)

[D01 · Keep the three selected files](D.md#d01) → [D02 · Choose a folder in the system panel](D.md#d02) → [D03 · Check the proposed output](D.md#d03) → [D07 · Resolve the existing names](D.md#d07) → [D09 · Handle a late name collision](D.md#d09) → [E08 · Review the completed result](E.md#e08)

![S02 · Extract a selection safely](S02.png)

### [S03 · Create a split ZIP](S03.png)

[F01 · Choose a name and destination](F.md#f01) → [F03 · Review the input list](F.md#f03) → [F07 · Set the volume size](F.md#f07) → [F08 · Check the complete set](F.md#f08) → [F11 · Resolve a conflict on one part](F.md#f11) → [F12 · Write and verify before publishing](F.md#f12)

![S03 · Create a split ZIP](S03.png)

### [S04 · Rename a member and save a copy](S04.png)

[G03 · Edit a name in the outline](G.md#g03) → [G04 · Review staged changes](G.md#g04) → [G05 · Undo, then choose Redo](G.md#g05) → [G06 · Try to close the edited document](G.md#g06) → [G07 · Handle a changed source](G.md#g07) → [G15 · Review a different Save As target](G.md#g15)

![S04 · Rename a member and save a copy](S04.png)

### [S05 · Browse an archive in Finder](S05.png)

[I01 · Choose Open as Folder in Finder](I.md#i01) → [I02 · Prepare a read-only volume](I.md#i02) → [I03 · Request one member in Finder](I.md#i03) → [I04 · Manage open archive folders](I.md#i04) → [I07 · Resolve a busy volume](I.md#i07) → [I05 · Retry and eject just this volume](I.md#i05)

![S05 · Browse an archive in Finder](S05.png)

### [S06 · Read PDFs with Quick Look](S06.png)

[C06 · Select a PDF in the outline](C.md#c06) → [C21 · Press Space for Quick Look](C.md#c21) → [C22 · Switch to the built-in viewer](C.md#c22) → [C24 · Open a larger PDF in pages](C.md#c24) → [C25 · Request a complete verified copy](C.md#c25) → [C26 · Return to the prepared document](C.md#c26)

![S06 · Read PDFs with Quick Look](S06.png)

### [S07 · Trial and purchase on the Mac](S07.png)

[L02 · Recognize a restricted format](L.md#l02) → [L03 · Review levels and trial terms](L.md#l03) → [L04 · Verify the trial deadline](L.md#l04) → [L13 · Keep Pro when the trial expires](L.md#l13) → [L06 · Review an upgrade for a mailbox](L.md#l06) → [L07 · Restore ownership on another Mac](L.md#l07)

![S07 · Trial and purchase on the Mac](S07.png)

### [S08 · Use the workspace without a mouse](S08.png)

[M05 · Open a compact document](M.md#m05) → [M06 · Reach commands in overflow](M.md#m06) → [M08 · Enter the archive with VoiceOver](M.md#m08) → [M16 · Move focus within a selection](M.md#m16) → [M09 · Focus Open Preview Window](M.md#m09) → [C29 · Activate the button with Space](C.md#c29)

![S08 · Use the workspace without a mouse](S08.png)

## State references

Use system colors, focus rings, materials, accents and keyboard settings. These plates isolate individual states for comparison. Controls in a plate need not occur together in the application. An animated indeterminate bar has no numeric percentage. A retained output report is distinct from a successful save.

[Light at full size](S09.png) · [Dark at full size](S10.png)

![S09 · Light control states](S09.png)

![S10 · Dark control states](S10.png)

## Interaction checks

- **Open and select.** Follow [A05](A.md#a05) → [A06](A.md#a06) → [B01](B.md#b01) → [B02](B.md#b02). With two records of the same name ([N06](N.md#n06)), change views, sort and reopen. Only a stable source and record identity can restore selection. No implicit extraction.
- **Open by keyboard.** Enter the list through [M06](M.md#m06). Navigate with visible focus, open [C10](C.md#c10) and dismiss to the original row. Test an input method while editing [G03](G.md#g03). Check Command-Z first in text and then on the document. Escape dismisses one layer.
- **Toggle panes.** [M01](M.md#m01) → [M02](M.md#m02) → [M03](M.md#m03) → [M04](M.md#m04). Use a 0.25 s full slide with stable wrapping. Reverse during a slide from the current position. In Reduce Motion jump to the final geometry. Never steal the other pane’s preferred width.
- **Resize or move displays.** Compare [M05](M.md#m05), [M07](M.md#m07) and [M15](M.md#m15). Resize with a sheet open. Move the window between 1× and 2× and back. Keep the active member, scroll anchor, path, filter and user-selected widths. A temporary clamp stays temporary.
- **Invalidate work.** During [C09](C.md#c09) switch records, then replace the source. Check [C16](C.md#c16). Never repaint old bytes, leave a stale progress bar or enable actions for the wrong item. In [C25](C.md#c25) cancellation keeps the original paged view usable.
- **Check a scoped operation.** [D01](D.md#d01) → [D03](D.md#d03) → [D07](D.md#d07) → [D08](D.md#d08) → [D09](D.md#d09). Change one output on disk. Revalidate it, retain the unaffected answers and write only the confirmed set. [D11](D.md#d11) never broadens the request. Cancel before the first write leaves no output.
- **Check a race.** [E01](E.md#e01) → [E02](E.md#e02) → [E05](E.md#e05) while another document is active. Stop at the last write. Follow [E07](E.md#e07) for retained output or [E08](E.md#e08) on actual completion. [E09](E.md#e09) and [E14](E.md#e14) distinguish a partial operation from a failed follow-up.
- **Preserve user work.** [G03](G.md#g03) → [G06](G.md#g06) → [G07](G.md#g07). Cancel, inspect history and retry to a separate destination. [G12](G.md#g12) → [G13](G.md#g13) requires one decision per enclosing archive. [G24](G.md#g24) keeps originals until the destination commits. [G28](G.md#g28) keeps the verified unpublished file recoverable.
- **Check external state.** [I03](I.md#i03) → [I07](I.md#i07) → [I05](I.md#i05). Close the reading application and retry. Repeat under the sandbox in [I10](I.md#i10). Compare [I11](I.md#i11), [I15](I.md#i15) and [C21](C.md#c21) to keep Finder previews and in-app Quick Look distinct.
- **Validate distribution.** [L01](L.md#l01), [L14](L.md#l14) and [L15](L.md#l15) represent different builds. Exercise active, expired, pending, restored and revoked ownership without a network dependency. A verified upgrade must propagate to every window. Declining a purchase keeps the previous document.
- **Close everything.** Leave a job running, a staged rename and a changed editor copy in separate windows. Walk [N07](N.md#n07), [G06](G.md#g06), [N08](N.md#n08) and [N09](N.md#n09). Cancel at each point. Preserve every unresolved document and advance each successful transition exactly once.

## Implementation evidence

Build deterministic fixtures with the paths and names in these studies. Cover state transitions and operation results with automated tests before relying on pixel comparisons. Use the repository's native capture workflow, with the actual installed package, for window chrome, sheets, full screen, focus, services, extensions, StoreKit and compositor behavior. Check Intel and Apple silicon where supported. Record OS, build, architecture, scaling, appearance, accent, keyboard settings, accessibility options and the exact fixture revision.

For every regression report, link the state ID, expected behavior, observed result, reproducible action and real capture. Keep system chrome differences across macOS releases separate from clipped content, stale pixels, inaccessible actions and unsafe writes. A screenshot cannot demonstrate VoiceOver announcements, cancellation, display cadence or file integrity. Collect those independently.

## Scope and evidence

This review uses [source revision 1106d2c4791f](https://github.com/stokaro/arcforge/commit/1106d2c4791f419b27187d34ae30fa0b817fdcfe). Check the [desktop behavior](../../zip-browser.md), [Mac design reference](../../reference/betterzip-6.md), [menu inventory](../../commands.md), [automation notes](../../automation.md), [installation guide](../../install-macos.md), [level definitions](../../levels.md) and [App Store capabilities](../../mac-app-store-capabilities.md). The [related files design](../../decisions/open-related-files.md) remains deferred in C28. See [visual credits and notices](NOTICES.md).
