# Display scale, narrow layout and edit history

[GitHub Actions](https://github.com/stokaro/arcforge/actions/runs/52813715867) tested [32a5f55](https://github.com/stokaro/arcforge/commit/32a5f55a98e3720aa1841b94f8fd29c709675283) on Windows Server 2025 Datacenter x64, 24H2. These are native desktop frames from the debug application, including window chrome. See the [report with LF line endings](replay.json) and [checksums](SHA256SUMS).

Live display scale.zip remained open on build 26100.34034 as the Windows desktop changed from 100% to 150%, back to 100%, then to 125% and back again. The replay checks menu and selection bounds. It also narrows the window, switches the system theme, stages a rename, undoes it and verifies a saved copy. This was a change to the same desktop. Physical monitor movement and 200% display scale are separate tests.

![01-original-100-file-menu](01-original-100-file-menu.png)

![01-original-100](01-original-100.png)

![02-scaled-150-file-menu](02-scaled-150-file-menu.png)

![02-scaled-150](02-scaled-150.png)

![03-restored-100-file-menu](03-restored-100-file-menu.png)

![03-restored-100](03-restored-100.png)

![04-scaled-125-file-menu](04-scaled-125-file-menu.png)

![04-scaled-125](04-scaled-125.png)

![05-restored-100-file-menu](05-restored-100-file-menu.png)

![05-restored-100](05-restored-100.png)

![06-narrow-file-menu](06-narrow-file-menu.png)

![06-narrow](06-narrow.png)

![07-contrast-file-menu](07-contrast-file-menu.png)

![07-contrast](07-contrast.png)

![08-pending](08-pending.png)

![09-undone](09-undone.png)

![10-save-as](10-save-as.png)

![11-saved](11-saved.png)
