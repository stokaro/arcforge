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

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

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
    /// The request file is a link, a folder or another kind of file.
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
pub(crate) fn request_file(home: &Path, token: &Token) -> PathBuf {
    home.join(REQUESTS).join(&token.0)
}

/// Serve the request in `file` once: read the path it names and delete it.
///
/// The file must be a regular file, not a link, modified within
/// [`MAX_AGE`] before `now`. A stale or malformed request is deleted too.
pub(crate) fn take_request(file: &Path, now: SystemTime) -> Result<PathBuf, Refusal> {
    use std::os::unix::ffi::OsStringExt;
    use std::os::unix::fs::MetadataExt;

    let unreadable = |error: std::io::Error| match error.kind() {
        std::io::ErrorKind::NotFound => Refusal::Missing,
        kind => Refusal::Unreadable(kind),
    };
    let link = std::fs::symlink_metadata(file).map_err(unreadable)?;
    if !link.file_type().is_file() {
        return Err(Refusal::NotAFile);
    }
    let mut opened = std::fs::File::open(file).map_err(unreadable)?;
    let metadata = opened.metadata().map_err(unreadable)?;
    // The name was replaced between the two looks: not the file checked.
    if (metadata.dev(), metadata.ino()) != (link.dev(), link.ino()) {
        return Err(Refusal::NotAFile);
    }
    // One read: whatever follows, the request is gone.
    std::fs::remove_file(file).map_err(unreadable)?;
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

    fn written(directory: &Path, contents: &[u8]) -> PathBuf {
        let file = directory.join(TOKEN);
        std::fs::write(&file, contents).expect("request file");
        file
    }

    #[test]
    fn a_fresh_request_is_served_once_with_its_exact_bytes() {
        use std::os::unix::ffi::OsStrExt;

        let directory = tempfile::tempdir().expect("temporary directory");
        let path = "/Users/someone/Zwölf café/archive-\u{301}.zip".as_bytes();
        let file = written(directory.path(), path);
        let now = SystemTime::now();

        let served = take_request(&file, now).expect("served");
        assert_eq!(served.as_os_str().as_bytes(), path);
        assert!(!file.exists(), "a served request is deleted");
        assert_eq!(take_request(&file, now), Err(Refusal::Missing));
    }

    #[test]
    fn a_stale_request_is_refused_and_deleted() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let file = written(directory.path(), b"/tmp/a.zip");
        let later = SystemTime::now() + MAX_AGE + Duration::from_secs(5);
        assert_eq!(take_request(&file, later), Err(Refusal::Stale));
        assert!(!file.exists());

        let file = written(directory.path(), b"/tmp/a.zip");
        let earlier = SystemTime::now() - Duration::from_secs(60);
        assert_eq!(take_request(&file, earlier), Err(Refusal::Stale));
    }

    #[test]
    fn a_request_must_be_one_absolute_path() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let too_long = vec![b'/'; MAX_SIZE as usize + 1];
        for contents in [
            b"".as_slice(),
            b"relative/a.zip",
            b"/tmp/a\0b.zip",
            too_long.as_slice(),
        ] {
            let file = written(directory.path(), contents);
            assert_eq!(
                take_request(&file, SystemTime::now()),
                Err(Refusal::Malformed)
            );
            assert!(!file.exists());
        }
    }

    #[test]
    fn a_link_or_a_folder_is_not_a_request() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let target = directory.path().join("target");
        std::fs::write(&target, b"/tmp/a.zip").expect("target");
        let link = directory.path().join(TOKEN);
        std::os::unix::fs::symlink(&target, &link).expect("link");
        assert_eq!(
            take_request(&link, SystemTime::now()),
            Err(Refusal::NotAFile)
        );
        assert!(target.exists(), "a link's target is left alone");

        let folder = directory.path().join("folder");
        std::fs::create_dir(&folder).expect("folder");
        assert_eq!(
            take_request(&folder, SystemTime::now()),
            Err(Refusal::NotAFile)
        );
    }
}
