//! What a build that reads only ZIP and `.tar.gz` has in place of the other
//! stream decoders.

use super::{Input, Output, Place, StreamFailure, StreamFormat, ZstdDictionary};

pub(super) fn decode(
    format: StreamFormat,
    _input: &mut Input<'_>,
    _output: &mut Output<'_>,
    _options: (Option<u64>, Option<&ZstdDictionary>),
    _from: Option<&Place>,
) -> Result<(u64, bool), StreamFailure> {
    Err(StreamFailure::Unsupported {
        detail: format!(
            "this edition of ArcForge does not decode a {}",
            format.label()
        ),
    })
}

/// This edition decodes no Zstandard frame, so it takes no dictionary.
pub(super) fn check_zstd_dictionary(_bytes: &[u8]) -> Result<(), String> {
    Err("this edition of ArcForge does not decode Zstandard".into())
}
