# Open an entry with its companion files

**Deferred, December 20, 2026.** [Story #885](https://github.com/stokaro/arcforge/issues/885)
records the requested interaction and acceptance checks. The current
[Open in Default App](../zip-browser.md#open-a-file-in-the-default-app)
action still extracts one copy. ArcForge currently requires explicit
extraction for programs and installers.

## What the user chooses

Consider a website in an archive. Extracting only `site/pages/index.html`
loses `site/images/logo.svg`. Even extracting the whole `pages` directory
misses the image. Ask the user before writing any file.

> **Extract just “index.html” or the whole archive?**
>
> This page may need files from other folders. ArcForge will extract your
> choice temporarily and open “index.html”.
>
> **Only This File** · **Entire Archive** · **Cancel**

Show the file count and expanded size, or say when the size is unknown.
Ask on each qualifying external open. Never remember the answer. Cancel and
Escape leave no copies. For the entire archive, preserve relative paths
from the current archive's root, including parent and sibling directories.
In a nested archive the scope ends at that archive.

Both choices open the **same selected item** once through the normal system
double-click action. An explicit Open With selection keeps its chosen app.
Never open the directory instead. For programs, clearly warn before either
choice that opening the item can run it. Cancel gets initial focus. Apply
system policies, download marks and handler checks. A refusal ends the
request. The proposal does not change automatic previews, drag-out, archive
browsing, shortcuts or scripts.

## Which files merit the question?

Only ask when another regular file exists. Test the first two rows first.
A suffix is a reason to consider the question, never permission to run a file.

| Selected file | Evidence and proposed trigger |
| --- | --- |
| HTML, HTM, XHTML | A local page may use [relative paths](https://developer.mozilla.org/en-US/docs/Web/API/URL_API/Resolving_relative_references) to any part of the tree. Preserve the layout. [Local origin restrictions](https://developer.mozilla.org/en-US/docs/Web/Security/Same-origin_policy) may still limit a browser. |
| EXE, MSI | An [application distribution](https://learn.microsoft.com/en-us/dotnet/core/deploying/) can include libraries, settings and data. An [installer](https://learn.microsoft.com/en-us/windows/win32/msi/media-table) can reference an external cabinet. Both need the program warning even for the single-file choice. |
| SHP | [Esri](https://desktop.arcgis.com/en/arcmap/latest/manage-data/shapefiles/shapefile-file-extensions.htm) requires matching SHX and DBF files. Look for the same stem in the same folder and report missing parts honestly. |
| glTF, OBJ | A [glTF scene](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html) may reference buffers and images. An [OBJ model](https://docs.blender.org/manual/en/5.3/files/import_export/obj.html) may use a material file. Require plausible local companions before prompting. |

Keep standalone images, PDFs and ordinary text on the single-copy path.
Do not start a web server, follow external references, guess missing
resources or fetch files. An inert test handler should record which path
it received and which neighbors were present, for both choices.

## Lifetime and failures

Use the [background extraction and temporary copy rules](../architecture.md)
for the entire set. Pin the selected entry ID and document generation.
Require a complete reviewed plan, safe paths, enough space, integrity checks
and preserved source marks before handoff. A change to the source, collision,
unresolved name, unsafe link, failed extraction or cancellation stops the
open. Never guess a replacement file by its name.

Keep the set together. The external program may read its neighbors later.
Apply the stricter lifetime of any decrypted member to the entire set.
Account for edits and new files during recovery without silently updating
the archive or discarding changed data. Exercise quit, crash recovery,
archive close and password removal before enabling this feature.
