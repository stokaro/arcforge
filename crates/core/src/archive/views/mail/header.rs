//! Message header fields (RFC 5322), MIME parameters (RFC 2045, RFC 2231)
//! and encoded words (RFC 2047). Nothing here reads the source.

/// The fields of one header block, unfolded, in their order. Names are in
/// lower case; values keep their bytes.
#[derive(Debug, Default)]
pub(super) struct Headers {
    fields: Vec<(String, Vec<u8>)>,
}

impl Headers {
    pub fn push(&mut self, line: &[u8]) -> bool {
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            return false;
        };
        let name = &line[..colon];
        if !is_field_name(name) {
            return false;
        }
        let name = String::from_utf8_lossy(name)
            .trim_end()
            .to_ascii_lowercase();
        self.fields.push((name, line[colon + 1..].to_vec()));
        true
    }

    /// Add a folded continuation line to the last field.
    pub fn continue_last(&mut self, line: &[u8]) -> bool {
        match self.fields.last_mut() {
            Some((_, value)) => {
                value.extend_from_slice(line);
                true
            }
            None => false,
        }
    }

    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.fields
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| trim(value))
    }

    /// The field as text, its encoded words decoded.
    pub fn text(&self, name: &str) -> Option<String> {
        self.get(name).map(decode_words).filter(|t| !t.is_empty())
    }

    /// The field as it is stored, for the details of an entry.
    pub fn raw(&self, name: &str) -> Option<String> {
        self.get(name).map(lossy).filter(|t| !t.is_empty())
    }
}

/// A field name: printable US-ASCII except the colon (RFC 5322 3.6.8).
pub(super) fn is_field_name(name: &[u8]) -> bool {
    let name = trim_end(name);
    !name.is_empty() && name.iter().all(|&b| (33..=126).contains(&b) && b != b':')
}

pub(super) fn trim(value: &[u8]) -> &[u8] {
    let start = value
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(value.len());
    trim_end(&value[start..])
}

fn trim_end(value: &[u8]) -> &[u8] {
    let end = value
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map_or(0, |i| i + 1);
    &value[..end]
}

/// Text in UTF-8, or in Windows-1252 when it is not UTF-8, as mail clients
/// read 8-bit headers that name no charset.
pub(super) fn lossy(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
    }
}

fn charset(label: &str, bytes: &[u8]) -> String {
    match encoding_rs::Encoding::for_label(label.trim().as_bytes()) {
        Some(encoding) => encoding.decode(bytes).0.into_owned(),
        None => lossy(bytes),
    }
}

/// Decode the RFC 2047 encoded words of `value`. Whitespace between two
/// encoded words is dropped; other text stays.
pub(super) fn decode_words(value: &[u8]) -> String {
    let mut text = String::new();
    let mut rest = value;
    let mut gap = String::new();
    let mut after_word = false;
    while !rest.is_empty() {
        if rest.starts_with(b"=?")
            && let Some((decoded, used)) = encoded_word(rest)
        {
            if !after_word {
                text.push_str(&gap);
            }
            gap.clear();
            text.push_str(&decoded);
            rest = &rest[used..];
            after_word = true;
            continue;
        }
        let next = rest[1..]
            .windows(2)
            .position(|w| w == b"=?")
            .map_or(rest.len(), |i| i + 1);
        let plain = lossy(&rest[..next]);
        if after_word && plain.chars().all(char::is_whitespace) {
            gap.push_str(&plain);
        } else {
            text.push_str(&gap);
            gap.clear();
            text.push_str(&plain);
            after_word = false;
        }
        rest = &rest[next..];
    }
    text.push_str(&gap);
    text.split(['\r', '\n'])
        .collect::<String>()
        .trim()
        .to_owned()
}

/// One `=?charset?B|Q?text?=` word at the start of `input`: its text and
/// the bytes it took.
fn encoded_word(input: &[u8]) -> Option<(String, usize)> {
    let body = &input[2..];
    let first = body.iter().position(|&b| b == b'?')?;
    let label = std::str::from_utf8(&body[..first]).ok()?;
    // RFC 2231 adds a language after a star.
    let label = label.split('*').next()?;
    let kind = *body.get(first + 1)?;
    if body.get(first + 2) != Some(&b'?') {
        return None;
    }
    let data = &body[first + 3..];
    let end = data.windows(2).position(|w| w == b"?=")?;
    let encoded = &data[..end];
    if encoded.iter().any(|b| b.is_ascii_whitespace()) {
        return None;
    }
    let bytes = match kind.to_ascii_uppercase() {
        b'B' => super::transfer::decode_base64(encoded),
        b'Q' => {
            let mut bytes = Vec::with_capacity(encoded.len());
            let mut i = 0;
            while i < encoded.len() {
                match encoded[i] {
                    b'_' => bytes.push(b' '),
                    b'=' if hex_pair(&encoded[i + 1..]).is_some() => {
                        bytes.push(hex_pair(&encoded[i + 1..])?);
                        i += 2;
                    }
                    byte => bytes.push(byte),
                }
                i += 1;
            }
            bytes
        }
        _ => return None,
    };
    Some((charset(label, &bytes), 2 + first + 3 + end + 2))
}

fn hex_pair(bytes: &[u8]) -> Option<u8> {
    let high = (*bytes.first()? as char).to_digit(16)?;
    let low = (*bytes.get(1)? as char).to_digit(16)?;
    Some((high * 16 + low) as u8)
}

/// A `Content-Type` or `Content-Disposition` value: the value before the
/// first semicolon in lower case, and its parameters with names in lower
/// case, RFC 2231 continuations joined and charsets decoded.
#[derive(Debug, Default)]
pub(super) struct Parameters {
    pub value: String,
    pub list: Vec<(String, String)>,
}

impl Parameters {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.list
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

pub(super) fn parameters(field: &[u8]) -> Parameters {
    let mut items = split_parameters(field).into_iter();
    let value = items
        .next()
        .map(|first| lossy(trim(&first)).to_ascii_lowercase())
        .unwrap_or_default();
    // Name, section and whether the section is extended (charset'lang'%XX).
    let mut sections: Vec<(String, Option<u32>, bool, Vec<u8>)> = Vec::new();
    for item in items {
        let Some(equals) = item.iter().position(|&b| b == b'=') else {
            continue;
        };
        let name = lossy(trim(&item[..equals])).to_ascii_lowercase();
        let raw = trim(&item[equals + 1..]);
        let value = unquote(raw);
        let (name, extended) = match name.strip_suffix('*') {
            Some(base) => (base.to_owned(), true),
            None => (name, false),
        };
        let (name, section) = match name.rsplit_once('*') {
            Some((base, number)) if number.bytes().all(|b| b.is_ascii_digit()) => {
                (base.to_owned(), number.parse().ok())
            }
            _ => (name, None),
        };
        if name.is_empty() {
            continue;
        }
        sections.push((name, section, extended, value));
    }
    let mut list: Vec<(String, String)> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for (name, ..) in &sections {
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    for name in names {
        let mut parts: Vec<&(String, Option<u32>, bool, Vec<u8>)> =
            sections.iter().filter(|(n, ..)| *n == name).collect();
        // A parameter given both ways: RFC 2231 says the extended form
        // wins.
        let plain = parts
            .iter()
            .find(|(_, section, ext, _)| section.is_none() && !ext);
        let joined = parts
            .iter()
            .any(|(_, section, ext, _)| section.is_some() || *ext);
        if !joined {
            if let Some((_, _, _, value)) = plain {
                list.push((name, decode_words(value)));
            }
            continue;
        }
        parts.retain(|(_, section, ext, _)| section.is_some() || *ext);
        parts.sort_by_key(|(_, section, ..)| section.unwrap_or(0));
        let mut label = String::new();
        let mut bytes = Vec::new();
        for (index, (_, _, extended, value)) in parts.iter().enumerate() {
            let mut value = value.as_slice();
            if *extended && index == 0 {
                // charset'language'value
                let mut fields = value.splitn(3, |&b| b == b'\'');
                let (Some(charset), Some(_), Some(rest)) =
                    (fields.next(), fields.next(), fields.next())
                else {
                    bytes.extend_from_slice(value);
                    continue;
                };
                label = lossy(charset);
                value = rest;
            }
            if *extended {
                bytes.extend(percent_decode(value));
            } else {
                bytes.extend_from_slice(value);
            }
        }
        let text = if label.is_empty() {
            decode_words(&bytes)
        } else {
            charset(&label, &bytes)
        };
        list.push((name, text));
    }
    Parameters { value, list }
}

/// Split at semicolons outside quoted strings and comments.
fn split_parameters(field: &[u8]) -> Vec<Vec<u8>> {
    let mut items = vec![Vec::new()];
    let mut quoted = false;
    let mut escaped = false;
    let mut comment = 0_u32;
    for &byte in field {
        if escaped {
            escaped = false;
        } else if byte == b'\\' && (quoted || comment > 0) {
            escaped = true;
        } else if byte == b'"' && comment == 0 {
            quoted = !quoted;
        } else if !quoted && byte == b'(' {
            comment += 1;
            continue;
        } else if !quoted && byte == b')' && comment > 0 {
            comment -= 1;
            continue;
        } else if !quoted && comment == 0 && byte == b';' {
            items.push(Vec::new());
            continue;
        }
        if comment == 0
            && let Some(last) = items.last_mut()
        {
            last.push(byte);
        }
    }
    items
}

fn unquote(raw: &[u8]) -> Vec<u8> {
    match raw {
        [b'"', inner @ .., b'"'] => {
            let mut value = Vec::with_capacity(inner.len());
            let mut escaped = false;
            for &byte in inner {
                if escaped || byte != b'\\' {
                    value.push(byte);
                    escaped = false;
                } else {
                    escaped = true;
                }
            }
            value
        }
        _ => raw.to_vec(),
    }
}

fn percent_decode(value: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(value.len());
    let mut i = 0;
    while i < value.len() {
        if value[i] == b'%'
            && let Some(byte) = hex_pair(&value[i + 1..])
        {
            bytes.push(byte);
            i += 3;
            continue;
        }
        bytes.push(value[i]);
        i += 1;
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::{Headers, decode_words, parameters};

    #[test]
    fn encoded_words_decode_in_their_charset() {
        assert_eq!(decode_words(b"=?UTF-8?B?0J7RgtGH0ZHRgg==?="), "Отчёт");
        assert_eq!(
            decode_words(b"=?iso-8859-1?Q?caf=E9_cr=E8me?="),
            "café crème"
        );
        // Whitespace between encoded words goes; around plain text it stays.
        assert_eq!(
            decode_words(b"=?utf-8?q?a?= =?utf-8?q?b?= and c"),
            "ab and c"
        );
        assert_eq!(
            decode_words(b"Re: =?utf-8?Q?r=C3=A9sum=C3=A9?="),
            "Re: résumé"
        );
        assert_eq!(decode_words(b"=?bad"), "=?bad");
        assert_eq!(decode_words(b"plain \xe9t\xe9"), "plain été");
    }

    #[test]
    fn parameters_join_rfc_2231_sections_and_decode_charsets() {
        let p = parameters(
            b"attachment; filename*0*=UTF-8''%D0%9E%D1%82; filename*1*=%D1%87%D1%91%D1%82.pdf",
        );
        assert_eq!(p.value, "attachment");
        assert_eq!(p.get("filename"), Some("Отчёт.pdf"));
        let p = parameters(b"text/plain; charset=\"utf-8\"; name=\"a \\\"b\\\".txt\" (comment)");
        assert_eq!(p.value, "text/plain");
        assert_eq!(p.get("charset"), Some("utf-8"));
        assert_eq!(p.get("name"), Some("a \"b\".txt"));
        let p = parameters(b"attachment; filename=\"=?utf-8?B?0J7RgtGH0ZHRgi5wZGY=?=\"");
        assert_eq!(p.get("filename"), Some("Отчёт.pdf"));
        let p = parameters(b"attachment; filename=plain.txt; filename*=utf-8'en'%E2%82%AC.txt");
        assert_eq!(p.get("filename"), Some("€.txt"));
        let p = parameters(b"multipart/mixed;\r\n boundary=\"----=_Part;1\"");
        assert_eq!(p.get("boundary"), Some("----=_Part;1"));
    }

    #[test]
    fn header_fields_are_found_by_name() {
        let mut headers = Headers::default();
        assert!(headers.push(b"Subject: =?utf-8?q?Hello?="));
        assert!(headers.continue_last(b" world"));
        assert!(headers.push(b"X-Empty:"));
        assert!(!headers.push(b"not a header"));
        assert!(!headers.push(b"bad name: x"));
        assert_eq!(headers.text("subject").as_deref(), Some("Hello world"));
        assert_eq!(headers.text("x-empty"), None);
    }
}
