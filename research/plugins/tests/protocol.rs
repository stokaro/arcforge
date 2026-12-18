//! The host against workers that behave and workers that do not. Each wrong
//! answer is a script of bytes, so no process and no system is involved.

use std::io::{Read, Write};

use arcforge_plugins_research::crc32;
use arcforge_plugins_research::frame::{self, MAX_CONTROL, MAX_DATA, PREAMBLE};
use arcforge_plugins_research::host::{Fault, Limits, Link, Outcome, Session, Sink, State};
use arcforge_plugins_research::manifest::Expected;
use arcforge_plugins_research::message::{Class, Entry, Format, Identity, Operation};
use arcforge_plugins_research::toy::{FORMAT_ID, PROVIDER_ID, ToyProvider, Writer};
use arcforge_plugins_research::worker::serve;
use serde_json::{Value, json};

/// Plays a worker's output in pieces of one size and drops what the host says.
struct Script {
    output: Vec<u8>,
    at: usize,
    piece: usize,
}

impl Link for Script {
    fn receive(&mut self, bytes: &mut Vec<u8>) -> Result<bool, Fault> {
        let end = (self.at + self.piece).min(self.output.len());
        bytes.extend_from_slice(&self.output[self.at..end]);
        let more = end > self.at;
        self.at = end;
        Ok(more)
    }

    fn send(&mut self, _bytes: Vec<u8>) -> Result<(), Fault> {
        Ok(())
    }
}

/// The real worker loop on a thread, with a copy of all it sends.
struct Live {
    to_worker: std::io::PipeWriter,
    from_worker: std::io::PipeReader,
    seen: Vec<u8>,
}

impl Live {
    fn start() -> Self {
        let (input, to_worker) = std::io::pipe().unwrap();
        let (from_worker, output) = std::io::pipe().unwrap();
        std::thread::spawn(move || serve(&mut ToyProvider::default(), input, output, || ()));
        Self {
            to_worker,
            from_worker,
            seen: Vec::new(),
        }
    }
}

impl Link for Live {
    fn receive(&mut self, bytes: &mut Vec<u8>) -> Result<bool, Fault> {
        let mut chunk = vec![0; 8192];
        let count = self.from_worker.read(&mut chunk).unwrap();
        self.seen.extend_from_slice(&chunk[..count]);
        bytes.extend_from_slice(&chunk[..count]);
        Ok(count > 0)
    }

    fn send(&mut self, bytes: Vec<u8>) -> Result<(), Fault> {
        let _ = self.to_worker.write_all(&bytes);
        Ok(())
    }
}

#[derive(Default)]
struct Kept(Vec<(u64, Vec<u8>)>);

impl Sink for Kept {
    fn write(&mut self, entry: &Entry, bytes: &[u8]) -> std::io::Result<()> {
        match self.0.last_mut() {
            Some((id, data)) if *id == entry.id => data.extend_from_slice(bytes),
            _ => self.0.push((entry.id, bytes.to_vec())),
        }
        Ok(())
    }
}

fn expected() -> Expected {
    Expected {
        provider: Identity {
            id: PROVIDER_ID.into(),
            version: "1.0.0".into(),
        },
        formats: vec![Format {
            id: FORMAT_ID.into(),
            operations: vec![Operation::List, Operation::Read],
        }],
        module: None,
    }
}

/// Connect, list, and read every entry.
fn run<L: Link>(
    link: L,
    archive: &[u8],
    limits: Limits,
) -> Result<(Vec<Entry>, Vec<Outcome>, Kept, L), Fault> {
    let mut source = archive;
    let mut session = Session::connect(link, &expected(), limits)?;
    session.open(&mut source, FORMAT_ID, Some("toy"))?;
    let ids: Vec<u64> = session.entries().iter().map(|entry| entry.id).collect();
    let mut kept = Kept::default();
    let outcomes = session.read(&mut source, &ids, &mut kept)?;
    Ok((session.entries().to_vec(), outcomes, kept, session.close()))
}

fn script(frames: &[Vec<u8>]) -> Script {
    let mut output = PREAMBLE.to_vec();
    output.extend(frames.iter().flatten());
    Script {
        output,
        at: 0,
        piece: 4096,
    }
}

fn message(json: Value) -> Vec<u8> {
    frame::control(json.to_string().as_bytes())
}

fn hello() -> Value {
    json!({
        "type": "hello",
        "protocol": 1,
        "provider": {"id": PROVIDER_ID, "version": "1.0.0"},
        "backend": {"kind": "native"},
        "formats": [{"id": FORMAT_ID, "operations": ["list", "read"]}],
    })
}

fn entry(id: u64, hex: &str, data: &[u8]) -> Value {
    json!({
        "id": id,
        "kind": "file",
        "name": {"encoding": "utf8", "hex": hex},
        "bytes": data.len(),
        "crc32": crc32(data),
    })
}

fn entries(list: &[Value]) -> Vec<u8> {
    message(json!({"type": "entries", "entries": list}))
}

fn opened(count: u64) -> Vec<u8> {
    message(json!({"type": "opened", "entries": count}))
}

fn begin(id: u64) -> Vec<u8> {
    message(json!({"type": "entry_begin", "entry": id}))
}

fn end(id: u64, bytes: u64) -> Vec<u8> {
    message(json!({"type": "entry_end", "entry": id, "bytes": bytes}))
}

fn done() -> Vec<u8> {
    message(json!({"type": "done"}))
}

/// A worker that lists one entry "a" with the data `abc`, then says `rest`.
fn one_entry(rest: &[Vec<u8>]) -> Script {
    let mut frames = vec![
        message(hello()),
        entries(&[entry(0, "61", b"abc")]),
        opened(1),
    ];
    frames.extend_from_slice(rest);
    script(&frames)
}

fn fault(script: Script) -> Fault {
    fault_under(script, Limits::default())
}

fn fault_under(script: Script, limits: Limits) -> Fault {
    match run(script, b"0123456789", limits) {
        Ok((entries, outcomes, ..)) => panic!("accepted {entries:?} {outcomes:?}"),
        Err(fault) => fault,
    }
}

#[track_caller]
fn breaks_protocol(script: Script, what: &str) {
    match fault(script) {
        Fault::Protocol(text) if text.contains(what) => {}
        other => panic!("{other:?} does not say \"{what}\""),
    }
}

#[track_caller]
fn incompatible(script: Script, what: &str) {
    match fault(script) {
        Fault::Incompatible(text) if text.contains(what) => {}
        other => panic!("{other:?} does not say \"{what}\""),
    }
}

fn sample() -> Vec<u8> {
    let unpaired = [0x0061, 0xd800, 0x0062];
    Writer::default()
        .folder("docs")
        .file("docs\\same.txt", b"first")
        .file("docs\\same.txt", b"second")
        .record(b'F', &unpaired, b"odd name", crc32(b"odd name"))
        .file("..\\..\\outside.txt", b"never placed")
        .file("large.bin", &vec![7; 3 * MAX_DATA / 2])
        .finish()
}

#[test]
fn duplicate_names_and_unpaired_surrogates_stay_apart_and_whole() {
    let (entries, outcomes, kept, _) = run(Live::start(), &sample(), Limits::default()).unwrap();
    assert_eq!(entries.len(), 6);
    assert_eq!(entries[1].name, entries[2].name);
    assert_eq!(kept.0[0], (1, b"first".to_vec()));
    assert_eq!(kept.0[1], (2, b"second".to_vec()));
    assert_eq!(entries[3].name.hex, "610000d86200");
    let state = |id: usize| &outcomes[id].state;
    assert_eq!(state(0), &State::Unverified);
    assert!((1..6).all(|id| state(id) == &State::Verified));
}

#[test]
fn a_transcript_cut_anywhere_is_never_a_result() {
    let archive = Writer::default()
        .file("a", b"first")
        .file("a", b"second")
        .finish();
    let (_, _, _, live) = run(Live::start(), &archive, Limits::default()).unwrap();
    let whole = live.seen;
    for piece in [1, 7, whole.len()] {
        let (output, at) = (whole.clone(), 0);
        assert!(run(Script { output, at, piece }, &archive, Limits::default()).is_ok());
    }
    for cut in 0..whole.len() {
        let output = whole[..cut].to_vec();
        let (at, piece) = (0, 4096);
        let result = run(Script { output, at, piece }, &archive, Limits::default());
        let fault = result.err().expect("a cut transcript was accepted");
        assert!(
            matches!(fault, Fault::Protocol(_) | Fault::Ended { .. }),
            "{cut}: {fault:?}"
        );
    }
}

/// Wrong bytes at random places: an error or a result, but no panic, no
/// endless wait and no data past what the listing declares.
#[test]
fn changed_bytes_do_not_break_the_host() {
    let archive = sample();
    let (_, _, _, live) = run(Live::start(), &archive, Limits::default()).unwrap();
    // The large entry's data only makes the rounds slower.
    let whole = &live.seen[..live.seen.len().min(8192)];
    let mut random = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |below: usize| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        (random % below as u64) as usize
    };
    for _ in 0..20_000 {
        let mut output = whole.to_vec();
        for _ in 0..=next(3) {
            let at = next(output.len());
            output[at] = next(256) as u8;
        }
        let (at, piece) = (0, 4096);
        if let Ok((entries, outcomes, ..)) =
            run(Script { output, at, piece }, &archive, Limits::default())
        {
            for outcome in outcomes {
                let declared = entries[outcome.entry as usize].bytes;
                assert!(declared.is_none_or(|declared| outcome.bytes <= declared));
            }
        }
    }
}

#[test]
fn another_version_feature_identity_or_backend_is_refused_before_the_source() {
    let with = |member: &str, value: Value| {
        let mut hello = hello();
        hello[member] = value;
        script(&[message(hello)])
    };
    incompatible(with("protocol", json!(2)), "protocol version 2");
    incompatible(with("protocol", json!(0)), "protocol version 0");
    incompatible(with("requires", json!(["volumes"])), "\"volumes\"");
    let other = json!({"id": "org.example.other", "version": "1.0.0"});
    incompatible(with("provider", other), "org.example.other");
    let newer = json!({"id": PROVIDER_ID, "version": "1.0.1"});
    incompatible(with("provider", newer), "1.0.1");
    let more = json!([{"id": "org.example.more", "operations": ["list"]}]);
    incompatible(with("formats", more), "more for");
    incompatible(with("formats", json!([])), "no format");
    let module = json!({
        "kind": "windows_module", "abi": "wcx", "abi_version": "2.21",
        "machine": "x86_64", "functions": [], "declared": 0,
    });
    incompatible(with("backend", module), "another kind");
    let error = json!({"class": "incompatible", "code": "windows:193", "message": "no"});
    let failed = message(json!({"type": "failed", "error": error}));
    incompatible(script(&[failed]), "windows:193");
}

#[test]
fn output_that_is_not_the_protocol_is_refused() {
    let text = |output: &[u8]| Script {
        output: output.to_vec(),
        at: 0,
        piece: 4096,
    };
    breaks_protocol(text(b"Usage: tool [options]\n"), "Usage: tool");
    assert!(matches!(fault(text(b"")), Fault::Protocol(_)));
    breaks_protocol(script(&[vec![0, 0, 0, 0, 1]]), "empty");
    breaks_protocol(script(&[vec![2, 0, 0, 0, 9, 0]]), "unknown kind 9");
    let huge = [u32::MAX.to_le_bytes().as_slice(), &[1]].concat();
    breaks_protocol(script(&[huge]), &format!("{MAX_CONTROL} allowed"));
    breaks_protocol(script(&[frame::control(b"{\"type\":\"hel")]), "not valid");
    breaks_protocol(script(&[message(json!({"type": "surprise"}))]), "surprise");
    breaks_protocol(
        script(&[frame::data(0, 0, b"x")]),
        "before the worker's hello",
    );
    breaks_protocol(script(&[done()]), "\"done\" came where its hello");
}

#[test]
fn a_listing_out_of_order_or_with_wrong_names_is_refused() {
    let listing =
        |list: &[Value], count: u64| script(&[message(hello()), entries(list), opened(count)]);
    let good = entry(0, "61", b"");
    breaks_protocol(listing(&[entry(1, "61", b"")], 1), "entry 1 came");
    breaks_protocol(listing(&[good.clone(), good.clone()], 2), "entry 0 came");
    breaks_protocol(listing(std::slice::from_ref(&good), 2), "listed 2 entries");
    for (name, what) in [
        ("", "empty name"),
        ("6100", "NUL"),
        ("6", "not hexadecimal"),
    ] {
        breaks_protocol(listing(&[entry(0, name, b"")], 1), what);
    }
    breaks_protocol(listing(&[entry(0, "ff", b"")], 1), "not UTF-8");
    let mut half = good.clone();
    half["name"]["encoding"] = json!("utf16le");
    breaks_protocol(listing(&[half], 1), "half a UTF-16 unit");
    let mut folder = entry(0, "61", b"abc");
    folder["kind"] = json!("directory");
    breaks_protocol(listing(&[folder], 1), "data and is not a file");
    breaks_protocol(
        script(&[message(hello()), frame::data(0, 0, b"early")]),
        "none was due",
    );
}

#[test]
fn reads_of_the_source_stay_inside_it() {
    let reading = |read: u64, offset: u64, length: u64| {
        message(json!({"type": "source_read", "read": read, "offset": offset, "length": length}))
    };
    let asks = |reads: &[Vec<u8>]| {
        let mut frames = vec![message(hello())];
        frames.extend_from_slice(reads);
        script(&frames)
    };
    breaks_protocol(asks(&[reading(1, 8, 3)]), "3 bytes at 8");
    breaks_protocol(asks(&[reading(1, u64::MAX, 2)]), "2 bytes at");
    breaks_protocol(asks(&[reading(1, 0, 0)]), "0 bytes at 0");
    breaks_protocol(
        asks(&[reading(1, 0, 5), reading(1, 5, 5)]),
        "read 1 came twice",
    );
    let limits = Limits {
        source_bytes: 12,
        ..Limits::default()
    };
    assert_eq!(
        fault_under(asks(&[reading(1, 0, 10), reading(2, 0, 10)]), limits),
        Fault::LimitExceeded("source bytes".into())
    );
}

#[test]
fn data_out_of_place_is_refused() {
    let abc = |stream, offset| frame::data(stream, offset, b"abc");
    breaks_protocol(one_entry(&[begin(1)]), "where entry 0");
    breaks_protocol(one_entry(&[done()]), "where entry 0");
    breaks_protocol(one_entry(&[abc(0, 0)]), "none was due");
    breaks_protocol(one_entry(&[begin(0), abc(1, 0)]), "data for entry 1");
    breaks_protocol(one_entry(&[begin(0), abc(0, 1)]), "at 1 came");
    breaks_protocol(one_entry(&[begin(0), abc(0, 0), abc(0, 0)]), "at 0 came");
    breaks_protocol(one_entry(&[begin(0), abc(0, 0), abc(0, 3)]), "more data");
    breaks_protocol(
        one_entry(&[begin(0), abc(0, 0), end(0, 4)]),
        "after 4 bytes",
    );
    breaks_protocol(
        one_entry(&[begin(0), abc(0, 0), end(1, 3)]),
        "ended entry 1",
    );
    breaks_protocol(one_entry(&[begin(0), begin(0)]), "\"entry_begin\" came");
    breaks_protocol(
        one_entry(&[begin(0), abc(0, 0), end(0, 3), abc(0, 3), done()]),
        "none was due",
    );
    let cancelled = json!({"class": "cancelled", "message": "stopped"});
    breaks_protocol(
        one_entry(&[message(json!({"type": "failed", "error": cancelled}))]),
        "without a request",
    );
}

#[test]
fn the_host_checks_size_and_checksum_itself() {
    let outcome = |data: &[u8]| {
        let frames = [
            begin(0),
            frame::data(0, 0, data),
            end(0, data.len() as u64),
            done(),
        ];
        let (_, outcomes, ..) = run(one_entry(&frames), b"", Limits::default()).unwrap();
        outcomes[0].state.clone()
    };
    assert_eq!(outcome(b"abc"), State::Verified);
    let class = |state| match state {
        State::Failed(failure) => failure.class,
        other => panic!("{other:?}"),
    };
    assert_eq!(class(outcome(b"abd")), Class::ChecksumMismatch);
    assert_eq!(class(outcome(b"ab")), Class::InvalidArchive);
}

#[test]
fn an_error_of_one_entry_leaves_the_others() {
    let error = json!({"class": "checksum_mismatch", "code": "wcx:12", "message": "bad data"});
    let frames = [
        message(hello()),
        entries(&[entry(0, "61", b"abc"), entry(1, "61", b"def")]),
        opened(2),
        begin(0),
        frame::data(0, 0, b"a"),
        message(json!({"type": "entry_end", "entry": 0, "bytes": 1, "error": error})),
        begin(1),
        frame::data(1, 0, b"def"),
        end(1, 3),
        done(),
    ];
    let (_, outcomes, ..) = run(script(&frames), b"", Limits::default()).unwrap();
    let State::Failed(failure) = &outcomes[0].state else {
        panic!("{outcomes:?}");
    };
    assert_eq!(failure.class, Class::ChecksumMismatch);
    assert_eq!(failure.code.as_deref(), Some("wcx:12"));
    assert_eq!(outcomes[1].state, State::Verified);
}

#[test]
fn budgets_end_the_session() {
    let listing = || {
        script(&[
            message(hello()),
            entries(&[entry(0, "61", b"abc"), entry(1, "6162", b"def")]),
            opened(2),
            begin(0),
            frame::data(0, 0, b"abc"),
            end(0, 3),
            begin(1),
            frame::data(1, 0, b"def"),
            end(1, 3),
            done(),
        ])
    };
    let exceeds = |limits: Limits, what: &str| {
        assert_eq!(
            fault_under(listing(), limits),
            Fault::LimitExceeded(what.into())
        );
    };
    let all = Limits::default;
    assert!(run(listing(), b"", all()).is_ok());
    exceeds(
        Limits {
            entries: 1,
            ..all()
        },
        "entries",
    );
    exceeds(
        Limits {
            name_bytes: 1,
            ..all()
        },
        "name bytes",
    );
    exceeds(
        Limits {
            metadata_bytes: 300,
            ..all()
        },
        "metadata bytes",
    );
    exceeds(
        Limits {
            entry_bytes: 2,
            ..all()
        },
        "entry bytes",
    );
    exceeds(
        Limits {
            output_bytes: 5,
            ..all()
        },
        "output bytes",
    );
}
