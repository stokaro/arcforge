# L · Mac App Store, direct builds and Unpacker

[macOS gallery](README.md)  ·  [Commands](Commands.md)  ·  [Image credits](NOTICES.md)

> All amounts, accounts, transaction states and dates in these designs are illustrative local StoreKit fixtures. Use verified ownership and current storefront data. Keep GitHub, App Store and Unpacker distinct.

These are proposed macOS states. Choose an ID to jump to a step. Each step describes the trigger, the visible result and the expected continuation.

- **[L01–L04](#l01)** · Free, format gates and trial terms
- **[L05–L09](#l05)** · Pending, verified, offline and refunded purchases
- **[L10–L14](#l10)** · Restore, failed verification and GitHub builds
- **[L15–L20](#l15)** · ArcForge Unpacker

## L01

**Free level in the Mac App Store**

Open Field notes.zip in the main store app without a purchase. Choose the ArcForge menu.

![L01 · Free level in the Mac App Store](L01.png)

Keep ZIP and supported TAR creation, browsing, testing and extraction, including password-protected ZIP reading. Omit paid-only commands from menus, toolbar, settings and search. Choosing ArcForge Pro and Ultimate opens [L03](L.md#l03) on request.

[Full resolution](L01.png) · [Chapter index](L.md)

## L02

**Recognized format above the current level**

Open Postcards.rar in the store app at Free with an unused trial.

![L02 · Recognized format above the current level](L02.png)

Recognize the format before reading the listing. Offer the trial once for this open. The button goes to [L03](L.md#l03) and starts no transaction by itself. Cancel keeps the current document intact. Unknown or damaged supported inputs use normal errors.

[Full resolution](L02.png) · [Chapter index](L.md)

## L03

**Compare levels and start a trial**

Choose Try Free for 14 Days in [L02](L.md#l02) or open the level window from the ArcForge menu. The pictured amounts are Apple local test-store fixtures.

![L03 · Compare levels and start a trial](L03.png)

Highlight the requested level. Show current localized StoreKit prices, trial length and end conditions before the system purchase sheet. Buying requires explicit confirmation. No one is charged when the trial expires. Closing returns to the previous document.

[Full resolution](L03.png) · [Chapter index](L.md)

## L04

**A trial with its own deadline**

Open the level window after StoreKit verifies the free trial.

![L04 · A trial with its own deadline](L04.png)

Display the local expiration date and time. Apply Ultimate to every window without restarting. At expiry new opens return to Free unless another purchase applies. An already open archive keeps its highest active level until close. Prices are test fixtures.

[Full resolution](L04.png) · [Chapter index](L.md)

## L05

**Waiting for approval**

The App Store reports that a purchase needs approval.

![L05 · Waiting for approval](L05.png)

Do not unlock anything while the operation is pending. Prevent duplicate requests. A verified approval, including one received later or from another device, updates the application. An unverified response follows [L11](L.md#l11). The customer may close this window.

[Full resolution](L05.png) · [Chapter index](L.md)

## L06

**Upgrade from Pro to Ultimate**

Open a PST mailbox while Pro is active after a trial. Choose See ArcForge Ultimate in the one-time alert.

![L06 · Upgrade from Pro to Ultimate](L06.png)

Describe why the mailbox requires Ultimate. Offer only the Pro-to-Ultimate upgrade at the localized difference. These are sample StoreKit prices. A normal DMG or ISO remains available in Pro. An embedded mailbox is evaluated on its own format.

[Full resolution](L06.png) · [Chapter index](L.md)

## L07

**Restore a verified Ultimate purchase**

After [L10](L.md#l10), StoreKit returns a verified Ultimate purchase or an active Pro and upgrade pair.

![L07 · Restore a verified Ultimate purchase](L07.png)

Reflect ownership everywhere without another charge. A verified purchase from another Mac triggers the same transition. Close the window without replacing any currently open archive.

[Full resolution](L07.png) · [Chapter index](L.md)

## L08

**Work offline without stale prices**

Open the level window on an offline Mac that has a locally verified Pro purchase.

![L08 · Work offline without stale prices](L08.png)

Keep Pro, discard unavailable prices and permit a manual retry. A fresh installation without verified results stays at Free. Price loading never blocks the archive window or requests an automatic restore.

[Full resolution](L08.png) · [Chapter index](L.md)

## L09

**Refund of Pro with the upgrade retained**

The store revokes Pro first, leaving only the previously purchased upgrade.

![L09 · Refund of Pro with the upgrade retained](L09.png)

Keep Pro functionality in the documented upgrade-only state. Offer only the missing base purchase to regain Ultimate. Never offer the same upgrade twice. Reversing the refund order retains ordinary Pro. No refund changes files or unfinished work.

[Full resolution](L09.png) · [Chapter index](L.md)

## L10

**Explicit restore in progress**

Choose Restore Purchases from the levels window.

![L10 · Explicit restore in progress](L10.png)

Only this gesture starts an App Store sync. Prevent duplicate submissions while waiting. A verified restoration leads to [L07](L.md#l07). Missing purchases and failed verification have distinct messages in [L11](L.md#l11) and [L12](L.md#l12).

[Full resolution](L10.png) · [Chapter index](L.md)

## L11

**Purchase could not be verified**

Receive an unverified purchase result.

![L11 · Purchase could not be verified](L11.png)

Keep the previous level. Let the user request a fresh check with Restore Purchases. Do not equate an unverified transaction with a damaged archive, missing file or successful purchase.

[Full resolution](L11.png) · [Chapter index](L.md)

## L12

**No purchase for the active account**

An explicit restore finds no active purchases for the selected Apple Account.

![L12 · No purchase for the active account](L12.png)

Explain the account issue and leave the customer free to close the panel. Keep existing documents and tasks usable under their opening level. Do not automatically start another purchase or trial.

[Full resolution](L12.png) · [Chapter index](L.md)

## L13

**Keep Pro after an Ultimate trial**

Buy Pro during an active Ultimate trial.

![L13 · Keep Pro after an Ultimate trial](L13.png)

Retain the complete trial period. When it ends, the account keeps Pro. Use the actual localized expiration date and StoreKit prices. An already open Ultimate document remains usable until closed.

[Full resolution](L13.png) · [Chapter index](L.md)

## L14

**GitHub build without a store**

Ask the free GitHub build to open a RAR archive.

![L14 · GitHub build without a store](L14.png)

Name the recognized format. About ArcForge Pro opens the project’s level comparison. There are no checkout or trial controls in this distribution. Existing filters and presets stay in the settings file while their commands are absent.

[Full resolution](L14.png) · [Chapter index](L.md)

## L15

**ArcForge Unpacker at launch**

Launch the separate Mac App Store application without a file.

![L15 · ArcForge Unpacker at launch](L15.png)

Open Archive uses the native panel. Unpacker accepts unencrypted ZIP, ZIP64 and TAR in gzip. Keep the lower link static and expose it as one VoiceOver link. Neither a purchase panel nor an automatic reminder belongs here.

[Full resolution](L15.png) · [Chapter index](L.md)

## L16

**Read-only Unpacker workspace**

Open Field notes.zip in Unpacker and select an image.

![L16 · Read-only Unpacker workspace](L16.png)

Keep preview, file information and extraction available. An external app receives a separate copy. No archive edits, collection, archive mounts or automated post-actions are available. Nothing appears after extraction to promote the full app.

[Full resolution](L16.png) · [Chapter index](L.md)

## L17

**Unpacker File menu**

Open File with a ZIP member selected.

![L17 · Unpacker File menu](L17.png)

Use the File menu for extraction in Unpacker. File and Help share the Create Archives with ArcForge link. It opens the ArcForge product page only when invoked. Keep the separate app’s settings, sandbox and history independent.

[Full resolution](L17.png) · [Chapter index](L.md)

## L18

**Encrypted ZIP in Unpacker**

Try to open Private.zip in Unpacker. The ZIP requires a password.

![L18 · Encrypted ZIP in Unpacker](L18.png)

Do not ask for or store credentials in Unpacker. OK closes the alert and preserves the current document. The optional button opens the App Store listing for ArcForge, whose Free level can read password-protected ZIPs.

[Full resolution](L18.png) · [Chapter index](L.md)

## L19

**Unsupported archive in Unpacker**

Open a RAR archive named Postcards.zip in Unpacker.

![L19 · Unsupported archive in Unpacker](L19.png)

Identify the content independently of its extension. Name the level of the main app accurately and omit prices. OK remains the default. The separate optional button is available only for a format the other app opens. Unknown or damaged data gets an ordinary error.

[Full resolution](L19.png) · [Chapter index](L.md)

## L20

**Unavailable preview with bytes intact**

Select a password-protected PDF inside an unencrypted ZIP in Unpacker.

![L20 · Unavailable preview with bytes intact](L20.png)

Explain that this PDF preview is unavailable in Unpacker. Preserve access to the verified original bytes in Hex. Extraction still writes the unchanged PDF. Do not equate an encrypted member document with an encrypted outer archive.

[Full resolution](L20.png) · [Chapter index](L.md)

---

[K · Help, diagnostics and installation](K.md)  ·  [M · Adaptive layout, keyboard and accessibility](M.md)  ·  [All chapters](README.md)
