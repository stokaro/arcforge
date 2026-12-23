//! Who is at the other end of a loopback connection. The kernel tells a
//! program about its own connections only. Two tools of macOS see the others.

use std::net::SocketAddr;
use std::process::{Command, Stdio};

/// The system process that reads disk images, and its account.
const READER: &str = "/usr/libexec/diskimagesiod";
const READER_UID: u32 = 271;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Process {
    pub pid: u32,
    /// The system's reader of disk images. Its path and account are out of
    /// reach for other programs.
    pub reader: bool,
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The process that connected from `peer` to `server`. It has to keep the
/// connection open meanwhile.
///
/// `netstat` prints nothing on macOS 27 if a program outside the system
/// started it.
pub(super) fn of(peer: SocketAddr, server: SocketAddr) -> Option<Process> {
    let one_sample = ["-L", "1", "-n", "-x", "-m", "tcp", "-t", "loopback"];
    let list = output("/usr/bin/nettop", &one_sample)?;
    let pid = connected(&list, peer, server)?;
    let line = output("/bin/ps", &["-o", "uid=,comm=", "-p", &pid.to_string()])?;
    Some(Process {
        pid,
        reader: is_reader(&line),
    })
}

fn is_reader(line: &str) -> bool {
    line.trim()
        .split_once(' ')
        .is_some_and(|(uid, path)| uid.parse() == Ok(READER_UID) && path.trim() == READER)
}

/// Each process comes with its connections below it. A program chooses its
/// name, even with commas and line breaks, and its number follows the name.
/// A row with a comma too many therefore belongs to nobody.
fn connected(list: &str, peer: SocketAddr, server: SocketAddr) -> Option<u32> {
    let wanted = format!("tcp4 {peer}<->{server}");
    let mut rows = list.lines().map(|row| row.split(',').collect::<Vec<_>>());
    let columns = rows.find(|row| row.first() == Some(&"time"))?.len();
    let mut process = None;
    let mut found = Vec::new();
    for row in rows {
        if row.len() != columns {
            process = None;
        } else if row[2].is_empty() {
            process = row[1].rsplit('.').next().and_then(|pid| pid.parse().ok());
        } else if row[1] == wanted {
            found.push(process);
        }
    }
    match found[..] {
        [owner] => owner,
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "\
time,,interface,state,bytes_in,bytes_out,rx_dupe,rx_ooo,re-tx,rtt_avg,rcvsize,tx_win,tc_class,tc_mgt,cc_algo,P,C,R,W,arch,
19:41:32.686339,Python.709,,,1128,74026,0,0,0,,,,,,,,,,,,
19:41:32.686323,tcp4 127.0.0.1:8099<->127.0.0.1:49155,lo0,Established,1128,74026,0,0,0,1.00 ms,407680,334848,BE,-,cubic,-,-,-,-,so,
19:41:32.685855,tcp4 127.0.0.1:8099<->*:*,lo0,Listen,,,,,,,,,,-,cubic,-,-,-,-,so,
19:41:32.686352,diskimagesiod.743,,,74026,1128,0,0,0,,,,,,,,,,,,
19:41:32.686245,tcp4 127.0.0.1:49155<->127.0.0.1:8099,lo0,Established,74026,1128,0,0,0,1.00 ms,334848,407680,BE,-,cubic,-,-,-,-,so,
";

    fn at(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    fn pid(list: &str, port: u16) -> Option<u32> {
        connected(list, at(port), at(8099))
    }

    #[test]
    fn the_client_of_a_connection_is_found() {
        assert_eq!(pid(LIST, 49155), Some(743));
        assert_eq!(pid(LIST, 49156), None);
        assert_eq!(connected(LIST, at(8099), at(49155)), Some(709));
        assert_eq!(pid("", 49155), None);
        // Nobody can tell which one it is.
        assert_eq!(pid(&format!("{LIST}{LIST}"), 49155), None);
    }

    #[test]
    fn a_program_cannot_take_the_number_of_another_one_with_its_name() {
        let named = |name: &str| {
            let zeros = ",,,0,0,0,0,0,,,,,,,,,,,,";
            let row = LIST.lines().last().unwrap().replace("49155", "49156");
            format!("{LIST}19:41:32.7,{name}.81{zeros}\n{row}\n")
        };
        for name in [
            "App",
            "a b.743",
            "a:743",
            "x\n19:41:32.7,a.743",
            "tcp4 a<->b",
        ] {
            assert_eq!(pid(&named(name), 49156), Some(81), "{name}");
        }
        for name in [
            "a.743,",
            "x\n19:41:32.7,a.743,",
            "x\n1,a.743,,,",
            "tcp4 a<->b,lo0",
        ] {
            assert_eq!(pid(&named(name), 49156), None, "{name}");
        }
    }

    #[test]
    fn only_the_system_process_is_the_reader() {
        assert!(is_reader("  271 /usr/libexec/diskimagesiod\n"));
        assert!(!is_reader("  501 /usr/libexec/diskimagesiod\n"));
        assert!(!is_reader("  271 /tmp/usr/libexec/diskimagesiod\n"));
        assert!(!is_reader(""));
    }

    #[test]
    fn a_connection_of_this_process_belongs_to_it_and_not_to_the_reader() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = listener.local_addr().unwrap();
        let client = std::net::TcpStream::connect(server).unwrap();
        let found = of(client.local_addr().unwrap(), server).unwrap();
        assert_eq!(found.pid, std::process::id());
        assert!(!found.reader);
    }
}
