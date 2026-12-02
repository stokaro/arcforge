---
name: arcforge-native-ui-ux
description: Preserve ArcForge’s verified macOS shell behavior while delivering equivalent archive workflows and platform-appropriate controls on Windows, GNOME, and KDE Plasma. Use when changing shared workspace layout, commands, panes, menus, toolbars, dialogs, previews, or native desktop verification for issue #334.
---

# ArcForge native desktop UX

Start with [AGENTS.md](../../../AGENTS.md), the canonical [design skill](../../../.agents/skills/arcforge-design-ux/SKILL.md), and the [design reference](../../../docs/reference/betterzip-6.md). This research prototype records what to preserve and how to verify it. Use the existing repository skills for implementation, debugging, and delivery.

1. Read the [macOS baseline](references/macos-baseline.md) before changing shared presentation. Find the affected command and state in the [parity matrix](references/parity-matrix.md). Match the command, capability checks, information, and outcome on each desktop.
2. Keep the workspace topology and workflows familiar. Files leads, archive contents and navigation occupy the center, Info and Preview trail, and primary commands and search stay above the work areas. Keep compact windows, resizable panes, focus, selection, and scroll continuity usable. Use the platform’s window chrome, metrics, icons, menus, dialogs, editing shortcuts, and accessibility settings.
3. Keep the archive core independent of the GUI. Follow `WorkspaceCommand` and `ToolbarState` in [the workspace](../../../crates/ui-egui/src/lib.rs) and their translation in [the desktop host](../../../apps/arcforge/src/platform.rs). Extend native adapters without duplicating capabilities or archive validation. Review dry-run, cancellation, recovery, and source preservation when changing an operation.
4. Choose the visible entry point and verify its enabled, disabled, busy, cancellation, and recovery states. Use [platform conventions and evidence](references/platform-verification.md) to choose the adapter and the capture. A Windows Server run establishes its own environment. An Xvfb run establishes the recorded X11 session. Qualify Windows desktop, GNOME, and KDE independently.
5. Run the relevant behavior probe and `cargo xtask check` for the final code. Capture real composed windows and exercise the native input for the changed flow. Cite the source tree, OS and toolkit, window/scale/theme, fixture, accessible commands, and outcome. Keep gaps open when a capability or its acceptance evidence is missing.

When replacing a shared surface, replay the macOS states that motivated it. In particular, keep the real split-view divider, one reversible pane transition, contextual text responders, and AppKit overlay ordering. Keep the original artifacts and links when updating the baseline for a new macOS or toolkit version.
