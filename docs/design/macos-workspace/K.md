# K · Help, diagnostics and installation

[macOS gallery](README.md)  ·  [Commands](Commands.md)  ·  [Image credits](NOTICES.md)

These are proposed macOS states. Choose an ID to jump to a step. Each step describes the trigger, the visible result and the expected continuation.

- **[K01–K05](#k01)** · Support, diagnostics and command lookup
- **[K06–K10](#k06)** · Command-line tool and Spotlight importer

## K01

**Help menu and support**

Open Help in the menu bar.

![K01 · Help menu and support](K01.png)

Command-? opens the guide for the installed edition. Release Notes and License and Notices prefer bundled documents and fall back to the corresponding online files. Report an Issue opens a browser form with version, edition, OS and architecture. The user reviews it before submission.

[Full resolution](K01.png) · [Chapter index](K.md)

## K02

**Copy diagnostics locally**

Choose Help › Copy Diagnostics.

![K02 · Copy diagnostics locally](K02.png)

Show success only once the pasteboard accepts the text. Include build and renderer details, scale, menu mode, providers, formats and changed settings. Omit file, archive, user and computer names and paths. Keep the active member selected. A failed copy reports the reason and allows retry.

[Full resolution](K02.png) · [Chapter index](K.md)

## K03

**Desktop setup report**

Choose Help › Desktop Setup in the direct download.

![K03 · Desktop setup report](K03.png)

Check only integrations included in this build. Show corrective steps. This check never changes associations or sends a test notification. Copy Report omits paths and account names. Close returns focus to the archive.

[Full resolution](K03.png) · [Chapter index](K.md)

## K04

**About ArcForge**

Choose About ArcForge from the application menu.

![K04 · About ArcForge](K04.png)

Show the actual version, distribution and current level from this bundle. This view uses a sample development build. Close the About panel to resume work. Show purchase actions only in store-enabled builds.

[Full resolution](K04.png) · [Chapter index](K.md)

## K05

**Find a command in Help**

Type Extract into the macOS Help menu.

![K05 · Find a command in Help](K05.png)

Use AppKit’s built-in command search and native menu navigation. Choosing Extract Selected invokes the same action as Shift-Command-R for this selection. Escape dismisses the search without changing either archive or sidebar queries.

[Full resolution](K05.png) · [Chapter index](K.md)

## K06

**Install the command-line tool**

From the ArcForge menu in a direct download choose Install Command-Line Tool.

![K06 · Install the command-line tool](K06.png)

Only for Me creates a user link. All Users requires ArcForge in Applications and system approval. Cancelling leaves links unchanged. Report PATH warnings without altering shell startup files. Neither App Store application offers this installer.

[Full resolution](K06.png) · [Chapter index](K.md)

## K07

**Repair a moved installation**

Choose Install Command-Line Tool again when an ArcForge-created link points to a copy that moved.

![K07 · Repair a moved installation](K07.png)

Offer Repair Link for a link the app owns. Refuse an unrelated existing file or manually created link and report the full path of the bundled executable. Confirm the new target before showing success. Cancel keeps the old link.

[Full resolution](K07.png) · [Chapter index](K.md)

## K08

**Remove the command-line link**

Choose Remove Command-Line Tool and select Only for Me.

![K08 · Remove the command-line link](K08.png)

Remove the approved ArcForge-managed link and any managed legacy link in the same location. Keep the executable in the bundle and unrelated links intact. A system-wide link is a separate choice requiring its own authorization.

[Full resolution](K08.png) · [Chapter index](K.md)

## K09

**Install the Spotlight importer**

Choose Install Spotlight Importer from the ArcForge menu in a direct download.

![K09 · Install the Spotlight importer](K09.png)

Install for this account only after explicit confirmation. Index eligible archive names in the background. Skip password-protected archives and temporary copies. macOS already indexes ZIP and TAR. Neither App Store application includes the importer.

[Full resolution](K09.png) · [Chapter index](K.md)

## K10

**Remove the Spotlight importer**

Choose Remove Spotlight Importer from the application menu.

![K10 · Remove the Spotlight importer](K10.png)

Remove only ArcForge’s importer for this account. Spotlight reindexes asynchronously, so matches may remain temporarily. Cancel keeps the installation. Do not promise deletion of existing search results or file data.

[Full resolution](K10.png) · [Chapter index](K.md)

---

[J · Settings, filters and presets](J.md)  ·  [L · Mac App Store, direct builds and Unpacker](L.md)  ·  [All chapters](README.md)
