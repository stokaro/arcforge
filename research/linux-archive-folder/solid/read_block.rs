//! Decode this experiment's single unfiltered LZMA2 block to standard output.
use lzma_rust2::Lzma2Reader;
use std::io::{self, Read, Write};

fn main() -> io::Result<()> {
    let source = std::fs::File::open("block.lzma2")?;
    let mut decoder = Lzma2Reader::new(io::BufReader::with_capacity(65_536, source), 1 << 20, None);
    let mut data = vec![0; 65_536];
    let mut output = io::stdout().lock();
    let mut total = 0u64;
    loop {
        let n = decoder.read(&mut data)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        output.write_all(&data[..n])?;
    }
    assert_eq!(total, (200 << 20) + 65_536);
    output.flush()
}
