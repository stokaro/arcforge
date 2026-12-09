//! The Quick Look extension's Open in ArcForge request.
//!
//! The Quick Look sandbox lets the extension open URLs through Launch
//! Services (its one temporary exception) but not open the file with
//! ArcForge, which claims no document types. It writes the file's path to a
//! request file in its own container, named by a random token, and opens
//! `com.stokaro.arcforge://quick-look-open/<token>`. Launch Services starts
//! ArcForge, or brings it forward, with that URL.
//!
//! ArcForge, which is not sandboxed, first checks that the URL event came
//! from its own extension (`macos::request_sender`), then reads the request
//! file once and deletes it. The URL carries no path. A web page or another
//! application that opens such a URL is refused whatever token it names, and
//! leaves the extension's requests alone. A request is read only while it
//! is fresh.
//!
//! The way to the request is walked one folder at a time from the account's
//! home folder, each opened without following a link, and the request is
//! opened, checked and deleted relative to the last folder. A link anywhere
//! below the home folder, a FIFO or a device in place of the request, or a
//! name swapped between the looks is refused; none of them can redirect the
//! read or the delete, or hold up the thread that reads requests.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rustix::fs::{AtFlags, FileType, Mode, OFlags};
use rustix::io::Errno;

/// The URL scheme ArcForge registers (`CFBundleURLTypes`). The extension's
/// `HANDOFF_URL_PREFIX` spells the same prefix.
pub(crate) const SCHEME: &str = "com.stokaro.arcforge";
/// The URL's host: the request kind.
const HOST: &str = "quick-look-open";
/// The token's length: 16 random bytes, in lowercase hexadecimal.
const TOKEN_LENGTH: usize = 32;
/// Where the extension writes requests, under the user's home: its sandbox
/// container's caches. The extension's `HANDOFF_DIRECTORY` names the same
/// folder from inside the container.
const REQUESTS: &str =
    "Library/Containers/com.stokaro.arcforge.quicklook/Data/Library/Caches/Open in ArcForge";
/// A request older than this is not served: ArcForge launches in seconds.
pub(crate) const MAX_AGE: Duration = Duration::from_secs(120);
/// A path is far shorter; anything longer is not a request.
const MAX_SIZE: u64 = 64 * 1024;

/// The token of a request URL, checked to be 32 lowercase hexadecimal digits,
/// so it can name nothing but a file in the requests folder.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Token(String);

/// Why a request was not served. The desktop logs the reason, never a path.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Refusal {
    /// No request file for the token: already served, never written, or the
    /// URL did not come from the extension.
    Missing,
    /// The request file, or a folder on the way to it, is a link.
    Link,
    /// The request is a folder, a FIFO, a device or a file with a second
    /// name, or a folder on the way is a file.
    NotAFile,
    /// Older than [`MAX_AGE`], or dated in the future.
    Stale,
    /// Empty, too long, not an absolute path, or with a NUL byte.
    Malformed,
    /// The file could not be read or deleted.
    Unreadable(std::io::ErrorKind),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => formatter.write_str("no such request"),
            Self::Link => formatter.write_str("the request or a folder on its way is a link"),
            Self::NotAFile => formatter.write_str("the request is not a regular file"),
            Self::Stale => formatter.write_str("the request is stale"),
            Self::Malformed => formatter.write_str("the request is malformed"),
            Self::Unreadable(kind) => write!(formatter, "the request could not be read: {kind}"),
        }
    }
}

/// The token of `com.stokaro.arcforge://quick-look-open/<token>`, or `None`
/// for any other URL. The scheme and host are compared without case, as
/// Launch Services may lowercase them; nothing else may follow the token.
pub(crate) fn request_token(url: &str) -> Option<Token> {
    let (scheme, rest) = url.split_once("://")?;
    let (host, token) = rest.split_once('/')?;
    let valid = scheme.eq_ignore_ascii_case(SCHEME)
        && host.eq_ignore_ascii_case(HOST)
        && token.len() == TOKEN_LENGTH
        && token
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    valid.then(|| Token(token.to_owned()))
}

/// The request file of `token` under `home`, the user's home folder.
#[cfg(test)]
pub(crate) fn request_file(home: &Path, token: &Token) -> PathBuf {
    home.join(REQUESTS).join(&token.0)
}

fn refusal(error: Errno) -> Refusal {
    match error {
        Errno::NOENT => Refusal::Missing,
        // What O_NOFOLLOW reports for a link.
        Errno::LOOP => Refusal::Link,
        Errno::NOTDIR => Refusal::NotAFile,
        other => Refusal::Unreadable(std::io::Error::from(other).kind()),
    }
}

/// Serve the request of `token` under `home`, the account's home folder,
/// once: read the path it names and delete it.
///
/// The request must be a regular file with one name, modified within
/// [`MAX_AGE`] before `now`, and no folder from `home` to it may be a link.
/// A stale or malformed request is deleted too.
pub(crate) fn take_request(
    home: &Path,
    token: &Token,
    now: SystemTime,
) -> Result<PathBuf, Refusal> {
    use std::os::unix::ffi::OsStringExt;

    let mut folder = rustix::fs::open(
        home,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(refusal)?;
    for name in REQUESTS.split('/') {
        folder = rustix::fs::openat(
            &folder,
            name,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| match error {
            // macOS reports a link opened as a folder without following
            // it as "not a folder".
            Errno::NOTDIR | Errno::LOOP => {
                match rustix::fs::statat(&folder, name, AtFlags::SYMLINK_NOFOLLOW) {
                    Ok(status) if FileType::from_raw_mode(status.st_mode) == FileType::Symlink => {
                        Refusal::Link
                    }
                    _ => Refusal::NotAFile,
                }
            }
            other => refusal(other),
        })?;
    }
    let name = token.0.as_str();
    // Non-blocking, so that a FIFO in its place does not wait for a writer.
    let opened = rustix::fs::openat(
        &folder,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(refusal)?;
    let status = rustix::fs::fstat(&opened).map_err(refusal)?;
    if FileType::from_raw_mode(status.st_mode) != FileType::RegularFile || status.st_nlink != 1 {
        return Err(Refusal::NotAFile);
    }
    let flags = rustix::fs::fcntl_getfl(&opened).map_err(refusal)?;
    rustix::fs::fcntl_setfl(&opened, flags - OFlags::NONBLOCK).map_err(refusal)?;
    // One read: whatever follows, the request is gone. The name must still
    // be the file opened, so that nothing else is deleted.
    let named = rustix::fs::statat(&folder, name, AtFlags::SYMLINK_NOFOLLOW).map_err(refusal)?;
    if (named.st_dev, named.st_ino) != (status.st_dev, status.st_ino) {
        return Err(Refusal::NotAFile);
    }
    rustix::fs::unlinkat(&folder, name, AtFlags::empty()).map_err(refusal)?;
    let mut opened = std::fs::File::from(opened);
    let unreadable = |error: std::io::Error| Refusal::Unreadable(error.kind());
    let metadata = opened.metadata().map_err(unreadable)?;
    let age = metadata
        .modified()
        .ok()
        .and_then(|modified| now.duration_since(modified).ok());
    if !age.is_some_and(|age| age <= MAX_AGE) {
        return Err(Refusal::Stale);
    }
    if metadata.len() == 0 || metadata.len() > MAX_SIZE {
        return Err(Refusal::Malformed);
    }
    let mut bytes = Vec::new();
    opened
        .by_ref()
        .take(MAX_SIZE + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() as u64 > MAX_SIZE || bytes.first() != Some(&b'/') || bytes.contains(&0) {
        return Err(Refusal::Malformed);
    }
    Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    fn token() -> Token {
        Token(TOKEN.to_owned())
    }

    #[test]
    fn a_request_url_names_its_token_and_nothing_else_does() {
        let url = format!("com.stokaro.arcforge://quick-look-open/{TOKEN}");
        assert_eq!(request_token(&url), Some(token()));
        let shouted = format!("COM.STOKARO.ARCFORGE://Quick-Look-Open/{TOKEN}");
        assert_eq!(request_token(&shouted), Some(token()));
        for url in [
            format!(
                "com.stokaro.arcforge://quick-look-open/{}",
                TOKEN.to_uppercase()
            ),
            format!("com.stokaro.arcforge://quick-look-open/{TOKEN}0"),
            format!("com.stokaro.arcforge://quick-look-open/{}", &TOKEN[1..]),
            format!("com.stokaro.arcforge://quick-look-open/{TOKEN}/"),
            format!("com.stokaro.arcforge://quick-look-open/{TOKEN}?path=/etc/hosts"),
            format!("com.stokaro.arcforge://quick-look-open/../{}", &TOKEN[3..]),
            format!("com.stokaro.arcforge://open/{TOKEN}"),
            format!("com.stokaro.arcforge:quick-look-open/{TOKEN}"),
            format!("file:///quick-look-open/{TOKEN}"),
            format!("https://quick-look-open/{TOKEN}"),
            "com.stokaro.arcforge://quick-look-open/%2e%2e%2fsecret%2ezip000000000000".to_owned(),
            String::new(),
        ] {
            assert_eq!(request_token(&url), None, "{url}");
        }
    }

    #[test]
    fn the_request_file_lies_in_the_extension_container() {
        assert_eq!(
            request_file(Path::new("/Users/someone"), &token()),
            Path::new(
                "/Users/someone/Library/Containers/com.stokaro.arcforge.quicklook/Data/Library/Caches/Open in ArcForge/0123456789abcdef0123456789abcdef"
            )
        );
    }

    /// A home folder with the requests folder in it.
    fn home() -> tempfile::TempDir {
        let home = tempfile::tempdir().expect("temporary home");
        std::fs::create_dir_all(home.path().join(REQUESTS)).expect("requests folder");
        home
    }

    fn written(home: &Path, contents: &[u8]) -> PathBuf {
        let file = request_file(home, &token());
        std::fs::write(&file, contents).expect("request file");
        file
    }

    fn take(home: &Path, now: SystemTime) -> Result<PathBuf, Refusal> {
        take_request(home, &token(), now)
    }

    #[test]
    fn a_fresh_request_is_served_once_with_its_exact_bytes() {
        use std::os::unix::ffi::OsStrExt;

        let home = home();
        let path = "/Users/someone/Zwölf café/archive-\u{301}.zip".as_bytes();
        let file = written(home.path(), path);
        let now = SystemTime::now();

        let served = take(home.path(), now).expect("served");
        assert_eq!(served.as_os_str().as_bytes(), path);
        assert!(!file.exists(), "a served request is deleted");
        assert_eq!(take(home.path(), now), Err(Refusal::Missing));
    }

    #[test]
    fn a_stale_request_is_refused_and_deleted() {
        let home = home();
        let file = written(home.path(), b"/tmp/a.zip");
        let later = SystemTime::now() + MAX_AGE + Duration::from_secs(5);
        assert_eq!(take(home.path(), later), Err(Refusal::Stale));
        assert!(!file.exists());

        written(home.path(), b"/tmp/a.zip");
        let earlier = SystemTime::now() - Duration::from_secs(60);
        assert_eq!(take(home.path(), earlier), Err(Refusal::Stale));
    }

    #[test]
    fn a_request_must_be_one_absolute_path() {
        let home = home();
        let too_long = vec![b'/'; MAX_SIZE as usize + 1];
        for contents in [
            b"".as_slice(),
            b"relative/a.zip",
            b"/tmp/a\0b.zip",
            too_long.as_slice(),
        ] {
            let file = written(home.path(), contents);
            assert_eq!(
                take(home.path(), SystemTime::now()),
                Err(Refusal::Malformed)
            );
            assert!(!file.exists());
        }
    }

    #[test]
    fn a_link_a_folder_or_a_second_name_is_not_a_request() {
        let home = home();
        let request = request_file(home.path(), &token());
        let target = home.path().join("target");
        std::fs::write(&target, b"/tmp/a.zip").expect("target");
        std::os::unix::fs::symlink(&target, &request).expect("link");
        assert_eq!(take(home.path(), SystemTime::now()), Err(Refusal::Link));
        assert!(target.exists(), "a link's target is left alone");
        assert!(request.symlink_metadata().is_ok(), "the link is left alone");
        std::fs::remove_file(&request).expect("remove link");

        std::fs::hard_link(&target, &request).expect("hard link");
        assert_eq!(take(home.path(), SystemTime::now()), Err(Refusal::NotAFile));
        assert!(
            target.exists() && request.exists(),
            "both names are left alone"
        );
        std::fs::remove_file(&request).expect("remove hard link");

        std::fs::create_dir(&request).expect("folder");
        assert_eq!(take(home.path(), SystemTime::now()), Err(Refusal::NotAFile));
    }

    #[test]
    fn a_fifo_is_refused_without_waiting_for_a_writer() {
        let home = home();
        let request = request_file(home.path(), &token());
        let made = std::process::Command::new("/usr/bin/mkfifo")
            .arg(&request)
            .status()
            .expect("mkfifo");
        assert!(made.success());
        // A blocking open would wait here for a writer that never comes.
        assert_eq!(take(home.path(), SystemTime::now()), Err(Refusal::NotAFile));
        assert!(request.symlink_metadata().is_ok(), "the FIFO is left alone");
    }

    #[test]
    fn a_linked_folder_on_the_way_redirects_neither_the_read_nor_the_delete() {
        let parts: Vec<&str> = REQUESTS.split('/').collect();
        // The requests folder itself, and one higher up.
        for linked in [parts.len(), parts.len() - 1] {
            let home = tempfile::tempdir().expect("temporary home");
            let elsewhere = home.path().join("elsewhere");
            std::fs::create_dir_all(elsewhere.join(parts[linked..].join("/")))
                .expect("folder elsewhere");
            let decoy = elsewhere.join(parts[linked..].join("/")).join(TOKEN);
            std::fs::write(&decoy, b"/tmp/a.zip").expect("decoy request");
            let parent = home.path().join(parts[..linked - 1].join("/"));
            std::fs::create_dir_all(&parent).expect("folders on the way");
            std::os::unix::fs::symlink(&elsewhere, parent.join(parts[linked - 1]))
                .expect("linked folder");
            assert!(
                request_file(home.path(), &token()).exists(),
                "the path resolves through the link"
            );
            assert_eq!(take(home.path(), SystemTime::now()), Err(Refusal::Link));
            assert!(decoy.exists(), "the file behind the link is not deleted");
        }
    }
}
