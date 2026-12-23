use super::*;
use std::sync::atomic::AtomicU32;

const HOST: &str = "127.0.0.1:8099";
const PATH: &str = "/secret.img";

fn parse(head: &str) -> Result<Request, &'static str> {
    Request::parse(head.as_bytes(), HOST, PATH, 1000)
}

#[test]
fn a_request_needs_the_secret_path_and_the_right_host() {
    let head =
        |path, host| format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nRange: bytes=0-9\r\n\r\n");
    let good = |visit| Request {
        body: true,
        visit,
        partial: true,
        range: 0..10,
    };
    assert_eq!(parse(&head(PATH, HOST)), Ok(good(0)));
    assert_eq!(parse(&head("/secret.img?12", HOST)), Ok(good(12)));
    assert!(parse(&head("/secret.img?x", HOST)).is_err());
    assert!(parse(&head("/secret.img2", HOST)).is_err());
    assert_eq!(parse(&head("/", HOST)), Err("404 Not Found"));
    // The name of a web page that points to this address.
    assert!(parse(&head(PATH, "example.com:8099")).is_err());
    assert!(parse("GET /secret.img HTTP/1.1\r\n\r\n").is_err());
    assert!(parse("PUT /secret.img HTTP/1.1\r\n\r\n").is_err());
    assert!(parse("\r\n\r\n").is_err());
}

#[test]
fn a_range_stays_inside_the_image() {
    assert_eq!(range("bytes=0-0", 1000), Some(0..1));
    assert_eq!(range("bytes=990-2000", 1000), Some(990..1000));
    assert_eq!(range("bytes=990-", 1000), Some(990..1000));
    assert_eq!(range("bytes=-10", 1000), Some(990..1000));
    assert_eq!(range("bytes=-2000", 1000), Some(0..1000));
    assert_eq!(range("bytes=5-18446744073709551615", 1000), Some(5..1000));
    for bad in [
        "",
        "bytes=",
        "bytes=-",
        "bytes=1000-",
        "bytes=9-3",
        "bytes=0-1,5-6",
        "items=0-1",
    ] {
        assert_eq!(range(bad, 1000), None, "{bad}");
    }
}

#[test]
fn only_the_first_reader_gets_bytes() {
    let process = |pid, reader| owner::Process { pid, reader };
    let mut readers = Readers {
        helper: Some(10),
        ..Readers::default()
    };
    assert!(!readers.admits(process(9, false)));
    assert!(readers.admits(process(10, false)));
    assert!(readers.admits(process(11, true)));
    // Another account can attach the address too.
    assert!(!readers.admits(process(12, true)));
    readers.helper = None;
    readers.attached = true;
    assert!(readers.admits(process(11, true)));
    // Another image, the helper, and a program that got a used number.
    assert!(!readers.admits(process(12, true)));
    assert!(
        !Readers {
            attached: true,
            ..Readers::default()
        }
        .admits(process(12, true))
    );
    assert!(!readers.admits(process(10, false)));
    assert!(!readers.admits(process(11, false)));
}

/// Bytes 200 to 299 are damaged, 800 takes until `finish`, and 900 waits
/// for an interruption.
#[derive(Default)]
struct Sample {
    interrupted: Mutex<bool>,
    finished: Mutex<bool>,
    slow_reads: AtomicU32,
    changed: Condvar,
}

impl Sample {
    fn finish(&self) {
        *self.finished.lock().unwrap() = true;
        self.changed.notify_all();
    }
}

impl Source for Sample {
    fn current(&self) -> bool {
        true
    }

    fn size(&self) -> u64 {
        1000
    }

    fn read(&self, offset: u64, limit: usize) -> io::Result<Vec<u8>> {
        if offset == 800 {
            self.slow_reads.fetch_add(1, Ordering::Relaxed);
            let finished = self.finished.lock().unwrap();
            drop(self.changed.wait_while(finished, |done| !*done));
        }
        if offset == 900 {
            let interrupted = self.interrupted.lock().unwrap();
            drop(self.changed.wait_while(interrupted, |done| !*done));
            return Err(io::ErrorKind::Interrupted.into());
        }
        if (200..300).contains(&offset) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        // Short pieces, so that a longer range takes several.
        let end = (offset + limit as u64).min(offset - offset % 100 + 100);
        Ok((offset..end).map(|at| at as u8).collect())
    }

    fn pause(&self) {
        *self.interrupted.lock().unwrap() = true;
        self.changed.notify_all();
    }

    fn resume(&self) {}
}

fn ask(stream: &mut TcpStream, server: &Server, range: &str) -> io::Result<(String, Vec<u8>)> {
    ask_at(stream, server, &server.shared.path, range)
}

fn ask_at(
    stream: &mut TcpStream,
    server: &Server,
    path: &str,
    range: &str,
) -> io::Result<(String, Vec<u8>)> {
    let address = server.shared.address;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {address}\r\nRange: bytes={range}\r\n\r\n"
    )?;
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte)?;
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap();
    let length = head.split("Content-Length: ").nth(1).unwrap();
    let length = length.split("\r\n").next().unwrap().parse().unwrap();
    let mut body = vec![0; length];
    stream.read_exact(&mut body)?;
    Ok((head, body))
}

fn connect(server: &Server) -> TcpStream {
    let stream = TcpStream::connect(server.shared.address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    stream
}

#[test]
fn a_foreign_program_gets_nothing_even_with_the_address() {
    let server = Server::start(Arc::new(Sample::default()), "sample").unwrap();
    assert!(ask(&mut connect(&server), &server, "0-9").is_err());
    server.admit(std::process::id());
    assert!(ask(&mut connect(&server), &server, "0-9").is_ok());
    server.attached();
    assert!(ask(&mut connect(&server), &server, "0-9").is_err());
}

#[test]
fn one_connection_answers_ranges_and_survives_a_damaged_file() {
    let source = Arc::new(Sample::default());
    let server = Server::start(source.clone(), "sample").unwrap();
    server.admit(std::process::id());
    let mut stream = connect(&server);
    let (head, body) = ask(&mut stream, &server, "50-149").unwrap();
    assert!(head.starts_with("HTTP/1.1 206 ") && head.contains("bytes 50-149/1000\r\n"));
    assert_eq!(body, (50..150).map(|at| at as u8).collect::<Vec<_>>());
    let (head, body) = ask(&mut stream, &server, "210-219").unwrap();
    assert!(head.starts_with("HTTP/1.1 500 ") && body.is_empty());
    assert!(ask(&mut stream, &server, "300-399").is_ok());
    // Another connection works while this one waits.
    thread::scope(|scope| {
        let waiting = scope.spawn(|| ask(&mut stream, &server, "900-901").unwrap());
        assert!(ask(&mut connect(&server), &server, "0-9").is_ok());
        assert!(!waiting.is_finished());
        source.pause();
        assert!(waiting.join().unwrap().0.starts_with("HTTP/1.1 500 "));
    });
    // An error in the middle leaves the answer short.
    assert!(ask(&mut connect(&server), &server, "150-250").is_err());
}

#[test]
fn a_slow_read_sends_the_request_back_and_goes_on() {
    let source = Arc::new(Sample::default());
    let step = Duration::from_millis(50);
    let server = Server::start_with(source.clone(), "sample", step).unwrap();
    server.admit(std::process::id());
    let mut stream = connect(&server);
    let mut path = server.shared.path.clone();
    for visit in 1..=3 {
        let (head, body) = ask_at(&mut stream, &server, &path, "800-809").unwrap();
        assert!(head.starts_with("HTTP/1.1 307 ") && body.is_empty());
        path = format!("{}?{visit}", server.shared.path);
        assert!(head.contains(&format!("Location: {path}\r\n")), "{head}");
    }
    // Other data comes at once meanwhile.
    assert!(ask(&mut stream, &server, "0-9").is_ok());
    source.finish();
    let (head, body) = ask_at(&mut stream, &server, &path, "800-809").unwrap();
    assert!(head.starts_with("HTTP/1.1 206 "));
    assert_eq!(body, (800..810).map(|at| at as u8).collect::<Vec<_>>());
    assert_eq!(source.slow_reads.load(Ordering::Relaxed), 1);
    assert!(lock(&server.shared.reads).is_empty());
}

#[test]
fn the_time_before_a_read_counts() {
    let step = Duration::from_secs(5);
    let source = Arc::new(Sample::default());
    let server = Server::start_with(source, "sample", step).unwrap();
    let asked = Instant::now().checked_sub(step).unwrap();
    let start = Instant::now();
    assert!(server.shared.read(800, 10, asked).is_none());
    assert!(start.elapsed() < step);
}

#[test]
fn many_connections_read_at_the_same_time() {
    let server = Server::start(Arc::new(Sample::default()), "sample").unwrap();
    server.admit(std::process::id());
    thread::scope(|scope| {
        for reader in 0..8 {
            let server = &server;
            scope.spawn(move || {
                let mut stream = connect(server);
                for turn in 0..400 {
                    // Some of them ask for the same bytes.
                    let start = 300 + (reader / 2 * 50 + turn) % 400;
                    let range = format!("{start}-{}", start + 9);
                    let (head, body) = ask(&mut stream, server, &range).unwrap();
                    assert!(head.starts_with("HTTP/1.1 206 "));
                    assert_eq!(body[0], start as u8);
                }
            });
        }
    });
    assert!(lock(&server.shared.reads).is_empty());
}

#[test]
fn stopping_ends_the_connections() {
    let server = Server::start(Arc::new(Sample::default()), "sample").unwrap();
    server.admit(std::process::id());
    let mut stream = connect(&server);
    ask(&mut stream, &server, "0-9").unwrap();
    let shared = Arc::downgrade(&server.shared);
    drop(server);
    assert_eq!(stream.read(&mut [0]).unwrap_or(0), 0);
    let end = Instant::now() + Duration::from_secs(20);
    while shared.strong_count() > 0 {
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(5));
    }
}
