//! Where a Linux or macOS program ends. The free edition reads no archive
//! after one.

use super::super::ArchiveError;
use super::super::provider::BudgetReader;
use super::super::views::objects::{Order, mach_order};
use super::read;

/// The most bytes of the load commands of a macOS program that are read.
const COMMANDS: u64 = 4 << 20;
/// The most programs for one kind of processor each in a universal one.
const SLICES: u64 = 64;

/// Where a Linux or macOS program ends, by its headers: behind its segments
/// and the table of its sections. `None` when they do not say it.
pub(in crate::archive) fn end_of_object(
    reader: &mut BudgetReader,
) -> Result<Option<u64>, ArchiveError> {
    let Some(header) = read(reader, 0, 64)? else {
        return Ok(None);
    };
    let end = if let Some(order) = Order::elf(&header) {
        end_of_elf(reader, &header, order)?
    } else if let Some(order) = mach_order(&header, true) {
        end_of_slices(reader, &header, order)?
    } else {
        end_of_mach(reader, &header)?
    };
    // No program is only its header.
    Ok(end.filter(|&end| end > 64))
}

fn end_of_elf(
    reader: &mut BudgetReader,
    header: &[u8],
    order: Order,
) -> Result<Option<u64>, ArchiveError> {
    let half = |small, large| order.half(header, order.choose(small, large));
    let sections = order.address(header, order.choose(32, 40));
    let table = sections.checked_add(half(46, 58) * half(48, 60));
    let (size, count) = (half(42, 54), half(44, 56));
    if count == 0 {
        return Ok(table);
    }
    if size != order.choose(32, 56) as u64 {
        return Ok(None);
    }
    let at = order.address(header, order.choose(28, 32));
    let segments = read(reader, at, (size * count) as usize)?;
    Ok(segments.and_then(|segments| {
        segments
            .chunks(size as usize)
            .map(|segment| {
                let at = order.address(segment, order.choose(4, 8));
                at.checked_add(order.address(segment, order.choose(16, 32)))
            })
            .try_fold(table?, |end, segment| Some(end.max(segment?)))
    }))
}

/// The end of the last program in a universal one.
fn end_of_slices(
    reader: &mut BudgetReader,
    header: &[u8],
    order: Order,
) -> Result<Option<u64>, ArchiveError> {
    let count = order.word(header, 4);
    // A Java class starts with the same bytes, and has its version here.
    if count > SLICES {
        return Ok(None);
    }
    let size = order.choose(20, 32);
    let slices = read(reader, 8, size * count as usize)?;
    Ok(slices.and_then(|slices| {
        slices
            .chunks(size)
            .map(|slice| {
                let length = order.address(slice, order.choose(12, 16));
                order.address(slice, 8).checked_add(length)
            })
            .try_fold(0, |end, slice| Some(end.max(slice?)))
    }))
}

/// The end of a macOS program. Its signature is in a segment.
fn end_of_mach(reader: &mut BudgetReader, header: &[u8]) -> Result<Option<u64>, ArchiveError> {
    let Some(order) = mach_order(header, false) else {
        return Ok(None);
    };
    let size = order.word(header, 20);
    let start = order.choose(28, 32) as u64;
    if size > COMMANDS {
        return Ok(None);
    }
    let Some(commands) = read(reader, start, size as usize)? else {
        return Ok(None);
    };
    let mut end = start + size;
    let mut rest = &commands[..];
    for _ in 0..order.word(header, 16) {
        let Some(size) = (rest.len() >= 8).then(|| order.word(rest, 4) as usize) else {
            return Ok(None);
        };
        if size < 8 || size > rest.len() {
            return Ok(None);
        }
        let (command, next) = rest.split_at(size);
        rest = next;
        if order.word(command, 0) != order.choose(1, 0x19) as u64 {
            continue;
        }
        if size < order.choose(56, 72) {
            return Ok(None);
        }
        let at = order.address(command, order.choose(32, 40));
        let Some(segment) = at.checked_add(order.address(command, order.choose(36, 48))) else {
            return Ok(None);
        };
        end = end.max(segment);
    }
    Ok(Some(end))
}

#[cfg(test)]
mod tests {
    use super::super::tests::with_reader;
    use super::*;

    macro_rules! sample {
        ($file:literal) => {
            include_bytes!(concat!(
                "../../../../../tests/fixtures/object-views/",
                $file
            ))
            .as_slice()
        };
    }

    #[test]
    fn the_end_of_a_linux_or_macos_program_comes_from_its_headers() {
        for (bytes, end) in [
            (sample!("linux.bin"), 464),
            (sample!("linux32.bin"), 324),
            // An object file has its names behind its segment.
            (sample!("silicon.bin"), 392),
            (sample!("intel32.bin"), 244),
            (sample!("universal.bin"), 16_824),
            (sample!("program.bin"), 0),
        ] {
            let more = [bytes, &[7; 90]].concat();
            let end = Some(end).filter(|&end| end > 0);
            assert_eq!(with_reader(&more, end_of_object), end);
        }
        // A Java class starts as a universal program does.
        let class = [&b"\xca\xfe\xba\xbe\0\0\0\x41"[..], &[1; 90]].concat();
        assert_eq!(with_reader(&class, end_of_object), None);
    }

    #[test]
    fn changed_and_cut_headers_of_linux_and_macos_programs_end_the_search() {
        for original in [
            sample!("linux.bin"),
            sample!("linux32.bin"),
            sample!("silicon.bin"),
            sample!("intel32.bin"),
        ] {
            for at in 0..original.len() {
                for mask in [1, 0x80, 0xff] {
                    let mut bytes = original.to_vec();
                    bytes[at] ^= mask;
                    let end = with_reader(&bytes, end_of_object);
                    assert!(end.is_none_or(|end| end > 64));
                }
            }
            for length in 0..original.len() {
                with_reader(&original[..length], end_of_object);
            }
        }
    }
}
