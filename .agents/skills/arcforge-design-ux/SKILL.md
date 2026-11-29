---
name: arcforge-design-ux
description: "Design, implement, or review ArcForge interface and UX code: panes, toolbars, tables, selection, navigation, dialogs, themes, shortcuts, and native screenshots. ArcForge's own interface is the baseline and should become the reference archive manager; take ideas from BetterZip 6, OpenZip and other current tools, with macOS as the primary visual target. Apply to visual-only changes and cross-platform capture/review."
---

# Design the reference interface

Read [AGENTS.md](../../../AGENTS.md), affected contracts, and the [design reference](../../../docs/reference/betterzip-6.md). **ArcForge should be the best archive manager to use today, not a copy of another one.** The current ArcForge workspace is the baseline the owner likes; improve on it. macOS is the primary visual target; Windows and Linux keep their own platform behavior.

## Decide from the best available ideas

1. Identify the action and states being changed: entry conditions, selection, focus, loading, success, failure, cancellation, and return path. Include empty and narrow-window states where affected.
2. Look at how strong current tools solve the same task: BetterZip 6 first, then the platform file browsers (Finder, Windows Explorer, GNOME Files, Dolphin) and other archive managers (Keka, The Unarchiver, 7-Zip, PeaZip, WinRAR, File Roller, Ark), and the platform guidelines (Apple HIG, Windows Fluent, GNOME HIG). Distinguish observed behavior, documented behavior, source-derived behavior and ArcForge choices. Images alone do not establish hover, shortcut, timing, or error behavior.
3. Choose the behavior that is clearest, fastest and safest for ArcForge's users, and fits the existing command model and staged editing. Familiarity counts: prefer a convention users already know unless another approach is measurably better. Do not import immediate destructive editing, silent overwrite or source deletion because a reference does it. Record the question, the options seen, the choice and why in the PR and, for lasting decisions, in the design reference.
4. Reuse MIT-covered OpenZip code or assets only under the [reuse rules](../../../docs/reference/openzip-reuse.md): check the file's origin, retain its full notice and record destination, revision and modifications. A repository MIT license does not relicense bundled helpers, fonts or system symbols. Other applications are references for independently written code and original assets only.

## Keep the workspace structure

Keep a compact desktop workspace: integrated filename/toolbar, rounded groups of line-icon actions, archive search at the upper right, filesystem Favorites at the left, central archive Outline, and right Info/Preview. Put navigation and breadcrumbs above the contents. Use actual native window controls; integrate the macOS titlebar without painting imitation traffic lights.

Use native platform UI for normal Open/Save/destination selection, confirmations, and macOS titlebar/toolbar behavior. A handwritten path-entry form is not the normal Open flow. Keep advanced path entry deliberate and secondary. Coordinate real window controls, toolbar baseline, materials and dragging. If the renderer blocks the requirement, change the presentation boundary while retaining the shared Rust core. Follow the empty document: places, central drop target and inspector. Keep the documented toolbar/menu order unless a recorded decision changes it.

Review proportions, type weights, spacing and states individually. The wide-window defaults are approximately **18% Favorites / 49% contents / 33% inspector**; preserve resizing and smaller windows. Use a genuine regular font and a genuine semibold face for headings, consistent readable icons, continuing full-height row stripes, restrained separators and full-row selection. Center the selected basename in the inspector, separate its path, align quiet labels against values, and give previews useful space. A thin fallback font, text-button toolbar or narrow debug-style inspector is an open quality defect.

Keep long names, Unicode, unknown metadata, scrolling and narrow layouts usable. Preserve identities and location across search/view changes; map Command to Ctrl where appropriate. Keep archive and Favorites filtering separate. Retain raw metadata under deliberate disclosure rather than dominating ordinary file inspection.

## Quality bar

A change meets the bar when it is:

- **Clear**: a user can tell what is selected, what an action will affect, and what happened afterward, without reading documentation.
- **Efficient**: common tasks take few steps; every action has a keyboard path, and pointer actions (drag and drop, context menus) work where users expect them.
- **Safe**: destructive or partial operations state destination, scope, overwrite policy, progress, cancellation and retained output; Undo covers staged edits; a completed job stays completed after a late cancel.
- **Honest**: counts, capabilities and progress are real; unsupported operations stay explicit; nothing invented fills the screen.
- **Native**: system dialogs, menus, shortcuts and window behavior on each OS; no application-painted modal replacements.
- **Accessible**: readable contrast in light and dark appearances, visible focus, controls with accessible names, and no information carried by color alone.
- **Responsive**: blocking work stays off the UI thread, progress delivery is bounded, and stale job results never replace current state.

Build functional controls. Bind menus, toolbar, shortcuts, selection, and dialogs to the same command/state model. Preserve native paths separately from display strings. Recording a decision does not close a quality defect; leave open gaps open.

## Verify and deliver

Run relevant controller/core regressions for changed behavior; do not create implementation-mirroring tests for cosmetic changes. Launch the real native build and exercise the changed path with a redistributable fixture. Inspect focus, selection, text clipping, pane resizing, scrolling, disabled actions, and applicable failure/cancel states. A version flag or build pass is not a desktop check.

Follow [screenshot conventions](../../../screenshots/README.md): retain real, unaltered native captures for **macOS, Windows and Linux**, with source snapshot, fixture, reproducible scenes, OS/architecture, actual window/pixel dimensions, scale/theme and limits. Readiness must follow completed loading/selection/layout, not a guessed delay. Distinguish native framebuffer/client-area captures from OS window captures including chrome; neither a Linux image with a Mac frame nor a headless reconstruction proves macOS. If a runner cannot render/capture, retain the failure and mark that platform unverified.

Inspect every image against the quality bar. Report the actual result for toolbar/titlebar, typography, pane proportions, outline rows, inspector and preview separately. Do not declare macOS work complete without an actual macOS image reviewed. Keep proprietary reference images external unless redistribution is specifically permitted.

Include empty startup and the real Open picker in visible-flow acceptance, not only a preloaded archive. Retain smaller-window captures as separate coverage. An owner-rejected appearance remains a failed visual acceptance gate until the specific defects are corrected and recaptured.

Update the design reference and PR with the behavior changed, references consulted, the decision taken, visible evidence, tests, and open gaps. Apply [verification](../arcforge-verify/SKILL.md) and one coherent independent review when required. Continue authorized work without adding approval stages.
