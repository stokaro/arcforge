---
name: arcforge-design-ux
description: "Design, implement, or review ArcForge interface and UX code: panes, toolbars, tables, selection, navigation, dialogs, themes, application icons, shortcuts, and native screenshots. ArcForge's own interface is the baseline and should become the reference archive manager; take ideas from BetterZip 6, OpenZip and other current tools, with macOS as the primary visual target. Apply to visual-only changes and cross-platform capture/review."
---

# Design the reference interface

Read [AGENTS.md](../../../AGENTS.md), affected contracts, and the [design reference](../../../docs/reference/betterzip-6.md). Improve ArcForge's current workspace and follow each platform's conventions. macOS is the primary visual target.

## Decide from the best available ideas

1. Identify the action and states being changed: entry conditions, selection, focus, loading, success, failure, cancellation, and return path. Include empty and narrow-window states where affected.
2. Look at how strong current tools solve the same task: BetterZip 6, the platform file browsers (Finder, Explorer, GNOME Files, Dolphin) and other archive managers. Distinguish observed, documented and source-derived behavior from ArcForge choices; images alone do not establish hover, shortcut, timing or error behavior.
3. Choose the behavior that is clearest, fastest and safest for ArcForge's users and fits the command model and staged editing; prefer a familiar convention unless another is measurably better. Do not import destructive editing, silent overwrite or source deletion from a reference. Record the question, options, choice and reason in the PR and, for lasting decisions, in the design reference.
4. Reuse MIT-covered OpenZip code or assets only under the [reuse rules](../../../docs/reference/openzip-reuse.md), with full notice, destination, revision and modifications. Other applications are references for independently written code and original assets only.

## Native look and feel on every OS

These are the owner's standing requirements:

- Give each supported OS the most native look and feel possible, by its own conventions; do not carry macOS styling to Windows or Linux.
- Never draw a control the OS provides: menus, context and pop-up menus, alerts, panels, toolbars and secondary windows come from AppKit (`platform-macos`) or Win32.
- Draw a control only where native components lack the needed function, match that platform's metrics, fonts, colors and behavior, and state the exception in the docs and PR.
- Use the system font at the platform's standard sizes (macOS: 13 pt body, 11 pt small; egui sizes are em-based), crisp on high-density displays, with rows and icons no larger than in the platform file manager.
- Follow the platform guidelines and best practices (Apple HIG, Windows Fluent, GNOME HIG) for layout, wording, shortcuts, menus and dialogs.

See [application icons](references/application-icons.md) for platform artwork, packaging, and launcher checks.

## Keep the workspace structure

Keep a compact desktop workspace: integrated filename/toolbar, rounded groups of line-icon actions, archive search at the upper right, filesystem Favorites at the left, central archive Outline, and right Info/Preview. Put navigation and breadcrumbs above the contents. Use actual native window controls; integrate the macOS titlebar without painting imitation traffic lights.

Coordinate real window controls, toolbar baseline, materials and dragging. If the renderer blocks the requirement, change the presentation boundary while retaining the shared Rust core. Follow the empty document: places, central drop target and inspector. Keep the documented toolbar/menu order unless a recorded decision changes it.

Review proportions, typography, spacing and [pane behavior](../../../docs/reference/betterzip-6.md#sidebar-resize-and-macos-files-scrollbars). The wide-window defaults are approximately **18% Favorites / 49% contents / 33% inspector**; preserve resizing and smaller windows. Use a genuine regular font and a genuine semibold face for headings, consistent readable icons, continuing full-height row stripes, restrained separators and full-row selection. Center the selected basename in the inspector, separate its path, align quiet labels against values, and give previews useful space. A thin fallback font, text-button toolbar or narrow debug-style inspector is an open quality defect.

Keep long names, Unicode, unknown metadata, scrolling and narrow layouts usable; preserve identity and location across search and view changes. Keep raw metadata under deliberate disclosure.

## Quality bar

A change meets the bar when it is:

- **Clear**: a user can tell what is selected, what an action will affect, and what happened afterward, without reading documentation.
- **Efficient**: common tasks take few steps; every action has a keyboard path, and pointer actions (drag and drop, context menus) work where users expect them.
- **Safe**: destructive or partial operations state destination, scope, overwrite policy, progress, cancellation and retained output; Undo covers staged edits; a completed job stays completed after a late cancel.
- **Honest**: counts, capabilities and progress are real; unsupported operations stay explicit; nothing invented fills the screen.
- **Native**: meets every requirement in the section above.
- **Accessible**: readable contrast in light and dark appearances, visible focus, controls with accessible names, and no information carried by color alone.
- **Responsive**: blocking work stays off the UI thread, progress delivery is bounded, and stale job results never replace current state.

Bind menus, toolbar, shortcuts, selection and dialogs to one command/state model. Keep native paths separate from display strings. A recorded decision does not close a quality defect.

## Verify and deliver

Run relevant regressions for changed behavior, not implementation-mirroring tests for cosmetic changes. Launch the real native build and exercise the changed path with a redistributable fixture. Inspect focus, selection, text clipping, pane resizing, scrolling, disabled actions, and applicable failure/cancel states. A version flag or build pass is not a desktop check.

Follow [screenshot conventions](../../../screenshots/README.md): retain real, unaltered native captures for **macOS, Windows and Linux**, with source snapshot, fixture, reproducible scenes, OS/architecture, actual window/pixel dimensions, scale/theme and limits. Readiness must follow completed loading/selection/layout, not a guessed delay. Distinguish native framebuffer/client-area captures from OS window captures including chrome; neither a Linux image with a Mac frame nor a headless reconstruction proves macOS. If a runner cannot render/capture, retain the failure and mark that platform unverified. CI captures PRs only with the `ci-screenshots` label; interface PRs need it and a green labeled run before merge.

Inspect every image against the quality bar, reporting toolbar/titlebar, typography, pane proportions, outline rows, inspector and preview separately. macOS work needs a reviewed macOS image. Keep proprietary reference images external unless redistribution is permitted.

Include empty startup and the real Open picker in visible-flow acceptance. Retain smaller-window captures separately. An owner-rejected appearance remains a failed gate until corrected and recaptured.

Update the design reference and PR with the behavior changed, references consulted, the decision taken, visible evidence, tests, and open gaps. Apply [verification](../arcforge-verify/SKILL.md) and one coherent independent review when required. Continue authorized work without adding approval stages.
