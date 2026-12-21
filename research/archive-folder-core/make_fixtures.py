"""Create the two ZIP64 layouts in an existing empty directory."""

from pathlib import Path
from zipfile import ZipFile, ZipInfo, ZIP_STORED
import sys
n = 100_000
for layout, per in [('tree', 100), ('flat', n)]:
    path = Path(sys.argv[1])/(layout + '.zip')
    with ZipFile(path, 'x', ZIP_STORED, allowZip64=True) as f:
        for i in range(n):
            info = ZipInfo(f'd{i//per:04d}/f{i%per:05d}.txt',(2026,1,1,0,0,0))
            info.external_attr = 0o100644 << 16
            f.writestr(info, (f'file {i}\n'*4).encode('ascii'))
    with ZipFile(path) as check:
        assert len(check.infolist()) == n
        assert check.testzip() is None
        print(path.name, path.stat().st_size, len(check.infolist()))
