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

fn pack(source: &Path, archive: &Path) {
    let token = CancellationToken::new();
    let sources = [source.to_owned()];
    let plan = plan_new_archive_inputs(&sources, &InputLimits::default(), &token).unwrap();
    let options = CreateOptions {
        compression: CreateCompression::Deflate { level: 1 },
        ..Default::default()
    };
    let limits = StreamLimits::default();
    create_archive(&plan, archive, &options, &limits, &token, &mut |_| {}).unwrap();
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
    pack(&source, &archive);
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
    Mount::open_archive(dir, archive)
}

impl Mount {
    fn open_archive(dir: TempDir, archive: PathBuf) -> Self {
        let token = CancellationToken::new();
        Self {
            volume: Arc::new(Volume::open(&archive, &token).unwrap()),
            dir,
            archive,
            streams: Streams::default(),
            token,
        }
    }

    fn open(&self, name: &str) -> File {
        self.open_at(&["large", name])
    }

    fn open_at(&self, path: &[&str]) -> File {
        let node = path.iter().fold(INodeNo(1), |folder, name| {
            self.volume.lookup(folder, name.as_ref()).unwrap()
        });
        self.volume.open_file(node, &self.token).unwrap()
    }

    fn read_small(&self, n: usize) {
        let file = self.open_at(&["mixed", &n.to_string()]);
        let data = self
            .streams
            .read(&self.volume, &file, 0, STEP, &self.token)
            .unwrap();
        assert_eq!(data, vec![n as u8; 100_000]);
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

#[test]
fn a_large_file_of_a_nested_archive_streams_its_own_bytes() {
    let dir = private();
    let guides = dir.path().join("Guides");
    let inner = dir.path().join("inner");
    fs::create_dir(&guides).unwrap();
    fs::create_dir(&inner).unwrap();
    // The entries of both archives have the same numbers.
    let data: Vec<_> = (0..SIZE).map(byte).collect();
    let other = vec![1; SIZE as usize];
    for name in ["a", "b"] {
        fs::write(inner.join(name), &data).unwrap();
        fs::write(guides.join(name), &other).unwrap();
    }
    pack(&inner, &guides.join("Map.zip"));
    let archive = dir.path().join("outer.zip");
    pack(&guides, &archive);
    let mount = Mount::open_archive(dir, archive);
    for name in ["a", "b"] {
        let file = mount.open_at(&["Guides", "Map.zip!", "inner", name]);
        mount.read_all(&file, 0);
    }
    assert_eq!(mount.volume.cached_files(), 0);
}

/// Small files that have copies, and a program that paused in a large one.
fn paused(small: usize) -> (Mount, File) {
    let dir = private();
    let source = dir.path().join("mixed");
    fs::create_dir(&source).unwrap();
    for n in 0..small {
        fs::write(source.join(format!("{n}")), vec![n as u8; 100_000]).unwrap();
    }
    let data: Vec<_> = (0..SIZE).map(byte).collect();
    for name in ["y", "z"] {
        fs::write(source.join(name), &data).unwrap();
    }
    let archive = dir.path().join("mixed.zip");
    pack(&source, &archive);
    let mount = Mount::open_archive(dir, archive);
    for n in 0..small {
        mount.read_small(n);
    }
    let file = mount.open_at(&["mixed", "y"]);
    for at in (0..SIZE / 2).step_by(STEP as usize) {
        mount.read(&file, at).unwrap();
    }
    (mount, file)
}

#[test]
fn a_paused_program_holds_up_no_other_file() {
    let (mount, y) = paused(6);
    let z = mount.open_at(&["mixed", "z"]);
    let started = Instant::now();
    for n in 0..6 {
        mount.read_small(n);
    }
    // This one needs a decoder for its copy.
    mount.read(&z, SIZE - 4096).unwrap();
    assert!(started.elapsed() < Duration::from_secs(20));
    assert_eq!(mount.volume.cached_files(), 7);
    mount.read_all(&y, SIZE / 2);
}

#[test]
fn waiting_reads_leave_room_for_those_that_need_no_decoder() {
    use super::super::decoder::Decoder;
    use super::super::volume::READS;

    let activity = Arc::new(Activity::default());
    let decoder = Decoder::new(READS).unwrap();
    let wait = Arc::new(std::sync::Barrier::new(READS));
    let (sent, got) = mpsc::channel();
    for id in 0..READS as u64 {
        let request = activity.begin(id).unwrap();
        let (wait, sent) = (Arc::clone(&wait), sent.clone());
        decoder.submit(request, Some((0, id)), move |start| {
            wait.wait();
            sent.send(start).unwrap();
        });
    }
    for _ in 0..READS {
        assert_eq!(got.recv_timeout(Duration::from_secs(20)), Ok(Ok(())));
    }
    activity.stop();
}
