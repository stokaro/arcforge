from sys import argv
from zipfile import ZipFile, ZipInfo

with ZipFile(argv[1], 'w') as archive:
    info = ZipInfo('Guide.txt', (2026, 1, 15, 10, 30, 0))
    info.create_system = 3
    info.external_attr = 0o100644 << 16
    archive.writestr(info, b'ArcForge column settings replay\n')
