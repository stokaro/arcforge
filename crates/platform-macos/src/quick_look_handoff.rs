//! The Quick Look extension's Open in ArcForge request.
//!
//! The Quick Look sandbox lets the extension open URLs through Launch
//! Services (its one temporary exception). Opening the file itself with
//! ArcForge failed in the probes, when ArcForge claimed no document types
//! (it claims them since #58; the direct open was not tried again). The
//! extension opens
//! `com.stokaro.arcforge://quick-look-open?path=<path>` with the ArcForge.app
//! around it, the previewed file's absolute path percent-encoded byte by
//! byte. Launch Services starts ArcForge, or brings it forward, with that
//! URL.
//!
//! ArcForge, which is not sandboxed, first checks that the URL event came
//! from its own extension (`macos::request_sender`) and reads the path only
//! after that. A web page or another application can open such a URL too,
//! naming any path; it is refused whatever it names. Nothing is read from
//! the extension's container.

use std::path::PathBuf;

use crate::file_url::hex;

/// The URL scheme ArcForge registers (`CFBundleURLTypes`).
pub(crate) const SCHEME: &str = "com.stokaro.arcforge";
/// The URL's host: the request kind.
const HOST: &str = "quick-look-open";
/// The query's one parameter, before the encoded path. The extension's
/// `HANDOFF_URL_PREFIX` spells the whole prefix.
const PARAMETER: &str = "path=";
/// The longest path, in bytes: `PATH_MAX` counts the terminating NUL, and
/// the system opens no longer path.
pub(crate) const MAX_PATH: usize = 1023;

/// Why a URL is not an Open in ArcForge request. The desktop logs the
/// reason, never the URL or a path.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Refusal {
    /// Another scheme, host, port, path, query or fragment.
    NotARequest,
    /// The path is empty, encoded with characters a request does not use,
    /// not absolute, longer than [`MAX_PATH`], or has a NUL byte.
    Malformed,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotARequest => formatter.write_str("not a Quick Look request"),
            Self::Malformed => formatter.write_str("the request's path is malformed"),
        }
    }
}

/// The path of `com.stokaro.arcforge://quick-look-open?path=<path>`.
///
/// The scheme and host are compared without case, as Launch Services may
/// lowercase them; the rest must be exactly `?path=` and the encoded path.
/// The extension encodes every byte other than an ASCII letter, digit, `-`,
/// `.`, `_` or `~`, the slashes included, so the encoded path may hold
/// nothing else: no `/`, `&`, `=`, `+`, `#` or a second parameter. The
/// decoded bytes are exactly what the extension encoded, with nothing
/// normalized here. The extension encodes Foundation's file system
/// representation, which spells precomposed names decomposed, so the
/// desktop canonicalizes the path to the file system's own spelling, as it
/// does for a bookmark. A name whose decomposed spelling passes 1023 bytes
/// fails in the extension, even if its precomposed spelling would fit.
pub(crate) fn request_path(url: &str) -> Result<PathBuf, Refusal> {
    use std::os::unix::ffi::OsStringExt;

    let (scheme, rest) = url.split_once("://").ok_or(Refusal::NotARequest)?;
    let (host, query) = rest.split_once('?').ok_or(Refusal::NotARequest)?;
    if !scheme.eq_ignore_ascii_case(SCHEME) || !host.eq_ignore_ascii_case(HOST) {
        return Err(Refusal::NotARequest);
    }
    let encoded = query.strip_prefix(PARAMETER).ok_or(Refusal::NotARequest)?;
    // Three characters per byte at most; anything longer is refused before
    // it is decoded.
    if encoded.len() > 3 * MAX_PATH {
        return Err(Refusal::Malformed);
    }
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut input = encoded.bytes();
    while let Some(byte) = input.next() {
        match byte {
            b'%' => {
                let high = input.next().and_then(hex).ok_or(Refusal::Malformed)?;
                let low = input.next().and_then(hex).ok_or(Refusal::Malformed)?;
                bytes.push(high << 4 | low);
            }
            byte if unreserved(byte) => bytes.push(byte),
            _ => return Err(Refusal::Malformed),
        }
    }
    if bytes.first() != Some(&b'/') || bytes.len() > MAX_PATH || bytes.contains(&0) {
        return Err(Refusal::Malformed);
    }
    Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

/// RFC 3986's unreserved characters, which the extension leaves as they are.
fn unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~')
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStrExt;

    use super::*;

    /// The URL the extension forms for this path; its tests and the native
    /// check's spell the same pair.
    const URL: &str = "com.stokaro.arcforge://quick-look-open?path=%2FUsers%2Fsomeone%2FZw%C3%B6lf%20caf%C3%A9%2Fa%20b.zip";
    const PATH: &str = "/Users/someone/Zwölf café/a b.zip";

    #[test]
    fn a_request_url_names_its_path_exactly() {
        assert_eq!(request_path(URL), Ok(PathBuf::from(PATH)));
        let shouted = URL.replacen(
            "com.stokaro.arcforge://quick-look-open",
            "COM.STOKARO.ARCFORGE://Quick-Look-Open",
            1,
        );
        assert_eq!(request_path(&shouted), Ok(PathBuf::from(PATH)));
        // Lowercase escapes, unreserved characters left as they are,
        // decomposed names and bytes that are not UTF-8 all keep their
        // bytes.
        let url = "com.stokaro.arcforge://quick-look-open?path=%2ftmp%2fA-z_0.9~cafe%CC%81%FF.zip";
        assert_eq!(
            request_path(url).expect("path").as_os_str().as_bytes(),
            b"/tmp/A-z_0.9~cafe\xcc\x81\xff.zip"
        );
    }

    #[test]
    fn anything_but_the_request_shape_is_not_a_request() {
        for url in [
            "com.stokaro.arcforge://quick-look-open/?path=%2Ftmp%2Fa.zip",
            "com.stokaro.arcforge://quick-look-open:80?path=%2Ftmp%2Fa.zip",
            "com.stokaro.arcforge://someone@quick-look-open?path=%2Ftmp%2Fa.zip",
            "com.stokaro.arcforge://quick-look-open?file=%2Ftmp%2Fa.zip",
            "com.stokaro.arcforge://quick-look-open?Path=%2Ftmp%2Fa.zip",
            "com.stokaro.arcforge://quick-look-open",
            "com.stokaro.arcforge://quick-look-open/0123456789abcdef0123456789abcdef",
            "com.stokaro.arcforge://open?path=%2Ftmp%2Fa.zip",
            "com.stokaro.arcforge:quick-look-open?path=%2Ftmp%2Fa.zip",
            "file:///tmp/a.zip",
            "https://quick-look-open?path=%2Ftmp%2Fa.zip",
            "",
        ] {
            assert_eq!(request_path(url), Err(Refusal::NotARequest), "{url}");
        }
    }

    #[test]
    fn a_path_must_be_strictly_encoded_absolute_and_bounded() {
        let prefix = "com.stokaro.arcforge://quick-look-open?path=";
        let longest = format!("%2F{}", "a".repeat(MAX_PATH - 1));
        let too_long = format!("%2F{}", "a".repeat(MAX_PATH));
        assert_eq!(
            request_path(&format!("{prefix}{longest}"))
                .expect("the longest path")
                .as_os_str()
                .len(),
            MAX_PATH
        );
        for encoded in [
            "",
            // Not absolute.
            "tmp%2Fa.zip",
            "a.zip",
            // A NUL byte.
            "%2Ftmp%2Fa%00b.zip",
            // Characters the extension always encodes.
            "/tmp/a.zip",
            "%2Ftmp%2Fa b.zip",
            "%2Ftmp%2Fa+b.zip",
            "%2Ftmp%2Fa.zip&path=%2Fetc%2Fhosts",
            "%2Ftmp%2Fa.zip#fragment",
            "%2Ftmp%2Fa.zip?",
            "%2Ftmp%2Fa=b.zip",
            "%2Ftmp%2F%C3%A9.zip%",
            // Escapes that are not two hexadecimal digits.
            "%2Ftmp%2F100%.zip",
            "%2Ftmp%2F%zz.zip",
            "%2Ftmp%2Fa.zip%4",
            "%2Ftmp%2F%2",
            too_long.as_str(),
        ] {
            let url = format!("{prefix}{encoded}");
            assert_eq!(request_path(&url), Err(Refusal::Malformed), "{url}");
        }
    }

    #[test]
    fn every_byte_but_nul_comes_back_as_encoded() {
        // Encoded as the extension does: every byte that is not unreserved
        // as an uppercase escape.
        let path: Vec<u8> = std::iter::once(b'/').chain(1..=255).collect();
        let encoded: String = path
            .iter()
            .map(|&byte| {
                if unreserved(byte) {
                    char::from(byte).to_string()
                } else {
                    format!("%{byte:02X}")
                }
            })
            .collect();
        let url = format!("{SCHEME}://{HOST}?{PARAMETER}{encoded}");
        assert_eq!(
            request_path(&url).expect("path").as_os_str().as_bytes(),
            &path[..]
        );
    }
}
