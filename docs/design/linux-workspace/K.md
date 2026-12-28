# K · Help, diagnostics and setup

[Linux gallery](README.md) · [Compare commands](Commands.md) · [Acceptance tests](Acceptance.md) · [Credits](NOTICES.md)

> The diagnostic and consent views are design targets. Use observed capability and actual delivery receipts. Never collect real paths, passwords or account identifiers in support examples.

Proposed interaction states. Choose an ID to jump to a step. Each step includes the trigger, expected result and continuation.

- [K01–K05](#k01) · Support, diagnostics and command lookup
- [K06–K09](#k06) · Installation, clipboard, reveal and reporting
- [K10–K12](#k10) · Reduced services, command availability and profiles

## K01

**Help and support**

Press Alt+H or open Help from the application menu.

![K01 · Help and support](K01.png)

F1 opens the guide for this build. Prefer bundled release notes and notices with a matching online fallback. Arrow keys move between items. Enter opens the selected action. Escape or [F10](F.md#f10) returns to the previous control.

[Full resolution](K01.png) · [Chapter index](K.md)

## K02

**Copy diagnostics locally**

Choose Help › Copy Diagnostics when the desktop clipboard is available.

![K02 · Copy diagnostics locally](K02.png)

Copy the sanitized report locally. Signal success only after the clipboard accepts the text. Keep the current member selected. Separate this report from Activity, which can include paths. For a failed copy, continue to [K07](K.md#k07).

[Full resolution](K02.png) · [Chapter index](K.md)

## K03

**Desktop setup on a packaged installation**

Choose Help › Desktop Setup on Plasma with the RPM installed.

![K03 · Desktop setup on a packaged installation](K03.png)

Report the actual package, session and available integrations. Check desktop entries, Dolphin commands and notifications without changing anything. Include observed chooser, keyring and mount readiness. A service being present cannot guarantee that a later operation will succeed. Technical details opens [K04](K.md#k04). Copy report must omit paths and account identifiers. See [K10](K.md#k10) for missing services.

[Full resolution](K03.png) · [Chapter index](K.md)

## K04

**Review a sanitized report**

Inspect the proposed technical details view in Desktop setup. This example uses a development build.

![K04 · Review a sanitized report](K04.png)

Expose selectable technical fields and expandable provider information without disclosing paths or document names. Derive these values from the actual process. Copy diagnostics follows [K02](K.md#k02). Do not send information to a server.

[Full resolution](K04.png) · [Chapter index](K.md)

## K05

**Find a command by name**

Press Ctrl+Shift+P with three files selected. Search for extract.

![K05 · Find a command by name](K05.png)

Search real menu entries, their parents and synonyms. Enter invokes Extract Selected with those three identities. Escape restores the previous focus and leaves the archive and Files queries alone. [K11](K.md#k11) covers unavailable commands.

[Full resolution](K05.png) · [Chapter index](K.md)

## K06

**Missing desktop entry**

Open Formats from an unpackaged build and select ZIP. The desktop has no registered ArcForge application entry.

![K06 · Missing desktop entry](K06.png)

Keep the handler list readable. Disable the unavailable association change with a precise reason. Reopen or refresh Formats after installing a desktop entry. Opening an archive inside ArcForge remains available.

[Full resolution](K06.png) · [Chapter index](K.md)

## K07

**Clipboard unavailable**

Invoke Copy Diagnostics in a session where the clipboard write fails.

![K07 · Clipboard unavailable](K07.png)

Preserve the sanitized report as selectable text. Retry the copy without reloading the document or posting a report. A successful retry shows [K02](K.md#k02). Close cancels the retry.

[Full resolution](K07.png) · [Chapter index](K.md)

## K08

**Reveal settings in the file manager**

Choose Help › Show Settings File. The desktop cannot select settings.json through FileManager1 but can open its folder.

![K08 · Reveal settings in the file manager](K08.png)

Prefer selecting the real settings file. If only its folder opens, explain the difference. Resolve XDG configuration or the active portable profile. Before the first save, show the directory if present or explain that nothing has been written. Never create an empty file for this action.

[Full resolution](K08.png) · [Chapter index](K.md)

## K09

**Review details before opening a report**

Choose Help › Report an Issue. This proposed confirmation precedes opening the project form.

![K09 · Review details before opening a report](K09.png)

Tell the user which values will be shared when the browser opens. Cancel sends nothing. The browser opens an editable draft only on explicit request. Never send the Activity log, diagnostics or names automatically.

[Full resolution](K09.png) · [Chapter index](K.md)

## K10

**Reduced desktop services**

Run Desktop Setup under Flatpak in a Wayland session without a notification service or a keyring.

![K10 · Reduced desktop services](K10.png)

Distinguish a missing session service from a package restriction. Show a useful alternative for each. Check again refreshes the report without prompting for permissions or changing desktop settings. Open Activity follows the Ctrl+J route.

[Full resolution](K10.png) · [Chapter index](K.md)

## K11

**Unavailable commands in search**

Press Ctrl+Shift+P in a clean, editable ZIP and search for save.

![K11 · Unavailable commands in search](K11.png)

Keep unavailable items visible and explain why. Keyboard navigation follows enabled items. Recheck capability, owner and pending changes before dispatch. Enter on Save As opens the normal system chooser. Escape returns without writing.

[Full resolution](K11.png) · [Chapter index](K.md)

## K12

**Unavailable portable profile**

Launch a portable installation with an invalid profile directory.

![K12 · Unavailable portable profile](K12.png)

Explain that the profile must be an absolute directory. Avoid falling back to the user profile. Do not mix settings, recent archives, approvals or operation logs between profiles. Permit the user to close and relaunch with the corrected location.

[Full resolution](K12.png) · [Chapter index](K.md)

---

[J · Preferences, filters and presets](J.md) · [L · Desktop and filesystem failures](L.md) · [All chapters](README.md)
