# Foreground windows, search and keyboard navigation

[Desktop run, attempt 1](https://github.com/stokaro/arcforge/actions/runs/53137429283/attempts/1) · [Package source](https://github.com/stokaro/arcforge/commit/6d9ca27de675ba5cba1d1372bdd6814ec8ca20cf) · [Frame and report hashes](observations.json) · [File checks](SHA256SUMS)

These are original window captures of the full release ZIPs from CI 53127935072. Each observer used the disposable copy of the ZIP with a CI Mesa driver on an isolated 1024 × 768 desktop. The 96 DPI keyboard replay used the system light appearance. See the observations for the two input reports, window steps, exact PNG sizes and SHA-256 digests. Both document and keyboard checks finished even on the first ARM64 attempt, where a separate Narrator observation missed a checkpoint.

## Windows 11 Enterprise ARM64

The documents replay passed 19 steps on build 26200.10251.

![01 first document staged](arm64-01-first-document-staged.png)

![03b minimized close question](arm64-03b-minimized-close-question.png)

![05 edit by key](arm64-05-edit-by-key.png)

The keyboard replay passed 25 steps on build 26200.10251.

![03 search](arm64-03-search.png)

![04 rename staged](arm64-04-rename-staged.png)

![11 extraction complete](arm64-11-extraction-complete.png)

![13 both restored](arm64-13-both-restored.png)

![13 visits Back](arm64-13-visits-Back.png)

## Windows Server 2025 x64

The documents replay passed 19 steps on build 26100.34034.

![01 first document staged](x64-01-first-document-staged.png)

![03b minimized close question](x64-03b-minimized-close-question.png)

![05 edit by key](x64-05-edit-by-key.png)

The keyboard replay passed 25 steps on build 26100.34034.

![03 search](x64-03-search.png)

![04 rename staged](x64-04-rename-staged.png)

![11 extraction complete](x64-11-extraction-complete.png)

![13 both restored](x64-13-both-restored.png)

![13 visits Back](x64-13-visits-Back.png)

## Two interrupted client checks

[Design capture, first attempt](https://github.com/stokaro/arcforge/actions/runs/53137415697/attempts/1) completed B01, B02, C05 and H01. A WSL update prompt took the foreground before the extraction review. The automation refused to click through it. A [second attempt](https://github.com/stokaro/arcforge/actions/runs/53137415697/attempts/2) explicitly identified wsl.exe as the foreground window before a key press. The next comparison waited four minutes on Windows 11 so the prompt could time out on its own. The observer still checks foreground ownership before sending input.

![Terminal in front of ArcForge](foreground.png)

In the first ARM64 Narrator run the Speech recap window returned text at the first five checkpoints and no text at conflicts-complete. The application frame alone cannot establish what was spoken.

![First ARM64 completion frame](first-conflict.png)
