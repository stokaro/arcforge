//! What a build that reads only ZIP and `.tar.gz` has in place of the other
//! stream decoders.

use super::{Input, Output, StreamFailure, StreamFormat};

pub(super) fn decode(
    format: StreamFormat,
    _input: &mut Input<'_>,
    _output: &mut Output<'_>,
) -> Result<(u64, bool), StreamFailure> {
    Err(StreamFailure::Unsupported {
        detail: format!(
            "this edition of ArcForge does not decode a {}",
            format.label()
        ),
    })
}
