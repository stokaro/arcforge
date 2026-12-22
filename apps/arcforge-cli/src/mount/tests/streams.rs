//! Large compressed files reach a program that reads in order without a copy.

use super::super::stream::Streams;
use super::super::volume::File;
use super::*;

const SIZE: u64 = 20 << 20;
const STEP: u32 = 128 * 1024;

struct Mount {
    dir: TempDir,
    archive: PathBuf,
    volume: Arc<Volume>,
    streams: Streams,
    token: CancellationToken,
}

fn byte(at: u64) -> u8 {
    (at / 7 % 251) as u8
}

/// Four large files with the same content.
fn mount(damage: bool) -> Mount {
    let dir = private();
    let source = dir.path().join("large");
    fs::create_dir(&source).unwrap();
    let data: Vec<_> = (0..SIZE).map(byte).collect();
    for name in ["a", "b", "c", "d"] {
        fs::write(source.join(name), &data).unwrap();
    }
    let archive = dir.path().join("large.zip");
    let token = CancellationToken::new();
    let plan = plan_new_archive_inputs(&[source], &InputLimits::default(), &token).unwrap();
    let options = CreateOptions {
        compression: CreateCompression::Deflate { level: 1 },
        ..Default::default()
    };
    let limits = StreamLimits::default();
    create_archive(&plan, &archive, &options, &limits, &token, &mut |_| {}).unwrap();
    if damage {
        // Every copy of the checksum, so that the records still agree.
        let mut bytes = fs::read(&archive).unwrap();
        let last = bytes.windows(4).rposition(|part| part == b"PK\x01\x02");
        let crc = bytes[last.unwrap() + 16..][..4].to_owned();
        let found: Vec<_> = bytes
            .windows(4)
            .enumerate()
            .filter_map(|(at, part)| (part == crc).then_some(at))
            .collect();
        assert!(found.len() >= 4);
        for at in found {
            bytes[at] ^= 1;
        }
        fs::write(&archive, bytes).unwrap();
    }
    Mount {
        volume: Arc::new(Volume::open(&archive, &token).unwrap()),
        dir,
        archive,
        streams: Streams::default(),
        token,
    }
}

impl Mount {
    fn open(&self, name: &str) -> File {
        let dir = self.volume.lookup(INodeNo(1), "large".as_ref()).unwrap();
        let node = self.volume.lookup(dir, name.as_ref()).unwrap();
        self.volume.open_file(node, &self.token).unwrap()
    }

    fn read(&self, file: &File, at: u64) -> Result<(), Errno> {
        let read = self
            .streams
            .read(&self.volume, file, at, STEP, &self.token)?;
        assert_eq!(read.len() as u64, (SIZE - at).min(STEP.into()));
        assert!((at..).zip(&read).all(|(at, &b)| b == byte(at)));
        Ok(())
    }

    fn read_all(&self, file: &File, from: u64) {
        for at in (from..SIZE).step_by(STEP as usize) {
            self.read(file, at).unwrap();
        }
    }
}

#[test]
fn a_file_read_in_order_needs_no_copy_and_a_jump_makes_one() {
    let mount = mount(false);
    let file = mount.open("a");
    mount.read_all(&file, 0);
    let end = mount
        .streams
        .read(&mount.volume, &file, SIZE, STEP, &mount.token);
    assert_eq!(end, Ok(Vec::new()));
    assert_eq!(mount.volume.cached_files(), 0);
    // The program goes back. This open file uses a copy from now on.
    mount.read(&file, 0).unwrap();
    assert_eq!(mount.volume.cached_files(), 1);
    // The next one finds that copy.
    mount.read_all(&mount.open("a"), 0);
    let file = mount.open("b");
    mount.read(&file, 0).unwrap();
    assert_eq!(mount.volume.cached_files(), 1);
    mount.read(&file, SIZE - 100).unwrap();
    mount.read(&file, 4096).unwrap();
    assert_eq!(mount.volume.cached_files(), 2);
}

#[test]
fn a_stream_survives_a_move_of_the_archive_but_not_a_replacement() {
    let mount = mount(false);
    let file = mount.open("a");
    mount.read(&file, 0).unwrap();
    let later = mount.dir.path().join("later.zip");
    fs::rename(&mount.archive, &later).unwrap();
    mount.read_all(&file, STEP.into());
    assert_eq!(mount.volume.cached_files(), 0);
    let file = mount.open("b");
    mount.read(&file, 0).unwrap();
    fs::copy(&later, &mount.archive).unwrap();
    fs::remove_file(&later).unwrap();
    assert_eq!(mount.read(&file, STEP.into()), Err(Errno::ESTALE));
}

#[test]
fn a_wrong_checksum_fails_the_last_read_of_a_stream() {
    let mount = mount(true);
    let file = mount.open("a");
    let last = SIZE - u64::from(STEP);
    for at in (0..last).step_by(STEP as usize) {
        mount.read(&file, at).unwrap();
    }
    assert_eq!(mount.read(&file, last), Err(Errno::EIO));
    assert_eq!(mount.read(&file, last), Err(Errno::EIO));
}

#[test]
fn an_idle_stream_gives_way_and_its_program_continues_from_a_copy() {
    let mount = mount(false);
    let [a, b, c, d] = ["a", "b", "c", "d"].map(|name| mount.open(name));
    mount.read(&a, 0).unwrap();
    mount.read(&b, 0).unwrap();
    // Both decoders for streams are busy.
    mount.read(&c, 0).unwrap();
    assert_eq!(mount.volume.cached_files(), 1);
    std::thread::sleep(Duration::from_millis(1100));
    mount.read(&b, STEP.into()).unwrap();
    mount.read(&d, 0).unwrap();
    assert_eq!(mount.volume.cached_files(), 1);
    mount.read_all(&a, STEP.into());
    assert_eq!(mount.volume.cached_files(), 2);
    mount.read_all(&b, 2 * u64::from(STEP));
    mount.read_all(&d, STEP.into());
    assert_eq!(mount.volume.cached_files(), 2);
}
