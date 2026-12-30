# Quick Look on the Free macOS package

[Independent run](https://github.com/stokaro/arcforge/actions/runs/52650315473/job/162933722868) · [evidence](https://github.com/stokaro/arcforge/actions/runs/52650315473/artifacts/18201368206) · [per-file observations](observations.json)

macOS 15.8.3, build 24H241, Apple silicon. The runner installed the Free package from [CI](https://github.com/stokaro/arcforge/actions/runs/52644369954/artifacts/18199311299), PR revision 1b06ef2, merge 815dd1d. The [original checker](https://github.com/stokaro/arcforge/blob/1b06ef24c893d20a3695e1bc3881d7fdf0ce457c/scripts/check_macos_quicklook.py) ran with --automation and --open-in-app on a new host, with timing around calls to the original functions.

The check failed. All 10 previews served matched the expected state. For the other 20 fixtures, each qlmanage system log recorded a request declined above the edition level. The checker expected a preview and waited. The two PNG files are unchanged light Quick Look window captures from the artifact. Its host summary does not give the scale. This evidence does not exercise a paid edition.

![ZIP in Quick Look](qlmanage-trip-photos-zip.png)

![TAR in Quick Look](qlmanage-sample-tar.png)
