//! A session bus for tests. It has what a client needs to connect, and can
//! send what no bus should: a message with an unknown header field.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::{Duration, Instant};

use zbus::Message;
use zbus::connection::Builder;
use zbus::message::{PrimaryHeader, Type};

const PATIENCE: Duration = Duration::from_secs(60);

pub struct SmallBus {
    folder: tempfile::TempDir,
    listener: UnixListener,
}

/// One client of the bus, seen from the bus.
pub struct Client(BufReader<UnixStream>);

impl SmallBus {
    pub fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let listener = UnixListener::bind(folder.path().join("bus")).unwrap();
        listener.set_nonblocking(true).unwrap();
        Self { folder, listener }
    }

    /// What connects to this bus.
    pub fn connect(&self) -> impl Fn() -> Builder<'static> + Send + 'static {
        let address = format!("unix:path={}", self.folder.path().join("bus").display());
        move || Builder::address(address.as_str())
    }

    /// Waits for the next client and welcomes it.
    pub fn accept(&self) -> Client {
        let deadline = Instant::now() + PATIENCE;
        let stream = loop {
            match self.listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) => assert!(Instant::now() < deadline, "no client came: {error}"),
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        stream.set_nonblocking(false).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        let mut client = Client(BufReader::new(stream));
        client.authenticate();
        client
    }
}

impl Client {
    fn authenticate(&mut self) {
        loop {
            let mut line = Vec::new();
            self.0.read_until(b'\n', &mut line).unwrap();
            let line = String::from_utf8(line).unwrap();
            let answer = match line.trim_start_matches('\0').trim_end() {
                "BEGIN" => return,
                "AUTH EXTERNAL" => "DATA",
                "NEGOTIATE_UNIX_FD" => "AGREE_UNIX_FD",
                line if line.starts_with("AUTH EXTERNAL ") || line.starts_with("DATA") => {
                    "OK 0123456789abcdef0123456789abcdef"
                }
                line => panic!("unexpected line of the handshake: {line:?}"),
            };
            write!(self.0.get_mut(), "{answer}\r\n").unwrap();
        }
    }

    pub fn send(&mut self, message: &Message) {
        self.0.get_mut().write_all(message.data().bytes()).unwrap();
    }

    /// Sends the message with one more header field, whose code is in no
    /// version of the specification.
    pub fn send_with_unknown_field(&mut self, message: &Message) {
        const FIELDS: usize = 16;
        let bytes = message.data().bytes();
        let length = u32::from_ne_bytes(bytes[12..FIELDS].try_into().unwrap()) as usize;
        let end = FIELDS + length;
        let mut changed = bytes[..end].to_vec();
        changed.resize(end.next_multiple_of(8), 0);
        // The code, the signature of the value, and the text "new".
        changed.extend([200, 1, b's', 0]);
        changed.extend(3_u32.to_ne_bytes());
        changed.extend(*b"new\0");
        let length = (changed.len() - FIELDS) as u32;
        changed[12..FIELDS].copy_from_slice(&length.to_ne_bytes());
        changed.resize(changed.len().next_multiple_of(8), 0);
        changed.extend(&bytes[end.next_multiple_of(8)..]);
        self.0.get_mut().write_all(&changed).unwrap();
    }

    /// The next message, or `None` once the client is gone.
    pub fn receive(&mut self) -> Option<Message> {
        let mut bytes = vec![0; 16];
        self.0.read_exact(&mut bytes).ok()?;
        let (_, length) = PrimaryHeader::parse_with_len(&bytes).unwrap();
        bytes.resize(length, 0);
        self.0.read_exact(&mut bytes[16..]).ok()?;
        Some(Message::from_parts(bytes, &mut Vec::new()).unwrap())
    }

    /// Answers what a bus answers itself, and shows each message to `react`,
    /// until that returns `false` or the client is gone.
    pub fn serve(&mut self, mut react: impl FnMut(&mut Self, &Message) -> bool) {
        while let Some(message) = self.receive() {
            let header = message.header();
            if header.message_type() == Type::MethodCall {
                let reply = Message::method_return(&header);
                let reply = match header.member().unwrap().as_str() {
                    "Hello" => Some(reply.build(&":1.7")),
                    "AddMatch" | "RemoveMatch" => Some(reply.build(&())),
                    "GetNameOwner" => Some(reply.build(&":1.2")),
                    // The caller has the name now.
                    "RequestName" => Some(reply.build(&1_u32)),
                    _ => None,
                };
                if let Some(reply) = reply {
                    self.send(&reply.unwrap());
                }
            }
            if !react(self, &message) {
                return;
            }
        }
    }
}

/// The method that a message calls, if it calls one.
pub fn method(message: &Message) -> Option<String> {
    let header = message.header();
    (header.message_type() == Type::MethodCall).then(|| header.member().unwrap().to_string())
}

/// Another program of the session can send a message with a header field that
/// has an unknown code. Before zbus 6.9 the connection ended there
/// (RUSTSEC-2026-0724).
#[test]
fn a_message_with_an_unknown_header_field_does_not_end_the_connection() {
    let bus = SmallBus::new();
    let connect = bus.connect();
    let caller = std::thread::spawn(move || {
        async_io::block_on(async {
            let connection = connect().method_timeout(PATIENCE).build().await?;
            let path = "/org/stokaro/Test";
            let proxy = zbus::Proxy::new(&connection, ":1.2", path, "org.stokaro.Test").await?;
            let first: u32 = proxy.call("Count", &()).await?;
            let second: u32 = proxy.call("Count", &()).await?;
            zbus::Result::Ok((first, second))
        })
    });
    let mut count = 0_u32;
    bus.accept().serve(|client, call| {
        if method(call).as_deref() == Some("Count") {
            let signal = Message::signal("/org/stokaro/Test", "org.stokaro.Test", "Changed");
            client.send_with_unknown_field(&signal.build(&("body",)).unwrap());
            count += 1;
            let reply = Message::method_return(&call.header());
            client.send(&reply.build(&count).unwrap());
        }
        true
    });
    assert_eq!(caller.join().unwrap().unwrap(), (1, 2));
}
