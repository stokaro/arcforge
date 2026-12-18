# WIM fixtures and checks

`generate.py`, `dism.ps1` and `listing.py` make the
[fixtures](../../tests/fixtures/wim/README.md). The other scripts let
wimlib-imagex, 7-Zip and DISM read what ArcForge writes. They run by hand: CI
reads created and edited images with 7-Zip through the
[conformance manifest](../../docs/conformance.md).

Create one image from a folder for each compression, edit every fixture that
can be edited, and pack the results:

```sh
for kind in stored xpress lzx; do
  arcforge-cli create --format wim --compression "$kind" --output "made-$kind.wim" -- tree
done
python3 research/wim-fixtures/edit.py "$(command -v arcforge-cli)" tests/fixtures/wim tree/bin edited
```

In a container with `wimtools`, `7zip` and Python, here Debian trixie:

```sh
bash check_created.sh tree made-stored.wim made-xpress.wim made-lzx.wim
python3 check_edits.py edited
```

`check_edits.py` applies each image before and after the edit. Files, folders
and links must be equal apart from the edit, and so must the attributes, times,
security descriptors, streams and reparse data that
`wimlib-imagex dir --detailed` prints for each entry that stayed.

In a Windows Server Core container, put the images in `C:\probe\check` and run
`apply.ps1`. DISM applies every image, and the script writes down the files
with their SHA-256, times, attributes, access rules, streams, link counts and
link targets. Compare them outside:

```sh
python3 research/wim-fixtures/check_applied.py applied.json edited tree
```

The results are in the [decision record](../../docs/decisions/wim-provider.md#evidence).
