from sys import argv
from zipfile import ZipFile, ZipInfo

with ZipFile(argv[1], 'w') as archive:
    for name in ('Guide.txt', 'Notes.txt', 'Readme.txt'):
        info = ZipInfo(name, (2026, 1, 15, 10, 30, 0))
        info.create_system = 3
        info.external_attr = 0o100644 << 16
        archive.writestr(info, b'ArcForge property layout replay\n')
