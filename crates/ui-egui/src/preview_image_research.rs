//! Opt-in #545 acquisition and decoder measurements on synthetic rasters.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::Instant;

use arcforge_core::archive::{
    ArchiveLimits, FilenamePolicy, OpenProgressSink, PreviewRangeIntegrity, StreamLimits,
    open_archive, open_entry_preview_range, prepare_entry_preview_range, preview_entry_payload,
};
use serde_json::json;

use super::*;

const WIDTH: u32 = 8192;
const HEIGHT: u32 = 4352;

#[test]
#[ignore = "generate synthetic images for scripts/probe_raster_preview.py"]
fn write_raster_fixtures() {
    let folder = PathBuf::from(std::env::var_os("ARCFORGE_RASTER_PROBE_FIXTURES").unwrap());
    let mut random = 1_u32;
    let raster = image::RgbImage::from_fn(WIDTH, HEIGHT, |x, _| {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let green = 75 + (random >> 27) as u8;
        if x < WIDTH / 2 {
            image::Rgb([220, green, 30])
        } else {
            image::Rgb([30, green, 220])
        }
    });
    image::codecs::jpeg::JpegEncoder::new(File::create(folder.join("Preview.jpg")).unwrap())
        .encode_image(&raster)
        .unwrap();
    raster
        .write_with_encoder(image::codecs::png::PngEncoder::new(
            File::create(folder.join("Preview.png")).unwrap(),
        ))
        .unwrap();
    tiff::encoder::TiffEncoder::new(File::create(folder.join("Preview.tif")).unwrap())
        .unwrap()
        .with_compression(tiff::encoder::Compression::Lzw)
        .write_image::<tiff::encoder::colortype::RGB8>(WIDTH, HEIGHT, raster.as_raw())
        .unwrap();
}

/// Count successful calls made below the decoder's buffer. Repeated reads
/// count again. Seek and archive metadata I/O are separate.
struct Counted<R> {
    source: R,
    bytes: u64,
    largest: usize,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.source.read(buffer)?;
        self.bytes += count as u64;
        self.largest = self.largest.max(count);
        Ok(count)
    }
}

impl<R: Seek> Seek for Counted<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.source.seek(to)
    }
}

#[test]
#[ignore = "measure a generated archive from scripts/probe_raster_preview.py"]
fn measure_raster_preview() {
    let archive = PathBuf::from(std::env::var_os("ARCFORGE_RASTER_PROBE_ARCHIVE").unwrap());
    let mode = std::env::var("ARCFORGE_RASTER_PROBE_MODE").unwrap();
    let cancel = CancellationToken::new();
    let open_limits = ArchiveLimits::user_started();
    let mut phases = Vec::new();
    let phase =
        |name, start: Instant| json!({"phase": name, "ms": start.elapsed().as_secs_f64() * 1000.0});
    let started = Instant::now();
    let snapshot =
        open_archive(&archive, &FilenamePolicy::default(), &open_limits, &cancel).unwrap();
    phases.push(phase("open", started));
    assert_eq!(snapshot.entries.len(), 1);
    let member = &snapshot.entries[0];
    let member_bytes = member.recorded_size().unwrap();
    let load = super::super::jobs::PreviewLoad::OnDemand;
    assert!(
        load.permits(member),
        "the comparison runs under the real byte limit"
    );
    let started = Instant::now();
    let (rendered, range_bytes, largest, prefix_bytes, materialized_bytes, integrity) = match mode
        .as_str()
    {
        "whole" => {
            let payload =
                preview_entry_payload(&snapshot, member.id, &load.limits(), &cancel).unwrap();
            assert!(payload.crc32_verified);
            assert_eq!(payload.bytes.len() as u64, member_bytes);
            phases.push(phase("acquire", started));
            let started = Instant::now();
            let rendered = decode(&payload.bytes, Some(&member.name.display), None, &cancel)
                .unwrap()
                .unwrap();
            phases.push(phase("render", started));
            (rendered, 0, 0, 0, member_bytes, "verified")
        }
        "stored" | "spooled" => {
            let direct =
                open_entry_preview_range(&snapshot, member.id, &open_limits, &cancel).unwrap();
            let (source, materialized_bytes, integrity) = if mode == "stored" {
                let source = direct.expect("direct Stored member");
                assert_eq!(source.integrity(), PreviewRangeIntegrity::Partial);
                (source, 0, "partial")
            } else {
                assert!(direct.is_none(), "Deflate needs a verified copy");
                let source = prepare_entry_preview_range(
                    &snapshot,
                    member.id,
                    &StreamLimits::user_started(),
                    &cancel,
                    &OpenProgressSink::default(),
                )
                .unwrap();
                assert_eq!(source.integrity(), PreviewRangeIntegrity::Verified);
                (source, member_bytes, "verified")
            };
            assert_eq!(source.size(), member_bytes);
            let prefix = source.read_page(0, &open_limits, &cancel).unwrap();
            let raster = RangedRaster::from_prefix(&prefix.window.bytes).expect("ranged format");
            phases.push(phase("acquire", started));

            let started = Instant::now();
            let mut cursor = Counted {
                source: source.render_reader(&cancel),
                bytes: 0,
                largest: 0,
            };
            let rendered = raster.decode_reader(&mut cursor, &cancel).unwrap();
            let (range_bytes, largest) = (cursor.bytes, cursor.largest);
            cursor.source.finish().unwrap();
            phases.push(phase("render", started));
            (
                rendered,
                range_bytes,
                largest,
                prefix.window.bytes.len(),
                materialized_bytes,
                integrity,
            )
        }
        _ => panic!("expected whole, stored or spooled"),
    };
    let [width, height] = rendered.resolution();
    assert_eq!([width, height], [2048, 1088]);
    let mut samples = Vec::new();
    for row in [height / 8, 3 * height / 8, 5 * height / 8, 7 * height / 8] {
        for col in [width / 8, 3 * width / 8, 5 * width / 8, 7 * width / 8] {
            let rgba = rendered.pixels()[row * width + col].to_array();
            let (strong, weak) = if col < width / 2 {
                (rgba[0], rgba[2])
            } else {
                (rgba[2], rgba[0])
            };
            assert!(
                strong > 195 && weak < 55 && rgba[3] == 255,
                "at {col},{row}: {rgba:?}"
            );
            samples.push(rgba);
        }
    }
    println!(
        "ARCFORGE_RASTER_RESEARCH {}",
        json!({
            "mode": mode, "member_bytes": member_bytes, "integrity": integrity,
            "range_bytes": range_bytes, "largest_range_read": largest,
            "prefix_bytes": prefix_bytes, "materialized_bytes": materialized_bytes,
            "preview": rendered.resolution(), "samples": samples, "phases": phases,
        })
    );
}
