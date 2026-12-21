//! Linux adapter timings without the kernel's page cache or FUSE transport.
//! Run in release mode on an otherwise idle machine. No timing is a test assertion.

use super::*;
use arcforge_core::archive::{CreateFormat, tar::TarWriteOptions};

const MIB: usize = 1 << 20;
const LARGE: usize = 64 * MIB;
const RANGE: usize = 128 * 1024;

#[test]
#[ignore = "Creates synthetic archives and measures compressed file reads"]
fn measure_folder_reads() {
    for (name, format) in [
        ("7z", seven(true)),
        ("tar.gz", CreateFormat::Tar(TarWriteOptions::default())),
    ] {
        let tmp = private();
        let data = [5 * MIB, LARGE, MIB, 5 * MIB, 2 * MIB];
        drop(neighbors(tmp.path(), format, &data));
        let path = tmp.path().join("items");
        let token = CancellationToken::new();
        for trial in 0..6 {
            let mount = || Volume::open(&path, &token).unwrap();
            let open = |v: &Volume, name: &str| {
                let folder = v.lookup(INodeNo(1), "Pictures".as_ref()).unwrap();
                let file = v.lookup(folder, name.as_ref()).unwrap();
                v.open_file(file, &token).unwrap()
            };
            let read = |v: &Volume, file: &super::super::volume::File, pos, len, byte| {
                let start = Instant::now();
                let data = v.read(file, pos, len, &token).unwrap();
                let micros = start.elapsed().as_micros();
                assert_eq!(data.len(), len as usize);
                assert!(data.iter().all(|&b| b == byte));
                micros
            };
            let v = mount();
            let large = open(&v, "01.png");
            let first = read(&v, &large, 0, 1, 1);
            let near_end = read(&v, &large, (LARGE - RANGE) as u64, RANGE as u32, 1);
            let same = read(&v, &large, (LARGE - RANGE) as u64, RANGE as u32, 1);
            drop(v);
            let v = mount();
            let large = open(&v, "01.png");
            let full = (0..LARGE)
                .step_by(RANGE)
                .map(|pos| read(&v, &large, pos as u64, RANGE as u32, 1))
                .sum::<u128>();
            drop(v);
            let v = mount();
            let later = open(&v, "04.png");
            let earlier = open(&v, "02.png");
            let late = read(&v, &later, 512, 4096, 4);
            let hits = v.cached_files();
            let back = read(&v, &earlier, 512, 4096, 2);
            let repeat = read(&v, &earlier, 512, 4096, 2);
            assert_eq!(v.cached_files(), 2);
            if trial != 0 {
                println!(
                    "FOLDER_US {name} {trial} {first} {near_end} {same} {full} {late} {back} {repeat} {hits}"
                );
            }
        }
    }
}
