use super::*;
use std::sync::Condvar;

const HOST: &str = "127.0.0.1:8099";
const PATH: &str = "/secret.img";

fn parse(head: &str) -> Result<Request, &'static str> {
    Request::parse(head.as_bytes(), HOST, PATH, 1000)
}

#[test]
fn a_request_needs_the_secret_path_and_the_right_host() {
    let head =
        |path, host| format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nRange: bytes=0-9\r\n\r\n");
    let good = Request {
        body: true,
        partial: true,
        range: 0..10,
    };
    assert_eq!(parse(&head(PATH, HOST)), Ok(good));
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
fn only_the_reader_from_before_the_end_of_attaching_gets_bytes() {
    let process = |pid, reader| owner::Process { pid, reader };
    let mut readers = Readers {
        helper: Some(10),
        ..Readers::default()
    };
    assert!(!readers.admits(process(9, false)));
    assert!(readers.admits(process(10, false)));
    assert!(readers.admits(process(11, true)));
    readers.helper = None;
    readers.attached = true;
    assert!(readers.admits(process(11, true)));
    // Another image, the helper, and a program that got a used number.
    assert!(!readers.admits(process(12, true)));
    assert!(!readers.admits(process(10, false)));
    assert!(!readers.admits(process(11, false)));
}

/// Bytes 200 to 299 are damaged, and 900 waits for an interruption.
#[derive(Default)]
struct Sample {
    interrupted: Mutex<bool>,
    changed: Condvar,
}

impl Source for Sample {
    fn current(&self) -> bool {
        true
    }

    fn size(&self) -> u64 {
        1000
    }

    fn read(&self, offset: u64, limit: usize) -> io::Result<Vec<u8>> {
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

    fn interrupt(&self) {
        *self.interrupted.lock().unwrap() = true;
        self.changed.notify_all();
    }
}

fn ask(stream: &mut TcpStream, server: &Server, range: &str) -> io::Result<(String, Vec<u8>)> {
    let shared = &server.shared;
    write!(
        stream,
        "GET {} HTTP/1.1\r\nHost: {}\r\nRange: bytes={range}\r\n\r\n",
        shared.path, shared.address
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
        source.interrupt();
        assert!(waiting.join().unwrap().0.starts_with("HTTP/1.1 500 "));
    });
    // An error in the middle leaves the answer short.
    assert!(ask(&mut connect(&server), &server, "150-250").is_err());
}

#[test]
fn stopping_ends_the_connections() {
    let server = Server::start(Arc::new(Sample::default()), "sample").unwrap();
    server.admit(std::process::id());
    let mut stream = connect(&server);
    ask(&mut stream, &server, "0-9").unwrap();
    let address = server.shared.address;
    drop(server);
    assert_eq!(stream.read(&mut [0]).unwrap_or(0), 0);
    assert!(TcpStream::connect(address).is_err());
}
