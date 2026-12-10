//! The path bytes of a local `file:` URL.
//!
//! Foundation's file system representation is not used for this: it
//! decomposes precomposed characters (an NFC name on APFS would come back
//! as different bytes) and fails for bytes that are not UTF-8. Decoding the
//! URL's percent escapes returns exactly the bytes the sender encoded.

/// The path of a local `file:` URL, with its percent escapes decoded and
/// nothing normalized, or `None` for another scheme, a remote host, a
/// relative path or an encoded NUL.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn file_url_path(url: &str) -> Option<Vec<u8>> {
    let scheme = url.get(..5)?;
    if !scheme.eq_ignore_ascii_case("file:") {
        return None;
    }
    let rest = &url[5..];
    let path = match rest.strip_prefix("//") {
        Some(authority_and_path) => {
            let slash = authority_and_path.find('/')?;
            let host = &authority_and_path[..slash];
            if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
                return None;
            }
            &authority_and_path[slash..]
        }
        None if rest.starts_with('/') => rest,
        None => return None,
    };
    // A file name's own '?' and '#' are escaped; bare ones end the path.
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let mut bytes = Vec::with_capacity(path.len());
    let mut input = path.as_bytes().iter().copied();
    while let Some(byte) = input.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let mut lookahead = input.clone();
        match (
            lookahead.next().and_then(hex),
            lookahead.next().and_then(hex),
        ) {
            (Some(high), Some(low)) => {
                bytes.push(high << 4 | low);
                input = lookahead;
            }
            // Not an escape: keep the percent sign as text.
            _ => bytes.push(b'%'),
        }
    }
    (!bytes.contains(&0)).then_some(bytes)
}

/// The value of one hexadecimal digit of a percent escape, either case.
pub(crate) fn hex(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::file_url_path;

    fn decoded(url: &str) -> Option<Vec<u8>> {
        file_url_path(url)
    }

    #[test]
    fn escapes_become_the_exact_name_bytes() {
        assert_eq!(
            decoded("file:///tmp/with%20space/-leading%20hyphen.zip").as_deref(),
            Some(&b"/tmp/with space/-leading hyphen.zip"[..])
        );
        // Precomposed and decomposed forms stay as the sender wrote them.
        assert_eq!(
            decoded("file:///tmp/Zw%C3%B6lf.zip").as_deref(),
            Some("/tmp/Zwölf.zip".as_bytes())
        );
        assert_eq!(
            decoded("file:///tmp/Zwo%CC%88lf.zip").as_deref(),
            Some("/tmp/Zwo\u{308}lf.zip".as_bytes())
        );
        // A byte that is not UTF-8 is kept.
        assert_eq!(
            decoded("file:///tmp/a%FFb.zip").as_deref(),
            Some(&b"/tmp/a\xffb.zip"[..])
        );
        assert_eq!(
            decoded("FILE://localhost/tmp/%e6%97%a5.zip").as_deref(),
            Some("/tmp/日.zip".as_bytes())
        );
        assert_eq!(
            decoded("file:/tmp/a.zip").as_deref(),
            Some(&b"/tmp/a.zip"[..])
        );
    }

    #[test]
    fn a_query_or_fragment_ends_the_path_and_stray_percent_signs_stay() {
        assert_eq!(
            decoded("file:///tmp/a%3F%23.zip?x=1#y").as_deref(),
            Some(&b"/tmp/a?#.zip"[..])
        );
        assert_eq!(
            decoded("file:///tmp/100%.zip").as_deref(),
            Some(&b"/tmp/100%.zip"[..])
        );
        assert_eq!(
            decoded("file:///tmp/%zz%4").as_deref(),
            Some(&b"/tmp/%zz%4"[..])
        );
    }

    #[test]
    fn other_schemes_hosts_relative_paths_and_nul_are_refused() {
        for url in [
            "https://example.com/a.zip",
            "file://server/share/a.zip",
            "file:relative.zip",
            "file://",
            "file",
            "",
            "file:///tmp/a%00b.zip",
        ] {
            assert_eq!(decoded(url), None, "{url}");
        }
    }
}
