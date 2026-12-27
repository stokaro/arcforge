//! Stream decoders other than gzip and zlib. A build that leaves these
//! formats out has `absent.rs` in place of this file.

mod blocks;
mod lz4;
mod lzop;
mod szdd;

use std::io::{self, BufRead as _, Read as _};

use super::super::lzw;
use super::{
    After, CHUNK, DecodeBudget, Input, LZ4_LEGACY_MAGIC, LZ4_MAGIC, LZIP_SIGNATURE, LZMA_STATE,
    Output, Place, StreamFailure, StreamFormat, XZ_MAGIC, ZSTD_MAGIC, ZstdDictionary, ZstdFrame,
    copy_member, grown_window, lzip_dictionary, lzip_memory, lzma_header, lzma_lc_lp, next_member,
    pass_end, xz_block_memory, xz_check,
};
pub(super) use lz4::Lz4Block;
#[cfg(test)]
pub(in crate::archive) use lz4::tests as lz4_tests;
pub(super) use lzop::LzopBlocks;
#[cfg(test)]
pub(in crate::archive) use lzop::tests as lzop_tests;

/// Decode one of these formats, as [`super::decode`] does.
pub(super) fn decode(
    format: StreamFormat,
    input: &mut Input<'_>,
    output: &mut Output<'_>,
    (dictionary_window, zstd_dictionary): (Option<u64>, Option<&ZstdDictionary>),
    from: Option<&Place>,
) -> Result<(u64, bool), StreamFailure> {
    match format {
        StreamFormat::Bzip2 => bzip2(input, output, from),
        StreamFormat::Xz => xz(input, output, dictionary_window, from),
        StreamFormat::LzmaAlone => lzma_alone(input, output),
        StreamFormat::Zstd => zstd(input, output, zstd_dictionary, from),
        StreamFormat::Brotli => brotli(input, output),
        StreamFormat::Lzip => lzip(input, output, dictionary_window),
        StreamFormat::Lz4 => lz4::decode(input, output, from),
        StreamFormat::Lzop => lzop::decode(input, output, from),
        StreamFormat::Szdd => szdd::decode(input, output),
        StreamFormat::Compress => compress(input, output),
        StreamFormat::DeflateRaw => raw_deflate(input, output),
        StreamFormat::Lzma2Raw => raw_lzma2(input, output, dictionary_window),
        StreamFormat::Gzip | StreamFormat::Zlib => {
            unreachable!("wrapped Deflate streams are decoded by the caller")
        }
    }
}

// Headerless streams ----------------------------------------------------

// The Rust Deflate backend keeps a 32 KiB history window and fixed Huffman
// tables. Reserve a full 64 KiB for the decoder before constructing it.
pub(super) const RAW_DEFLATE_MEMORY: u64 = 64 * 1024;
pub(super) const RAW_LZMA2_DICT: u32 = 8 * 1024 * 1024;

pub(super) fn raw_lzma2_memory() -> u64 {
    u64::from(lzma_rust2::lzma2_get_memory_usage(RAW_LZMA2_DICT)) * 1024
}

fn raw_deflate(
    input: &mut Input<'_>,
    output: &mut Output<'_>,
) -> Result<(u64, bool), StreamFailure> {
    use flate2::{Decompress, FlushDecompress, Status};

    output.budget.take(RAW_DEFLATE_MEMORY)?;
    let mut decoder = Decompress::new(false);
    let mut buffer = vec![0; CHUNK];
    loop {
        // Unlike gzip or zlib, no trailer follows the last Deflate block.
        // Require the decoder's own end signal, even at a buffer boundary.
        let bytes = input.available()?;
        let eof = bytes.is_empty();
        let before = (decoder.total_in(), decoder.total_out());
        let status = decoder
            .decompress(bytes, &mut buffer, FlushDecompress::None)
            .map_err(|_| StreamFailure::damaged("the Deflate data is invalid"))?;
        let read = (decoder.total_in() - before.0) as usize;
        let written = (decoder.total_out() - before.1) as usize;
        input.consume(read);
        output.write(&buffer[..written])?;
        if status == Status::StreamEnd {
            break;
        }
        if read == 0 && written == 0 {
            return Err(if eof {
                StreamFailure::Truncated
            } else {
                StreamFailure::damaged("the Deflate decoder made no progress")
            });
        }
    }
    end_raw(input)
}

fn raw_lzma2(
    input: &mut Input<'_>,
    output: &mut Output<'_>,
    dictionary: Option<u64>,
) -> Result<(u64, bool), StreamFailure> {
    let (dictionary, memory) = match dictionary {
        None => (RAW_LZMA2_DICT, raw_lzma2_memory()),
        Some(window) => {
            let window = u32::try_from(window).unwrap_or(u32::MAX);
            (window, output.budget.xz_memory(xz_block_memory(window)))
        }
    };
    output.budget.take(memory)?;
    let copied = {
        let mut decoder = lzma_rust2::Lzma2Reader::new(&mut *input, dictionary, None);
        copy_member(&mut decoder, output, &mut |_| {})
    };
    copied.map_err(|error| error.into_failure(input, lzma_error))?;
    end_raw(input)
}

/// Nothing in the file names a raw format, so any byte behind the data says
/// that the choice of the format was wrong.
fn end_raw(input: &mut Input<'_>) -> Result<(u64, bool), StreamFailure> {
    if !input.at_end()? {
        return Err(StreamFailure::TrailingData {
            offset: Some(input.position),
        });
    }
    Ok((1, false))
}

// bzip2 -----------------------------------------------------------------

fn bzip2(
    input: &mut Input<'_>,
    output: &mut Output<'_>,
    from: Option<&Place>,
) -> Result<(u64, bool), StreamFailure> {
    let mut members = 0;
    if let Some(&Place::Bzip2 { bit, level, crc }) = from {
        blocks::rest(input, output, (level, usize::from(bit), crc))?;
        members += 1;
        if !next_member(input, b"BZh")? {
            return Ok((members, true));
        }
    }
    loop {
        let head = input.peek(4)?;
        if StreamFormat::from_signature(head) != Some(StreamFormat::Bzip2) {
            if members > 0 && head.len() == 4 {
                input.after = Some(After::data(input.position));
                return Ok((members, true));
            }
            return Err(
                if b"BZh".starts_with(&head[..head.len().min(3)]) && head.len() < 4 {
                    StreamFailure::Truncated
                } else {
                    StreamFailure::damaged("the file does not start with a bzip2 signature")
                },
            );
        }
        input.consume(3);
        blocks::stream(input, output)?;
        members += 1;
        if !next_member(input, b"BZh")? {
            return Ok((members, true));
        }
    }
}

// XZ --------------------------------------------------------------------

fn xz_error(error: &io::Error) -> StreamFailure {
    let message = error.to_string();
    match error.kind() {
        io::ErrorKind::UnexpectedEof => StreamFailure::Truncated,
        io::ErrorKind::OutOfMemory => StreamFailure::limit("decoder memory"),
        io::ErrorKind::Unsupported => StreamFailure::Unsupported {
            detail: format!("the XZ stream uses a feature this build does not decode: {message}"),
        },
        _ if message.contains("index unpadded size")
            || message.contains("index uncompressed size") =>
        {
            StreamFailure::CheckMismatch { check: "XZ index" }
        }
        _ if message.contains("checksum mismatch") || message.contains("CRC32 mismatch") => {
            StreamFailure::CheckMismatch { check: "XZ check" }
        }
        _ => StreamFailure::damaged(message),
    }
}

/// What stopped an XZ stream: a block whose dictionary needs more memory
/// than the caller allows, named with the amount, or [`xz_error`].
fn xz_failure(
    decoder: &lzma_rust2::XzStream,
    error: &io::Error,
    budget: &DecodeBudget<'_>,
) -> StreamFailure {
    if error.kind() == io::ErrorKind::OutOfMemory
        && let Some(kib) = decoder.memory_usage()
    {
        let needed = budget.xz_memory(u64::from(kib) * 1024);
        return StreamFailure::Memory {
            needed,
            limit: budget.memory.refusal(needed),
        };
    }
    xz_error(error)
}

/// Decode XZ streams one at a time, so each stream's check type is seen:
/// the data is checked only when every stream has a check. XzStream also
/// compares every index record with the block it describes. Between
/// streams only padding in groups of four zero bytes is accepted.
fn xz(
    input: &mut Input<'_>,
    output: &mut Output<'_>,
    dictionary_window: Option<u64>,
    mut from: Option<&Place>,
) -> Result<(u64, bool), StreamFailure> {
    let header = input.peek(12)?;
    if from.is_none() && xz_check(header).is_none() {
        return Err(
            if header.len() < 12 && header.starts_with(&XZ_MAGIC[..header.len().min(6)]) {
                StreamFailure::Truncated
            } else {
                StreamFailure::damaged("the file does not start with an XZ stream header")
            },
        );
    }
    // The decoder compares each block's dictionary with this limit before
    // it allocates the block's window. The window grows with the data, so
    // with a recorded size, or an output bound, within what the caller
    // allows no block can take more, whatever its dictionary.
    let budget = output.budget;
    let allowance = budget.memory.allowance();
    let memory = match budget.data_bound(None) {
        Some(size) if grown_window(size).saturating_add(LZMA_STATE) <= allowance => u32::MAX,
        _ => u32::try_from(allowance / 1024).unwrap_or(u32::MAX - 1),
    };
    let mut buffer = vec![0; CHUNK];
    let mut streams = 0_u64;
    let mut checked = true;
    loop {
        let mut decoder = lzma_rust2::XzStream::new_mem_limit(false, memory);
        if let Some(window) = dictionary_window {
            decoder
                .set_dictionary_limit(u32::try_from(window).unwrap_or(u32::MAX))
                .map_err(|error| xz_error(&error))?;
        }
        decoder
            .set_stop_after_stream_header(true)
            .map_err(|error| xz_error(&error))?;
        decoder.set_stop_between_blocks(true);
        let mut header_seen = false;
        if let Some(&Place::Xz { check, blocks }) = from.take() {
            decoder
                .resume(check, blocks)
                .map_err(|error| xz_error(&error))?;
        }
        loop {
            let available = input.available()?;
            let action = if available.is_empty() {
                lzma_rust2::Action::Finish
            } else {
                lzma_rust2::Action::Run
            };
            let result = decoder
                .process(available, &mut buffer, action)
                .map_err(|error| xz_failure(&decoder, &error, &budget))?;
            input.consume(result.bytes_consumed);
            output.write(&buffer[..result.bytes_produced])?;
            if !header_seen && decoder.streams_started() > 0 {
                header_seen = true;
                checked &= decoder.check_type() != Some(lzma_rust2::CheckType::None);
            }
            if result.status == lzma_rust2::Status::StreamEnd {
                break;
            }
            if let Some((check, blocks)) = decoder.between_blocks() {
                let check = check as u8;
                output.point(input.position, || Place::Xz { check, blocks });
            }
            if action == lzma_rust2::Action::Finish
                && result.bytes_consumed == 0
                && result.bytes_produced == 0
            {
                return Err(StreamFailure::Truncated);
            }
        }
        streams += 1;
        let padding = input.position;
        let mut zeros = 0_u64;
        loop {
            let bytes = input.available()?;
            let run = bytes.iter().take_while(|&&byte| byte == 0).count();
            let done = bytes.is_empty() || run < bytes.len();
            input.consume(run);
            zeros += run as u64;
            if done {
                break;
            }
        }
        let next = input.peek(XZ_MAGIC.len())?;
        if next.is_empty() && zeros.is_multiple_of(4) {
            return Ok((streams, checked));
        }
        if !zeros.is_multiple_of(4) {
            input.after = Some(After::data(padding));
            return Ok((streams, checked));
        }
        if next == XZ_MAGIC {
            continue;
        }
        if next.len() < XZ_MAGIC.len() && XZ_MAGIC.starts_with(next) {
            return Err(StreamFailure::Truncated);
        }
        input.after = Some(After::data(input.position));
        return Ok((streams, checked));
    }
}

fn lzma_error(error: &io::Error) -> StreamFailure {
    match error.kind() {
        io::ErrorKind::UnexpectedEof => StreamFailure::Truncated,
        io::ErrorKind::OutOfMemory => StreamFailure::limit("decoder memory"),
        io::ErrorKind::Unsupported => StreamFailure::Unsupported {
            detail: error.to_string(),
        },
        _ => StreamFailure::damaged(format!("the LZMA data is invalid: {error}")),
    }
}

fn lzma_alone(
    input: &mut Input<'_>,
    output: &mut Output<'_>,
) -> Result<(u64, bool), StreamFailure> {
    let header = input.peek(13)?;
    let (properties, dictionary, size) = lzma_header(header).ok_or_else(|| {
        if header.len() < 13 {
            StreamFailure::Truncated
        } else {
            StreamFailure::damaged("the file does not start with an LZMA header")
        }
    })?;
    // The decoder grows its window with the data, so a declared size
    // bounds it.
    output.budget.take(output.budget.lzma_alone_memory(
        u64::from(dictionary),
        size,
        lzma_lc_lp(properties),
    ))?;
    let mut decoder = lzma_rust2::LzmaReader::new_mem_limit(&mut *input, u32::MAX, None)
        .map_err(|error| lzma_error(&error))?;
    // At a declared size, require the range coder's finished state, as
    // liblzma does, and accept an end marker after the last byte.
    decoder.set_relaxed_end_condition(false);
    let copied = copy_member(&mut decoder, output, &mut |_| {});
    let (_, unused) = decoder.into_parts();
    let unused = unused.to_vec();
    input.unread(&unused);
    let written = copied.map_err(|error| error.into_failure(input, lzma_error))?;
    if size.is_some_and(|size| size != written) {
        return Err(StreamFailure::CheckMismatch {
            check: "LZMA declared size",
        });
    }
    pass_end(input)?;
    Ok((1, false))
}

fn lzip(
    input: &mut Input<'_>,
    output: &mut Output<'_>,
    dictionary_window: Option<u64>,
) -> Result<(u64, bool), StreamFailure> {
    let mut members = 0;
    loop {
        let start = input.position;
        let header = input.peek(6)?;
        let dictionary = match lzip_dictionary(header) {
            Some(dictionary) => dictionary,
            None if members == 0 => {
                return Err(
                    if header.len() < 6
                        && header.starts_with(&LZIP_SIGNATURE[..header.len().min(4)])
                    {
                        StreamFailure::Truncated
                    } else if header.len() >= 5 && header[..4] == *LZIP_SIGNATURE && header[4] != 1
                    {
                        StreamFailure::Unsupported {
                            detail: format!(
                                "lzip version {}; only version 1 is defined",
                                header[4]
                            ),
                        }
                    } else {
                        StreamFailure::damaged("the file does not start with a valid lzip header")
                    },
                );
            }
            // A member starts here and its header is cut off, or its other
            // fields say that it is none.
            None if header.len() < 6 => return Err(StreamFailure::Truncated),
            None => {
                input.after = Some(After::data(start));
                return Ok((members, true));
            }
        };
        output.point(start, || Place::Member);
        // A member holds no more than the payload, so a dictionary larger
        // than that is cut to it, and the window never grows past it.
        let window = output.budget.bounded_lzip_window(u64::from(dictionary));
        let window = dictionary_window.map_or(window, |bound| window.min(bound));
        output.budget.take(lzip_memory(window))?;
        let window = u32::try_from(window).unwrap_or(dictionary).min(dictionary);
        input.consume(6);
        let mut crc = crc32fast::Hasher::new();
        // lzip fixes lc 3, lp 0 and pb 2, and always writes an end marker.
        let mut decoder = lzma_rust2::LzmaReader::new(&mut *input, u64::MAX, 3, 0, 2, window, None)
            .map_err(|error| lzma_error(&error))?;
        let copied = copy_member(&mut decoder, output, &mut |chunk| crc.update(chunk));
        let (_, unused) = decoder.into_parts();
        let unused = unused.to_vec();
        input.unread(&unused);
        let size = copied.map_err(|error| error.into_failure(input, lzma_error))?;
        let mut trailer = [0; 20];
        input.read_exact_or_truncated(&mut trailer)?;
        if u32::from_le_bytes(trailer[..4].try_into().unwrap_or_default()) != crc.finalize() {
            return Err(StreamFailure::CheckMismatch {
                check: "lzip CRC-32",
            });
        }
        if u64::from_le_bytes(trailer[4..12].try_into().unwrap_or_default()) != size {
            return Err(StreamFailure::CheckMismatch {
                check: "lzip data size",
            });
        }
        if u64::from_le_bytes(trailer[12..20].try_into().unwrap_or_default())
            != input.position - start
        {
            return Err(StreamFailure::CheckMismatch {
                check: "lzip member size",
            });
        }
        members += 1;
        if !next_member(input, LZIP_SIGNATURE)? {
            return Ok((members, true));
        }
    }
}

// Zstandard -------------------------------------------------------------

/// Whether the tables of a dictionary with the right magic number and ID
/// decode, as ruzstd reads them.
pub(super) fn check_zstd_dictionary(bytes: &[u8]) -> Result<(), String> {
    ruzstd::decoding::Dictionary::decode_dict(bytes)
        .map(drop)
        .map_err(|error| error.to_string())
}

fn zstd_error(error: &ruzstd::decoding::errors::FrameDecoderError) -> StreamFailure {
    use ruzstd::decoding::errors::FrameDecoderError as E;
    let message = error.to_string();
    match error {
        E::DictNotProvided { dict_id } => StreamFailure::NeedsDictionary { id: Some(*dict_id) },
        E::WindowSizeTooBig { .. } => StreamFailure::limit("decoder memory"),
        _ if ends_early(error) => StreamFailure::Truncated,
        _ if message.contains("failed to fill whole buffer")
            || message.contains("UnexpectedEof")
            || message.contains("unexpected end") =>
        {
            StreamFailure::Truncated
        }
        _ => StreamFailure::damaged(message),
    }
}

/// Whether the input ending early is among an error's causes.
fn ends_early(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut cause = Some(error);
    while let Some(current) = cause {
        if current
            .downcast_ref::<io::Error>()
            .is_some_and(|error| error.kind() == io::ErrorKind::UnexpectedEof)
        {
            return true;
        }
        cause = current.source();
    }
    false
}

fn zstd_read_error(error: &io::Error) -> StreamFailure {
    let message = error.to_string();
    if error.kind() == io::ErrorKind::UnexpectedEof
        || message.contains("failed to fill whole buffer")
    {
        StreamFailure::Truncated
    } else {
        StreamFailure::damaged(message)
    }
}

/// A decoder started on the frame at the input, after checking the memory
/// its window takes. A frame that records a content size smaller than its
/// window is read as a single segment, with the content size as its
/// window, since a frame holds no more than its content. Equivalent for
/// every frame that keeps to its content size; one that does not fails
/// either way.
///
/// The decoder is new for each frame, so an earlier frame's buffer is
/// freed first. A decoder that was given the chosen dictionary is kept for
/// the frames after it instead, and the second value says so: the
/// dictionary is parsed once for the stream, and each frame that names it
/// starts from a copy of its content. That decoder keeps the largest window
/// a frame had, which the same limit allowed. It is reset on a copy of the header before the reset that
/// starts the frame: ruzstd then reserves the whole window at once, where
/// a first reset would grow it by doubling, holding the old and the new
/// buffer while it copies.
fn zstd_start(
    input: &mut Input<'_>,
    budget: &DecodeBudget<'_>,
    dictionary: Option<&ZstdDictionary>,
    kept: Option<ruzstd::decoding::FrameDecoder>,
) -> Result<(ruzstd::decoding::FrameDecoder, bool), StreamFailure> {
    let frame = ZstdFrame::parse(input.peek(ZstdFrame::MAX_LENGTH)?);
    // The chosen dictionary, for a frame that names it. A frame naming
    // another one fails as needing it.
    let named = dictionary.filter(|dictionary| {
        frame.is_some_and(|frame| frame.dictionary_id == Some(dictionary.id()))
    });
    let holds = kept.is_some() || named.is_some();
    let mut decoder = match kept {
        Some(decoder) => decoder,
        None => {
            let mut decoder = ruzstd::decoding::FrameDecoder::new();
            if let Some(dictionary) = named {
                let parsed = ruzstd::decoding::Dictionary::decode_dict(dictionary.bytes())
                    .map_err(|error| StreamFailure::damaged(error.to_string()))?;
                decoder
                    .add_dict(parsed)
                    .map_err(|error| StreamFailure::damaged(error.to_string()))?;
            }
            decoder
        }
    };
    let held = dictionary.filter(|_| holds);
    let reset = match frame {
        Some(frame) => {
            budget.take(
                frame
                    .memory()
                    .saturating_add(held.map_or(0, ZstdDictionary::memory)),
            )?;
            decoder.set_max_window_size(frame.window_kept());
            let rewrite =
                !frame.single_segment && frame.content_size.is_some_and(|size| size < frame.window);
            let mut header = input.peek(frame.length)?.to_vec();
            if rewrite {
                header[4] |= 0x20;
                header.remove(5);
            }
            decoder.reset(header.as_slice()).and_then(|()| {
                if rewrite {
                    input.consume(frame.length);
                    decoder.reset(header.as_slice())
                } else {
                    decoder.reset(&mut *input)
                }
            })
        }
        // A header cut short or malformed: the decoder says why, under
        // the allowance.
        None => {
            decoder.set_max_window_size(budget.memory.allowance());
            decoder.reset(&mut *input)
        }
    };
    reset
        .map(|()| (decoder, holds))
        .map_err(|error| input.take_stop().unwrap_or_else(|| zstd_error(&error)))
}

/// Pass over a skippable frame of Zstandard and LZ4. The input is at its magic
/// number.
fn skip_frame(input: &mut Input<'_>) -> Result<(), StreamFailure> {
    let mut header = [0; 8];
    input.read_exact_or_truncated(&mut header)?;
    let [_, _, _, _, a, b, c, d] = header;
    let mut remaining = u64::from(u32::from_le_bytes([a, b, c, d]));
    while remaining > 0 {
        let available = input.available()?;
        if available.is_empty() {
            return Err(StreamFailure::Truncated);
        }
        let take = available.len().min(remaining as usize);
        input.consume(take);
        remaining -= take as u64;
    }
    input.skipped += 1;
    Ok(())
}

fn zstd(
    input: &mut Input<'_>,
    output: &mut Output<'_>,
    dictionary: Option<&ZstdDictionary>,
    from: Option<&Place>,
) -> Result<(u64, bool), StreamFailure> {
    // Behind a skippable frame there can be LZ4, see below.
    if let Some(Place::Lz4(_)) = from {
        return lz4::decode(input, output, from);
    }
    let mut frames = 0;
    let mut checked = true;
    let mut first = true;
    let mut kept = None;
    loop {
        let offset = input.position;
        let head = input.peek(4)?.to_vec();
        if head.is_empty() && !first {
            return Ok((frames, checked && frames > 0));
        }
        let magic =
            (head.len() == 4).then(|| u32::from_le_bytes([head[0], head[1], head[2], head[3]]));
        match magic {
            Some(ZSTD_MAGIC) => {}
            Some(0x184d_2a50..=0x184d_2a5f) => {
                skip_frame(input)?;
                first = false;
                continue;
            }
            // A large skippable frame hides from the detection what follows it.
            Some(LZ4_MAGIC | LZ4_LEGACY_MAGIC) if (!first || from.is_some()) && frames == 0 => {
                return lz4::decode(input, output, None);
            }
            _ if first => {
                return Err(if head.len() < 4 && !head.is_empty() {
                    StreamFailure::Truncated
                } else {
                    StreamFailure::damaged("the file does not start with a Zstandard frame")
                });
            }
            _ if (1..4).contains(&head.len()) && ZSTD_MAGIC.to_le_bytes().starts_with(&head) => {
                return Err(StreamFailure::Truncated);
            }
            _ => {
                pass_end(input)?;
                return Ok((frames, checked && frames > 0));
            }
        }
        first = false;
        output.point(offset, || Place::Member);
        // The frame header descriptor says whether the frame records its
        // content size; ruzstd reports an absent size as zero.
        let declares_size = input
            .peek(5)?
            .get(4)
            .is_some_and(|&descriptor| descriptor >> 6 != 0 || descriptor & 0x20 != 0);
        let frame_start = output.written;
        let (mut decoder, holds) = zstd_start(input, &output.budget, dictionary, kept.take())?;
        let mut chunk = vec![0; CHUNK];
        loop {
            if !decoder.is_finished()
                && let Err(error) = decoder.decode_blocks(
                    &mut *input,
                    ruzstd::decoding::BlockDecodingStrategy::UptoBytes(CHUNK),
                )
            {
                return Err(input.take_stop().unwrap_or_else(|| zstd_error(&error)));
            }
            loop {
                let count = decoder.read(&mut chunk).map_err(|error| {
                    input.take_stop().unwrap_or_else(|| zstd_read_error(&error))
                })?;
                if count == 0 {
                    break;
                }
                output.write(&chunk[..count])?;
            }
            if decoder.is_finished() && decoder.can_collect() == 0 {
                break;
            }
        }
        match (
            decoder.get_checksum_from_data(),
            decoder.get_calculated_checksum(),
        ) {
            (Some(stored), Some(calculated)) if stored != calculated => {
                return Err(StreamFailure::CheckMismatch {
                    check: "Zstandard content checksum",
                });
            }
            (Some(_), _) => {}
            (None, _) => checked = false,
        }
        if declares_size && output.written - frame_start != decoder.content_size() {
            return Err(StreamFailure::CheckMismatch {
                check: "Zstandard frame content size",
            });
        }
        if holds {
            kept = Some(decoder);
        }
        frames += 1;
    }
}

// Brotli ----------------------------------------------------------------

fn brotli(input: &mut Input<'_>, output: &mut Output<'_>) -> Result<(u64, bool), StreamFailure> {
    use brotli::{BrotliDecompressStream, BrotliResult, BrotliState, HeapAlloc, HuffmanCode};

    // A strict state refuses the large-window extension, so the window is
    // at most 16 MiB.
    let mut state = BrotliState::new_strict(
        HeapAlloc::<u8>::default(),
        HeapAlloc::<u32>::default(),
        HeapAlloc::<HuffmanCode>::default(),
    );
    let mut buffer = vec![0; CHUNK];
    let mut total_out = 0;
    loop {
        let available = input.available()?;
        let ended = available.is_empty();
        let mut available_in = available.len();
        let mut input_offset = 0;
        let mut available_out = buffer.len();
        let mut output_offset = 0;
        let result = BrotliDecompressStream(
            &mut available_in,
            &mut input_offset,
            available,
            &mut available_out,
            &mut output_offset,
            &mut buffer,
            &mut total_out,
            &mut state,
        );
        input.consume(input_offset);
        output.write(&buffer[..output_offset])?;
        match result {
            BrotliResult::ResultSuccess => {
                pass_end(input)?;
                return Ok((1, false));
            }
            BrotliResult::NeedsMoreOutput => {}
            BrotliResult::NeedsMoreInput if ended => return Err(StreamFailure::Truncated),
            BrotliResult::NeedsMoreInput => {}
            BrotliResult::ResultFailure => {
                return Err(StreamFailure::damaged(format!(
                    "the Brotli data is invalid ({:?})",
                    state.error_code
                )));
            }
        }
    }
}

// Unix compress -----------------------------------------------------------

fn compress(input: &mut Input<'_>, output: &mut Output<'_>) -> Result<(u64, bool), StreamFailure> {
    lzw::decode(input, &mut |bytes| output.write(bytes)).map_err(|failure| match failure {
        lzw::Failure::Stop(failure) => failure,
        lzw::Failure::Read(error) => input.failure(&error),
    })?;
    Ok((1, false))
}
