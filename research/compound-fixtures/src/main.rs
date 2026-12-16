//! Write small CFB reference files with a writer independent of ArcForge.
use cfb::{CompoundFile, Version};
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::UNIX_EPOCH;

type Buffer = Cursor<Vec<u8>>;

fn sample(version: Version, populated: bool) -> io::Result<Buffer> {
    let mut doc = CompoundFile::create_with_version(version, Buffer::default())?;
    if populated {
        doc.create_storage("/First")?;
        doc.create_storage("/First/Empty")?;
        doc.create_storage("/Second")?;
        doc.create_stream("/First/plain")?.write_all(b"first\n")?;
        doc.create_stream("/Second/plain")?.write_all(b"second\n")?;
        doc.create_stream("/First/\u{96ea}.txt")?
            .write_all(&[0x5a; 139])?;
        doc.create_stream("/empty")?;
        doc.create_stream("/mini")?.write_all(&[0x44; 4095])?;
        doc.create_stream("/normal")?.write_all(&[0x77; 4096])?;
        let data: Vec<u8> = (0..8417).map(|i| (i % 251) as u8).collect();
        doc.create_stream("/First/sectors.bin")?.write_all(&data)?;
        doc.create_stream("/\u{5}opaque")?.write_all(b"metadata")?;
        doc.set_state_bits("/First", 0x1234)?;
        for path in ["/First/Empty", "/First", "/Second"] {
            doc.set_modified_time(path, UNIX_EPOCH)?;
            doc.set_created_time(path, UNIX_EPOCH)?;
        }
    }
    doc.set_modified_time("/", UNIX_EPOCH)?;
    doc.set_created_time("/", UNIX_EPOCH)?;
    doc.flush()?;
    Ok(doc.into_inner())
}

// More than 109 header pointers and 127 extra pointers on one page.
fn large() -> io::Result<Vec<u8>> {
    let mut doc = CompoundFile::create_with_version(Version::V3, Buffer::default())?;
    doc.create_stream("/small")?.write_all(b"marker")?;
    {
        let mut stream = doc.create_stream("/large")?;
        stream.write_all(b"first")?;
        stream.set_len(15 * 1024 * 1024)?;
        stream.seek(SeekFrom::End(-4))?;
        stream.write_all(b"last")?;
    }
    doc.set_modified_time("/", UNIX_EPOCH)?;
    doc.set_created_time("/", UNIX_EPOCH)?;
    doc.flush()?;
    let doc = CompoundFile::open_strict(doc.into_inner())?;
    Ok(doc.into_inner().into_inner())
}

fn main() -> io::Result<()> {
    let dir = std::env::args_os().nth(1).expect("output directory");
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("difat.cfb"), large()?)?;
    for (number, version) in [(3, Version::V3), (4, Version::V4)] {
        for populated in [false, true] {
            let buffer = sample(version, populated)?;
            let mut doc = CompoundFile::open_strict(buffer)?;
            let streams: Vec<_> = doc.walk().filter(|item| item.is_stream()).collect();
            for item in streams {
                let mut bytes = vec![];
                doc.open_stream(item.path())?.read_to_end(&mut bytes)?;
                assert_eq!(item.len(), bytes.len() as u64);
            }
            let name = if populated { "storage" } else { "empty" };
            std::fs::write(
                dir.join(format!("{name}-v{number}.cfb")),
                doc.into_inner().into_inner(),
            )?;
        }
    }
    Ok(())
}
