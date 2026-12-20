//! Check the artwork that will be copied or linked into a desktop package.
//! A 256 px icon for 128 pt at 2x and one for 256 pt at 1x are distinct.
use super::{GROUPS, application_icon_files};
use crate::{Result, variant::Variant};
use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::Path;

pub(in crate::package) fn verify_inputs(root: &Path, target: &str, variant: Variant) -> Result<()> {
    for (source, destination) in application_icon_files(target, variant) {
        let path = root.join(source);
        let bytes = load(&path)?;
        let check = match path.extension().and_then(|ext| ext.to_str()) {
            Some("icns") => mac_slots(&bytes),
            Some("png") => {
                let size = destination
                    .split('/')
                    .find_map(|name| {
                        let (width, height) = name.split_once('x')?;
                        width.parse::<u32>().ok().filter(|_| width == height)
                    })
                    .ok_or_else(|| format!("no size for {destination}"))?;
                png(&bytes, size)
            }
            Some("ico") => {
                let standalone = windows_directory(&bytes, None)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                let resource = root.join("assets/brand/arcforge.res");
                windows_resources(&load(&resource)?, &standalone)
                    .map_err(|e| format!("{}: {e}", resource.display()))?;
                continue;
            }
            _ => Ok(()),
        };
        check.map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

fn load(path: &Path) -> Result<Vec<u8>> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.is_empty() {
        return Err(format!("{} is empty", path.display()).into());
    }
    Ok(bytes)
}

fn png(bytes: &[u8], side: u32) -> Result<()> {
    let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info()?;
    if reader.info().size() != (side, side) {
        return Err(format!(
            "expected {side} × {side} px, found {:?}",
            reader.info().size()
        )
        .into());
    }
    let size = reader
        .output_buffer_size()
        .filter(|n| *n <= 1024 * 1024 * 8)
        .ok_or("oversized icon")?;
    reader.next_frame(&mut vec![0; size])?;
    Ok(())
}

fn field<const N: usize>(data: &[u8], offset: usize) -> Result<[u8; N]> {
    data.get(offset..)
        .and_then(|bytes| bytes.first_chunk().copied())
        .ok_or_else(|| "incomplete icon data".into())
}

// iconutil encodes the four planes independently. Count each plane without
// allocating an image. A packet cannot span two planes or leave bytes unused.
fn compact_argb(mut packets: &[u8], side: u32) -> Result<()> {
    for _ in 0..4 {
        let mut remaining = side * side;
        while remaining != 0 {
            let (&control, data) = packets.split_first().ok_or("short ARGB plane")?;
            let (pixels, bytes) = if control < 128 {
                (u32::from(control) + 1, usize::from(control) + 1)
            } else {
                (u32::from(control - 128) + 3, 1)
            };
            remaining = remaining
                .checked_sub(pixels)
                .ok_or("oversized ARGB plane")?;
            packets = data.get(bytes..).ok_or("incomplete ARGB packet")?;
        }
    }
    if !packets.is_empty() {
        return Err("unused ARGB data".into());
    }
    Ok(())
}

fn mac_slots(bytes: &[u8]) -> Result<()> {
    if !bytes.starts_with(b"icns") || u32::from_be_bytes(field(bytes, 4)?) as usize != bytes.len() {
        return Err("invalid ICNS header".into());
    }
    let mut remaining = &bytes[8..];
    let mut slots = BTreeMap::new();
    while !remaining.is_empty() {
        let tag = std::str::from_utf8(remaining.get(..4).ok_or("short ICNS tag")?)?;
        let length = u32::from_be_bytes(field(remaining, 4)?) as usize;
        let payload = remaining
            .get(8..length)
            .ok_or("invalid ICNS block length")?;
        if slots.insert(tag, payload).is_some() {
            return Err(format!("duplicate ICNS representation {tag}").into());
        }
        remaining = &remaining[length..];
    }
    // iconutil writes the small 1x slots in the system's compact ARGB format.
    for (name, px) in [
        ("ic04", 16),
        ("ic05", 32),
        ("ic07", 128),
        ("ic08", 256),
        ("ic09", 512),
        ("ic11", 32),
        ("ic12", 64),
        ("ic13", 256),
        ("ic14", 512),
        ("ic10", 1024),
    ] {
        let data = slots
            .get(name)
            .ok_or_else(|| format!("missing {name} ({px} px)"))?;
        let result = match (name, data.strip_prefix(b"ARGB")) {
            ("ic04" | "ic05", Some(packets)) => compact_argb(packets, px),
            _ => png(data, px),
        };
        result.map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}

// ICO stores an offset per image. The linked RT_GROUP_ICON instead names a
// separate RT_ICON, so a directory entry alone does not prove a size ships.
const WINDOWS: [u32; 17] = [
    16, 20, 24, 28, 30, 32, 36, 40, 44, 48, 60, 64, 72, 80, 96, 128, 256,
];

fn word(bytes: &[u8], offset: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(field(bytes, offset)?) as usize)
}

fn windows_directory<'a>(
    bytes: &'a [u8],
    images: Option<&BTreeMap<u16, &'a [u8]>>,
) -> Result<Vec<&'a [u8]>> {
    if !bytes.starts_with(&[0, 0, 1, 0])
        || usize::from(u16::from_le_bytes(field(bytes, 4)?)) != WINDOWS.len()
    {
        return Err(format!("expected {} icon sizes", WINDOWS.len()).into());
    }
    let stride = if images.is_some() { 14 } else { 16 };
    let entries = bytes
        .get(6..6 + WINDOWS.len() * stride)
        .ok_or("short icon directory")?;
    let mut result = Vec::new();
    for (entry, px) in entries.chunks_exact(stride).zip(WINDOWS) {
        // Both width and height encode 256 as zero.
        if entry[..2] != [(px % 256) as u8; 2] {
            return Err(format!("missing {px} px icon").into());
        }
        let length = word(entry, 8)?;
        let data = if let Some(images) = images {
            let id = u16::from_le_bytes(field(entry, 12)?);
            *images
                .get(&id)
                .ok_or_else(|| format!("missing RT_ICON {id}"))?
        } else {
            bytes
                .get(word(entry, 12)?..)
                .and_then(|tail| tail.get(..length))
                .ok_or("missing ICO payload")?
        };
        if data.len() != length {
            return Err(format!("wrong length for {px} px icon").into());
        }
        png(data, px)?;
        result.push(data);
    }
    Ok(result)
}

fn windows_resources(mut data: &[u8], ico: &[&[u8]]) -> Result<()> {
    let mut groups = BTreeMap::new();
    let mut images = BTreeMap::new();
    while !data.is_empty() {
        let header = word(data, 4)?;
        let length = word(data, 0)?;
        if header < 32 {
            return Err("short Windows resource header".into());
        }
        let payload = data
            .get(header..)
            .and_then(|tail| tail.get(..length))
            .ok_or("incomplete Windows resource")?;
        // llvm-rc encodes the type and name as 0xffff followed by an ordinal.
        let kind = word(data, 8)?;
        if matches!(kind, 0x0003_ffff | 0x000e_ffff) {
            if field(data, 12)? != [0xff, 0xff] {
                return Err("expected numbered icon resources".into());
            }
            let id = u16::from_le_bytes(field(data, 14)?);
            let records = if kind == 0x0003_ffff {
                &mut images
            } else {
                &mut groups
            };
            if records.insert(id, payload).is_some() {
                return Err(format!("duplicate icon resource {id}").into());
            }
        }
        data = data
            .get((header + length).next_multiple_of(4)..)
            .ok_or("missing resource padding")?;
    }
    let mut ids = std::collections::BTreeSet::from([1u16]);
    for line in GROUPS.lines().filter(|line| !line.starts_with('#')) {
        let id = line
            .split_ascii_whitespace()
            .next()
            .ok_or("missing resource ID")?
            .parse::<u16>()?;
        // A missing second family would leave broken icons after a switch.
        // Only the hundreds digit changes between the two installer series.
        if !(101..200).contains(&id) || !ids.insert(id) || !ids.insert(id + 100) {
            return Err(format!("invalid or duplicate group {id} in documents.txt").into());
        }
    }
    for id in ids {
        let bytes = groups
            .get(&id)
            .ok_or_else(|| format!("missing RT_GROUP_ICON {id}"))?;
        let slots =
            windows_directory(bytes, Some(&images)).map_err(|e| format!("group {id}: {e}"))?;
        if id == 1 && slots != ico {
            return Err("the application resource differs from ArcForge.ico".into());
        }
    }
    Ok(())
}
