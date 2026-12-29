# Empty, file-backed FAT16 volumes for disk space and download mark checks.
# Produce only a new regular file in the disposable test directory.
import struct,sys,uuid,time
from pathlib import Path
path=Path(sys.argv[1])
sectors=16*63*1024
def geometry(index):
    cyl,off=divmod(index,16*63)
    head,sec=divmod(off,63)
    return bytes([head,sec+1|((cyl>>2)&192),cyl&255])
def put(sector,block):
    f.seek(512*sector)
    f.write(block)
with path.open('xb') as f:
    m=bytearray(512)
    m[440:444]=uuid.uuid4().bytes[:4]
    m[510:]=b'\x55\xaa'
    for i,(start,count,spc,name) in enumerate([(2048,131072,8,b'TINY       '),(133120,786432,16,b'PROJECTS   ')]):
        # FAT16, 512 fixed root entries and two tables. One reserved sector.
        table=(((count-33)//spc+2)*2+511)//512
        clusters=(count-33-2*table)//spc
        assert 4085<=clusters<65525 and (clusters+2)*2<=table*512
        struct.pack_into('<B3sB3sII',m,446+16*i,0,geometry(start),14,geometry(start+count-1),start,count)
        b=bytearray(512)
        struct.pack_into('<3s8sHBHBHHBHHHII',b,0,b'\xeb\x3c\x90',b'MSDOS5.0',512,spc,1,2,512,0,248,table,63,16,start,count)
        struct.pack_into('<BBBI11s8s',b,36,128,0,41,0x20260012+i,name,b'FAT16   ')
        b[510:]=b'\x55\xaa'
        put(start,b)
        for t in (0,1):put(start+1+t*table,b'\xf8\xff\xff\xff')
        put(start+1+2*table,name+b'\x08')
    put(0,m)
    footer=bytearray(512)
    struct.pack_into('>8sIIQI4sI4sQQHBBII16sB',footer,0,b'conectix',2,65536,2**64-1,int(time.time())-946684800,b'test',65536,b'Wi2k',sectors*512,sectors*512,1024,16,63,2,0,uuid.uuid4().bytes,0)
    struct.pack_into('>I',footer,64,~sum(footer)&0xffffffff)
    put(sectors,footer)
