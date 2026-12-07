"""Generate an original mixed-name ZIP for the native General Settings replay."""

from pathlib import Path
import sys

from generate_filename_workflow_fixture import archive


if __name__ == "__main__":
    with Path(sys.argv[1]).open("xb") as output:
        output.write(archive([
            (b"Legacy-S\x9bren.txt", 0, b"Legacy path\n", b""),
            (b"Guide.txt", 0, b"Stable path\n", b""),
            (b"ZFolder/Child.txt", 0, b"Nested path\n", b""),
        ]))
