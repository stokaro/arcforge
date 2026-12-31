# Hiding a selection under Narrator on Windows 11 Enterprise ARM64

[Run and artifacts](https://github.com/stokaro/arcforge/actions/runs/52882434680) · [product revision](https://github.com/stokaro/arcforge/commit/7ed088d790a2d4078b2974ec72a055d859a49896) · [observer](https://github.com/stokaro/arcforge/tree/10559262f2742882048dd53210ea319b3643b8f1/scripts) · [focus, scope, hashes and recap counts](observations.json)

Build 26200.10251, 96 DPI, 1024 × 768, contrast theme, native isolated desktop and the CI Mesa driver. These window captures are untouched. This run used the full release ZIP. The test used the keyboard and pointer with Narrator, including the disclosure buttons.

In the search for .png, all four images appeared. Selecting Alpine lake.png enabled extraction of one file. Replacing the query with missing.png removed the selection and disabled Extract results. After clearing the query, selecting the first image again and collapsing Illustrations, Delete staged nothing. Expanding the folder showed all four images without an implicit selection. The original Field notes.zip hash matched the final hash.

Speech recap read the selected image, zero visible rows and the non-selected parent in both collapsed and expanded states. I compared consecutive recap texts and counted phrases only in the newly recorded part of each. The zero-row phrase occurred **1 time** during the change to missing.png. The control checks passed separately from this count.

![keys search](keys-search.png)

![search selected](search-selected.png)

![search cleared selection](search-cleared-selection.png)

![collapsed delete](collapsed-delete.png)

![expanded after delete](expanded-after-delete.png)
