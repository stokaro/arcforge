//! Method 1: runs of one byte, as BinHex writes them. `90 count` repeats the
//! byte before it, and `90 00` is the byte 90 itself.
use super::fork::{Io, Stop};

const MARKER: u8 = 0x90;

pub(super) fn decode(io: &mut Io<'_, '_>) -> Result<(), Stop> {
    let mut last = 0;
    while io.left() > 0 {
        let byte = io.byte()?;
        if byte != MARKER {
            last = byte;
            io.put(byte)?;
            continue;
        }
        match io.byte()? {
            0 => {
                last = MARKER;
                io.put(MARKER)?;
            }
            1 => return Err(Stop::Damaged("it has a run of one byte")),
            // The count includes the byte that is out already.
            count => io.run(last, (u64::from(count) - 1).min(io.left()))?,
        }
    }
    Ok(())
}
