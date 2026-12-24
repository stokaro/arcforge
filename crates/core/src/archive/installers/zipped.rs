//! The files of a ZIP that an installer packs.

use std::io::{BufReader, Read};

use flate2::bufread::DeflateDecoder;

use super::{Checked, Member, Written, codec_name, invalid};
use crate::archive::ArchiveError;
use crate::archive::members::CHUNK;
use crate::archive::provider::embedded::EmbeddedFile;

const METHOD_STORED: u16 = 0;
const METHOD_DEFLATE: u16 = 8;

/// The member that `file` is. `base` is where its ZIP starts.
pub(super) fn member<B>(file: EmbeddedFile, base: u64, body: B) -> Member<B> {
    let directory = file.is_directory();
    let refusal = if directory {
        None
    } else if file.is_encrypted() {
        Some("the file is encrypted, and ArcForge does not decrypt the files of installers".into())
    } else if !matches!(file.method, METHOD_STORED | METHOD_DEFLATE) {
        Some(format!(
            "the file is compressed with {}, and ArcForge reads stored and Deflate files of installers",
            codec_name(file.method)
        ))
    } else {
        None
    };
    Member {
        utf8: file.is_utf8(),
        own: false,
        directory,
        encrypted: file.is_encrypted(),
        size: if directory { 0 } else { file.size },
        packed: file.packed,
        at: base + file.header,
        crc32: (!directory).then_some(file.crc32),
        codec: (!directory).then(|| codec_name(file.method)),
        written: Written::Dos {
            date: file.date,
            time: file.time,
        },
        refusal,
        body,
        name: file.name,
    }
}

/// Decode the `packed` bytes that `input` gives next.
pub(super) fn decode(
    input: &mut dyn Read,
    method: u16,
    packed: u64,
    output: &mut Checked<'_>,
) -> Result<(), ArchiveError> {
    let mut input = input.take(packed);
    match method {
        METHOD_STORED => output.copy(&mut input),
        METHOD_DEFLATE => {
            let input = BufReader::with_capacity(CHUNK, input);
            output.copy(&mut DeflateDecoder::new(input))
        }
        _ => Err(invalid(output.name, "a file has an unknown method")),
    }
}
