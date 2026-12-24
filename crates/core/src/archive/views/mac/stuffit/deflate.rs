//! Method 14: Deflate data without a header. The description that the other
//! methods come from knows no archive of StuffIt itself with it.
use super::fork::{Io, Stop};
use flate2::{Decompress, FlushDecompress, Status};

const ROOM: usize = 32768;
/// The state of the decoder with its window, and the room for its output.
pub(super) const WORKSPACE: u64 = 128 * 1024 + ROOM as u64;

pub(super) fn decode(io: &mut Io<'_, '_>) -> Result<(), Stop> {
    let mut decoder = Decompress::new(false);
    let mut room = vec![0; ROOM];
    loop {
        let input = io.peek()?;
        let at_end = input.is_empty();
        let (before, written) = (decoder.total_in(), decoder.total_out());
        let status = decoder
            .decompress(input, &mut room, FlushDecompress::None)
            .map_err(|_| Stop::Damaged("it is not Deflate data"))?;
        let used = (decoder.total_in() - before) as usize;
        let given = (decoder.total_out() - written) as usize;
        io.take(used);
        io.write(&room[..given])?;
        if status == Status::StreamEnd {
            return Ok(());
        }
        if used == 0 && given == 0 {
            return Err(Stop::Damaged(if at_end {
                "its packed bytes end too early"
            } else {
                "it is not Deflate data"
            }));
        }
    }
}
