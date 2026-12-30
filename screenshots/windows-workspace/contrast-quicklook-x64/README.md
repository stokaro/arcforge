# Free edition Quick Look comparison for x86_64-apple-darwin

[Separate diagnostic run](https://github.com/stokaro/arcforge/actions/runs/52720242113) · [original artifact](https://github.com/stokaro/arcforge/actions/runs/52720242113/artifacts/18228981421) · [per-file observations](observations.json)

macOS 15.8.3 (24H241), arm64 host, x86_64-apple-darwin application. These original PNGs come from the disposable diagnostic desktop. The report does not record display scale. The package is unchanged from [the CI build of PR 4ead84f](https://github.com/stokaro/arcforge/actions/runs/52704679199), merge 3613d6a. This diagnostic uses only the [observer](https://github.com/stokaro/arcforge/blob/6bc7af3bd2186970984c9d7ea987eb434a7c7f84/scripts/check_macos_quicklook.py) and [list of Free edition declines](https://github.com/stokaro/arcforge/blob/6bc7af3bd2186970984c9d7ea987eb434a7c7f84/tests/fixtures/quicklook-free-declines.txt) from PR #1201. The original CI result stays separate.

I matched preparation and response by process and request number for all 30 cases in both Finder and qlmanage. Ten had the expected ArcForge preview, including empty, partial and unavailable states. The other twenty had an explicit edition refusal. Any generic preview after a refusal belongs to Finder. Finder logged a close for 30 of 30 and qlmanage for 21 of 30. The open-in-app and reselection checks passed. The additional 29 corpus cases and the rapid selection check also passed. The diagnostic confirmed removal of the temporary application and its registration.

![Trip Photos.zip in Finder](finder-trip-photos-zip.png)

![Finder after ArcForge declined the 7z preview](finder-sample-7z.png)

![Next archive in the preview panel](reselect-3-next-in-panel-after-key.png)

![Open in ArcForge after a cold launch](open-in-arcforge-cold-after.png)

![Open with ArcForge already running](open-in-arcforge-warm-after.png)
