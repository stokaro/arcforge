from pathlib import Path
import sys
import zipfile

archive = Path(sys.argv[1])
body = b"""0.13 0.26 0.48 rg 0 202 420 98 re f
1 1 1 rg BT /F1 23 Tf 30 242 Td (Archive preview) Tj ET
0.17 0.20 0.25 rg BT /F1 13 Tf 30 161 Td (Vector PDF in a ZIP archive) Tj ET
0.15 0.45 0.80 rg 30 39 67 40 re f 114 39 67 63 re f 198 39 67 93 re f
"""
second = b"""0.13 0.37 0.33 rg 0 202 420 98 re f
1 1 1 rg BT /F1 23 Tf 30 242 Td (Second page) Tj ET
0.17 0.20 0.25 rg BT /F1 13 Tf 30 155 Td (Same document, different page) Tj ET
0.14 0.55 0.44 rg 30 42 310 61 re f
"""
objects = [
    b"<< /Type /Catalog /Pages 2 0 R >>",
    b"<< /Type /Pages /Count 2 /Kids [3 0 R 6 0 R] >>",
    b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 420 300] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
    b"<< /Length %d >>\nstream\n%s\nendstream" % (len(body), body),
    b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 420 300] /Resources << /Font << /F1 5 0 R >> >> /Contents 7 0 R >>",
    b"<< /Length %d >>\nstream\n%s\nendstream" % (len(second), second),
]
pdf = bytearray(b"%PDF-1.4\n")
offsets = []
for number, obj in enumerate(objects, 1):
    offsets.append(len(pdf))
    pdf.extend(b"%d 0 obj\n%s\nendobj\n" % (number, obj))
xref = len(pdf)
pdf.extend(b"xref\n0 8\n0000000000 65535 f \n")
for offset in offsets:
    pdf.extend(b"%010d 00000 n \n" % offset)
pdf.extend(b"trailer\n<< /Size 8 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % xref)

sample = b"Preview size fixture. The archive data is checked through the last byte.\n"
limit = 25 * 1024 * 1024
payload = (sample * (limit // len(sample) + 1))[:limit]
with zipfile.ZipFile(archive, "w") as fixture:
    for name, data in [
        ("PDF preview.pdf", pdf),
        ("At 25 MiB.txt", payload),
        ("Over 25 MiB.txt", payload + b"\n"),
    ]:
        entry = zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0))
        entry.compress_type = zipfile.ZIP_DEFLATED
        fixture.writestr(entry, data)
