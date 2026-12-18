"""Build an RPA-3.0 with Ren'Py's own archiver class, from Debian's renpy 8.3.4.

    python3 make_rpa.py OUT.rpa art/pixels.tga=inputs/art/pixels.tga ...
"""
import sys
import textwrap

source = open("/usr/share/games/renpy/launcher/game/archiver.rpy").read()
body = source.split("init python in archiver:", 1)[1]
space = {"_dict": dict, "_list": list}
exec(textwrap.dedent(body), space)
archive = space["Archive"](sys.argv[1])
for pair in sys.argv[2:]:
    name, path = pair.split("=")
    archive.add(name, path)
archive.close()
