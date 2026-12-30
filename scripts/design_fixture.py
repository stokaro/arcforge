"""Generate real archive inputs for the design replay. Never read a mockup."""
from pathlib import Path
import sys,zipfile,random,csv,io,json,hashlib
import windows_workspace_fixtures as samples
root=Path(sys.argv[1])
root.mkdir(parents=True)
rng=random.Random(1200)
def data(size,packed):
    return rng.randbytes(packed)+bytes(size-packed)
def workbook():
    stream=io.BytesIO()
    with zipfile.ZipFile(stream,"w",compression=8) as w:
        for name,doc in [
            ('[Content_Types].xml','<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>'),
            ('_rels/.rels','<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>'),
            ('xl/workbook.xml','<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Budget" sheetId="1" r:id="rId1"/></sheets></workbook>'),
            ('xl/_rels/workbook.xml.rels','<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>'),
            ('xl/worksheets/sheet1.xml','<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>'+''.join(f'<row r="{n}"><c r="A{n}"><v>{rng.randrange(100000)}</v></c></row>' for n in range(1,3860))+'</sheetData></worksheet>')]:
            w.writestr(zipfile.ZipInfo(name,(2026,9,7,9,0,0)),doc,compress_type=8)
    return stream.getvalue()
notes=("Field notes / Dolomites\n\nThe lake was still before dawn. The first light reached the west ridge at 06:43.\n\nReturn after the snow melts to finish the northern trail.\n\n\n\n\n\n\n\n\n\n")
csvdata="Place,Latitude,Longitude\n"+''.join(f"Lake {i},46.{i:05},12.{i:05}\n" for i in range(230))
archive=root/'Field notes.zip'
with zipfile.ZipFile(archive,'w') as z:
    def add(name,body,day):
        item=zipfile.ZipInfo(name,(2026,9,day,10,30,0))
        item.create_system=3
        item.external_attr=0o100644<<16
        z.writestr(item,body,compress_type=8)
    for folder,day in [('Documents',14),('Illustrations',11),('Maps',6),('Photos',13),('Research',9)]:
        item=zipfile.ZipInfo(folder+'/',(2026,9,day,10,30,0))
        item.create_system=3
        item.external_attr=(0o40755<<16)|0x10
        z.writestr(item,b'')
    for folder,day,count,size,pack in [('Documents',14,2,1887437,1468006),('Maps',7,2,6396314,5242880),('Photos',12,3,13212058,13002342),('Research',9,1,12288,4096)]:
        for i in range(count):
            add(f'{folder}/Part {i+1}.dat',data(size//count,pack//count),day)
    for i,name in enumerate(('Alpine lake','Blue hour','First light','Pine valley')):
        add(f'Illustrations/{name}.png',samples.landscape(i),[10,9,8,7][i])
    add('Budget.xlsx',workbook(),7)
    add('Locations.csv',csvdata,6)
    add('Notes.txt',(notes+''.join(f"Observation {i} at the north trail.\n" for i in range(490)))[:12902],10)
    add('Overview.pdf',samples.overview(),14)
    add('README.md',('# Field notes\n\nDolomites 2026\n'*90)[:2458],13)
with zipfile.ZipFile(archive) as check:
    assert check.testzip() is None and len(check.infolist())==22
    print([(e.filename,e.file_size,e.compress_size) for e in check.infolist()])
for title in ['Trail maps','Portfolio','Drafts']:
    samples.archive(root/(title+'.zip'), [('Sample.txt',title)])
for name in ['Pictures','Projects']:(root/name).mkdir()
print(hashlib.sha256(archive.read_bytes()).hexdigest())
