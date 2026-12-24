//! The header of a rebuilt message: the fields that the store has, and those
//! that are made from properties. Text of the store never starts a field, a
//! part or the body by itself.

use std::fmt::Write as _;

use super::database::{Each, Result};

/// RFC 5322 2.1.1: the longest line without its end.
const MAX_LINE: usize = 998;
/// The longest line of the store that is kept. Longer ones are no header.
const MOST_LINE: usize = 1 << 20;
/// The most that a signed content has before its first part.
pub(super) const MOST_FIELDS: usize = 64 * 1024;

pub(super) const NOTE: &str = "X-ArcForge-Note: Rebuilt from an Outlook file.\r\n \
                               This is not the message as it was received.\r\n";

/// The fields that a message has from the store.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Seen {
    /// Any field at all.
    pub any: bool,
    pub from: bool,
    pub to: bool,
    pub cc: bool,
    pub bcc: bool,
    pub subject: bool,
    pub date: bool,
}

impl Seen {
    fn field(&mut self, name: &str) {
        self.any = true;
        match name {
            "from" => self.from = true,
            "to" => self.to = true,
            "cc" => self.cc = true,
            "bcc" => self.bcc = true,
            "subject" => self.subject = true,
            "date" => self.date = true,
            _ => {}
        }
    }
}

/// Passes on the header fields of a text (RFC 5322 2.2) up to the first blank
/// line after one. What follows is of the parts of the message or of another
/// message: some programs put the headers of the parts there, which start
/// with two hyphens.
#[derive(Default)]
pub(super) struct Filter {
    line: Vec<u8>,
    too_long: bool,
    after_return: bool,
    /// Whether a line came before, and whether it is kept, so that the lines
    /// that go on from it are.
    begun: bool,
    keeps: bool,
    /// Whether a field came before, and whether a blank line ended them.
    fields: bool,
    ended: bool,
    /// The headers of the parts have begun.
    parts: bool,
    pub seen: Seen,
    /// How many lines are no field of this message.
    pub left_out: u64,
    /// How many lines come after the blank one, without those of the parts.
    pub after_end: u64,
}

impl Filter {
    /// The next bytes of the text, as UTF-8.
    pub fn feed(&mut self, bytes: &[u8], out: Each<'_>) -> Result<()> {
        for &byte in bytes {
            let after_return = std::mem::replace(&mut self.after_return, byte == b'\r');
            match byte {
                b'\n' if after_return => {}
                b'\r' | b'\n' => self.end_line(&mut *out)?,
                _ if self.line.len() < MOST_LINE => self.line.push(byte),
                _ => self.too_long = true,
            }
        }
        Ok(())
    }

    pub fn finish(&mut self, out: Each<'_>) -> Result<()> {
        self.end_line(out)
    }

    fn end_line(&mut self, out: Each<'_>) -> Result<()> {
        let line = std::mem::take(&mut self.line);
        let too_long = std::mem::take(&mut self.too_long);
        let line = one_line(&String::from_utf8_lossy(&line));
        if line.trim().is_empty() {
            self.ended |= self.fields && !line.starts_with([' ', '\t']);
            return Ok(());
        }
        if self.ended {
            self.parts |= line.starts_with("--");
            self.after_end += u64::from(!self.parts);
            return Ok(());
        }
        let begun = std::mem::replace(&mut self.begun, true);
        if line.starts_with([' ', '\t']) && begun {
            if self.keeps && !too_long {
                return fold(&line, out);
            }
            self.left_out += u64::from(self.keeps);
            return Ok(());
        }
        let name = line.split(':').next().unwrap_or_default();
        let field = name.trim_end().to_ascii_lowercase();
        let is_field = name.len() < line.len()
            && !name.starts_with("--")
            && !field.is_empty()
            && field.bytes().all(|byte| byte.is_ascii_graphic());
        if !is_field || too_long {
            self.keeps = false;
            // Outlook writes this line before the headers.
            let known = line.starts_with("Microsoft Mail Internet Headers");
            self.left_out += u64::from(!known);
            return Ok(());
        }
        self.fields = true;
        self.keeps = !(field.starts_with("content-")
            || field == "mime-version"
            || field == "x-arcforge-note");
        if self.keeps {
            self.seen.field(&field);
            fold(&line, out)
        } else {
            Ok(())
        }
    }
}

/// A text without the characters that end a line for some reader.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\t' => '\t',
            '\u{2028}' | '\u{2029}' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect()
}

/// Write a line, and break one that is too long at a space (RFC 5322 2.2.3).
/// A word that is longer than a line stays whole.
fn fold(line: &str, out: Each<'_>) -> Result<()> {
    if line.len() <= MAX_LINE {
        return out(format!("{}\r\n", line.trim_end()).as_bytes());
    }
    let indent = if line.starts_with([' ', '\t']) {
        " "
    } else {
        ""
    };
    let mut text = String::with_capacity(line.len() + 64);
    let mut used = 0;
    for word in line.split([' ', '\t']).filter(|word| !word.is_empty()) {
        if used == 0 {
            text.push_str(indent);
            used = indent.len();
        } else if used + 1 + word.len() > MAX_LINE {
            text.push_str("\r\n ");
            used = 1;
        } else {
            text.push(' ');
            used += 1;
        }
        text.push_str(word);
        used += word.len();
    }
    text.push_str("\r\n");
    out(text.as_bytes())
}

/// RFC 2047: a text for a field such as `Subject`.
pub(super) fn words(text: &str) -> String {
    let text = one_line(text);
    let text = text.trim();
    let plain = text.bytes().all(|byte| (0x20..0x7f).contains(&byte));
    if plain && !text.contains("=?") && text.len() < 900 {
        text.to_owned()
    } else {
        encoded_words(text)
    }
}

fn encoded_words(text: &str) -> String {
    // 42 bytes of text are 68 characters of an encoded word, which has 75 at
    // most.
    const MOST: usize = 42;
    let mut words = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.floor_char_boundary(MOST);
        let mut word = b"=?utf-8?B?".to_vec();
        base64(&rest.as_bytes()[..end], &mut word);
        word.extend_from_slice(b"?=");
        words.push(String::from_utf8_lossy(&word).into_owned());
        rest = &rest[end..];
    }
    words.join("\r\n ")
}

/// A person for `To` or `From`, and whether they have an Internet address.
/// Without one they are a group with nobody in it, which RFC 6854 allows, so
/// no address is made up.
pub(super) fn mailbox(name: &str, address: &str) -> (String, bool) {
    let (name, address) = (one_line(name), one_line(address));
    let (name, address) = (name.trim(), address.trim());
    let valid = address
        .rsplit_once('@')
        .is_some_and(|(local, domain)| !local.is_empty() && !domain.is_empty())
        && address.len() < 900
        && address
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && !b"<>()[],;:\\\"".contains(&byte))
        && address.matches('@').count() == 1;
    if valid {
        return if name.is_empty() || name == address {
            (address.to_owned(), true)
        } else {
            (format!("{} <{address}>", phrase(name)), true)
        };
    }
    // An address that is not ASCII can still be read by a person.
    let shown = match (name, address) {
        ("", "") => "Unknown".to_owned(),
        ("", address) => address.to_owned(),
        (name, address) if address.contains('@') && address != name => {
            format!("{name} ({address})")
        }
        (name, _) => name.to_owned(),
    };
    (format!("{} :;", phrase(&shown)), false)
}

/// RFC 5322 3.2.5: the name of a person.
fn phrase(name: &str) -> String {
    let plain = name.bytes().all(|byte| (0x20..0x7f).contains(&byte));
    if !plain || name.contains("=?") || name.len() > 200 {
        return encoded_words(name);
    }
    let mut quoted = String::with_capacity(name.len() + 2);
    quoted.push('"');
    for c in name.chars() {
        if matches!(c, '"' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted
}

/// The message IDs in a property, when they are such.
pub(super) fn message_ids(text: &str) -> Option<String> {
    let ids: Vec<&str> = text.split_ascii_whitespace().collect();
    let is_id = |id: &&str| {
        id.len() < 900
            && id.starts_with('<')
            && id.ends_with('>')
            && id.bytes().all(|byte| byte.is_ascii_graphic())
    };
    (!ids.is_empty() && ids.iter().all(is_id)).then(|| ids.join("\r\n "))
}

/// RFC 5322 3.3, in UTC.
pub(super) fn date(seconds: i64) -> Option<String> {
    let time = jiff::Timestamp::from_second(seconds).ok()?;
    let time = jiff::tz::TimeZone::UTC.to_datetime(time);
    // The format has four digits for the year.
    (time.year() >= 1900).then(|| time.strftime("%a, %d %b %Y %H:%M:%S +0000").to_string())
}

/// A content ID without its brackets, when it can be in a header.
pub(super) fn content_id(text: &str) -> Option<String> {
    let id = text.trim().trim_start_matches('<').trim_end_matches('>');
    let fits = !id.is_empty()
        && id.len() < 900
        && id
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b'<' && byte != b'>');
    fits.then(|| id.to_owned())
}

/// RFC 2045 5.1: the type of an attachment without its parameters. A
/// multipart or a message cannot be base64, and the store has the whole file.
pub(super) fn media_type(text: &str) -> String {
    let essence = text.split(';').next().unwrap_or_default().trim();
    let token = |word: &str| {
        !word.is_empty()
            && word.len() < 100
            && word
                .bytes()
                .all(|byte| byte.is_ascii_graphic() && !b"()<>@,;:\\\"/[]?=".contains(&byte))
    };
    match essence.split_once('/') {
        Some((kind, name))
            if token(kind)
                && token(name)
                && !kind.eq_ignore_ascii_case("multipart")
                && !kind.eq_ignore_ascii_case("message") =>
        {
            essence.to_ascii_lowercase()
        }
        _ => "application/octet-stream".into(),
    }
}

/// The name of an attachment as the store has it, but no path.
pub(super) fn attachment_name(text: &str) -> Option<String> {
    let name = text.rsplit(['/', '\\']).next().unwrap_or(text);
    let name = one_line(name);
    let name = name.trim();
    (!name.is_empty() && !matches!(name, "." | "..")).then(|| name.to_owned())
}

/// The `Content-Disposition` field of a part (RFC 2183, RFC 2231).
pub(super) fn disposition(kind: &str, name: &str) -> String {
    let mut field = format!("Content-Disposition: {kind};");
    let plain = name
        .bytes()
        .all(|byte| (0x20..0x7f).contains(&byte) && !matches!(byte, b'"' | b'\\' | b'%'));
    if plain && name.len() <= 60 {
        let _ = write!(field, "\r\n filename=\"{name}\"\r\n");
        return field;
    }
    let mut encoded = String::new();
    let mut parts = Vec::new();
    for c in name.chars() {
        // A character is not split, because some readers decode each part.
        if encoded.len() > 48 {
            parts.push(std::mem::take(&mut encoded));
        }
        let mut bytes = [0; 4];
        for &byte in c.encode_utf8(&mut bytes).as_bytes() {
            if byte.is_ascii_alphanumeric() || b"-._".contains(&byte) {
                encoded.push(char::from(byte));
            } else {
                let _ = write!(encoded, "%{byte:02X}");
            }
        }
    }
    parts.push(encoded);
    if let [name] = &parts[..] {
        let _ = write!(field, "\r\n filename*=utf-8''{name}\r\n");
        return field;
    }
    let last = parts.len() - 1;
    for (index, part) in parts.iter().enumerate() {
        let charset = if index == 0 { "utf-8''" } else { "" };
        let end = if index == last { "" } else { ";" };
        let _ = write!(field, "\r\n filename*{index}*={charset}{part}{end}");
    }
    field.push_str("\r\n");
    field
}

/// The start of some content that is a `multipart/signed` with fields about
/// it and nothing else.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct SignedEntity {
    /// Whether it has the field `MIME-Version` itself.
    pub version: bool,
}

pub(super) fn signed_entity(head: &[u8]) -> Option<SignedEntity> {
    let end = head.windows(4).position(|end| end == b"\r\n\r\n")?;
    let fields = std::str::from_utf8(&head[..end]).ok()?;
    let (mut signed, mut version, mut any) = (false, false, false);
    for line in fields.split("\r\n") {
        if line.starts_with([' ', '\t']) {
            if !any || line.trim().is_empty() {
                return None;
            }
            continue;
        }
        any = true;
        let (name, value) = line.split_once(':')?;
        let name = name.to_ascii_lowercase();
        if name == "mime-version" && !version {
            version = true;
            continue;
        }
        if !name.starts_with("content-") || !name.bytes().all(|byte| byte.is_ascii_graphic()) {
            return None;
        }
        if name == "content-type" {
            let essence = value.split(';').next().unwrap_or_default().trim();
            signed = essence.eq_ignore_ascii_case("multipart/signed");
        }
    }
    let lines = fields.lines().count() == fields.split("\r\n").count();
    (signed && lines && !fields.contains('\0')).then_some(SignedEntity { version })
}

/// RFC 3986 2.1, for the ID in a `cid:` link.
pub(super) fn percent_decoded(text: &[u8]) -> String {
    let digit = |byte: Option<&u8>| char::from(*byte?).to_digit(16);
    let mut bytes = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let pair = (digit(text.get(at + 1)), digit(text.get(at + 2)));
        if let (b'%', (Some(high), Some(low))) = (text[at], pair) {
            bytes.push((high * 16 + low) as u8);
            at += 3;
        } else {
            bytes.push(text[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// RFC 4648 4: append `bytes` to `text`.
pub(super) fn base64(bytes: &[u8], text: &mut Vec<u8>) {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    for chunk in bytes.chunks(3) {
        let mut three = [0; 3];
        three[..chunk.len()].copy_from_slice(chunk);
        let [a, b, c] = three.map(usize::from);
        let digits = [
            a >> 2,
            (a & 3) << 4 | b >> 4,
            (b & 15) << 2 | c >> 6,
            c & 63,
        ];
        for (index, digit) in digits.into_iter().enumerate() {
            text.push(if index <= chunk.len() {
                ALPHABET[digit]
            } else {
                b'='
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filtered(text: &str) -> (String, Filter) {
        let mut whole = Vec::new();
        let mut filter = Filter::default();
        // In pieces, as the store gives it.
        for piece in text.as_bytes().chunks(7) {
            filter
                .feed(piece, &mut |bytes| {
                    whole.extend_from_slice(bytes);
                    Ok(())
                })
                .unwrap();
        }
        filter
            .finish(&mut |bytes| {
                whole.extend_from_slice(bytes);
                Ok(())
            })
            .unwrap();
        (String::from_utf8(whole).unwrap(), filter)
    }

    #[test]
    fn stored_headers_keep_their_fields_up_to_the_first_blank_line() {
        let (text, filter) = filtered(
            "Microsoft Mail Internet Headers Version 2.0\r\n\
             Received: from a\r\n\tby b\r\n\
             From: A <a@example.org>\r\n\
             To: b@example.org\n\
             Subject: caf\u{e9} \u{2028}X: y\r\
             Content-Type: multipart/mixed;\r\n boundary=x\r\n\
             MIME-Version: 1.0\r\n\
             no field\r\n\
             bad name: 1\r\n and its next line\r\n\
             From: again@example.org\r\n\
             X-Last: 1\0\u{b}2\r\n \r\n\
             \r\nMessage-ID: <inner@example.org>\r\n\r\nText\r\n--x\r\nX-Part: 1\r\n",
        );
        assert_eq!(
            text,
            "Received: from a\r\n\tby b\r\nFrom: A <a@example.org>\r\nTo: b@example.org\r\n\
             Subject: caf\u{e9}  X: y\r\nFrom: again@example.org\r\nX-Last: 1  2\r\n"
        );
        assert_eq!((filter.left_out, filter.after_end), (2, 2));
        let seen = filter.seen;
        assert!(seen.any && seen.from && seen.to && seen.subject);
        assert!(!seen.cc && !seen.bcc && !seen.date);
        let (text, filter) = filtered("nothing here\r\n and here\r\n--x\r\n");
        assert_eq!(text, "");
        assert!(!filter.seen.any);
    }

    #[test]
    fn long_header_lines_are_broken_at_spaces() {
        let long = "word ".repeat(1000);
        let (text, _) = filtered(&format!("X-Long: {long}\r\n more {long}\r\nTo: a\r\n"));
        assert!(text.lines().all(|line| line.len() <= MAX_LINE));
        assert!(text.lines().all(|line| !line.trim().is_empty()));
        assert_eq!(text.split_whitespace().count(), 2 * 1000 + 4);
        assert!(text.ends_with("\r\nTo: a\r\n"));
        // A word cannot be broken without changing it.
        let word = "x".repeat(3000);
        let (text, _) = filtered(&format!("X-Long: {word}\r\n"));
        assert_eq!(text, format!("X-Long:\r\n {word}\r\n"));
        let (text, filter) = filtered(&format!("X: {}\r\n y\r\nTo: a\r\n", "x".repeat(MOST_LINE)));
        assert_eq!(text, "To: a\r\n");
        assert_eq!(filter.left_out, 1);
    }

    #[test]
    fn names_and_subjects_cannot_add_a_field() {
        let (person, known) = mailbox("A\r\nBcc: x@example.org", "a@example.org");
        assert_eq!(person, "\"A  Bcc: x@example.org\" <a@example.org>");
        assert!(known);
        assert_eq!(
            mailbox("a \"b\" \\", "a@example.org").0,
            "\"a \\\"b\\\" \\\\\" <a@example.org>"
        );
        assert_eq!(mailbox("", "a@example.org").0, "a@example.org");
        assert_eq!(
            mailbox("Reader", "/O=EXAMPLE/CN=READER"),
            ("\"Reader\" :;".into(), false)
        );
        assert_eq!(
            mailbox("x", "a@example.org>, <b@example.org").0,
            "\"x (a@example.org>, <b@example.org)\" :;"
        );
        assert_eq!(words("Plan\r\n\r\nbody"), "Plan    body");
        assert_eq!(words("План"), "=?utf-8?B?0J/Qu9Cw0L0=?=");
        assert_eq!(words("=?utf-8?Q?x?="), "=?utf-8?B?PT91dGYtOD9RP3g/PQ==?=");
        for word in words(&"Ω".repeat(500)).split("\r\n ") {
            assert!(word.len() <= 75, "{word}");
        }
        assert_eq!(
            message_ids(" <a@b>\r\n <c@d> "),
            Some("<a@b>\r\n <c@d>".into())
        );
        assert_eq!(message_ids("<a@b>\r\nX: y"), None);
        assert_eq!(content_id("<a@b>").as_deref(), Some("a@b"));
        assert_eq!(content_id("a\r\nX: y"), None);
    }

    #[test]
    fn attachments_have_the_type_and_name_of_the_store() {
        assert_eq!(media_type("Image/PNG; name=x"), "image/png");
        for other in [
            "",
            "image",
            "a/b/c",
            "message/rfc822",
            "multipart/mixed",
            "a/b\r\nX: y",
        ] {
            assert_eq!(media_type(other), "application/octet-stream", "{other:?}");
        }
        assert_eq!(
            disposition("inline", "a b.png"),
            "Content-Disposition: inline;\r\n filename=\"a b.png\"\r\n"
        );
        assert_eq!(
            disposition("attachment", "a\"%é"),
            "Content-Disposition: attachment;\r\n filename*=utf-8''a%22%25%C3%A9\r\n"
        );
        let long = disposition("attachment", &"Ω".repeat(200));
        assert!(long.lines().all(|line| line.len() <= 78), "{long}");
        assert!(long.contains("\r\n filename*0*=utf-8''%CE%A9"));
        assert_eq!(
            attachment_name("..\\dir/a:b?.txt").as_deref(),
            Some("a:b?.txt")
        );
        assert_eq!(attachment_name("dir/.."), None);
    }

    #[test]
    fn only_a_whole_signed_entity_is_copied() {
        let good = "Content-Type: multipart/signed; micalg=sha-256;\r\n\tboundary=x\r\n\r\n--x";
        let found = |text: &str| signed_entity(text.as_bytes()).map(|found| found.version);
        assert_eq!(found(good), Some(false));
        assert_eq!(found(&format!("MIME-Version: 1.0\r\n{good}")), Some(true));
        for bad in [
            "Content-Type: multipart/mixed\r\n\r\n",
            "From: x\r\nContent-Type: multipart/signed\r\n\r\n",
            "Content-Type: multipart/signed\n\nFrom: x\r\n\r\n",
            "Content-Type: multipart/signed\r\n",
            "MIME-Version: 1.0\r\nMIME-Version: 1.0\r\nContent-Type: multipart/signed\r\n\r\n",
            " Content-Type: multipart/signed\r\n\r\n",
        ] {
            assert_eq!(found(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn base64_and_dates_are_those_of_the_standards() {
        for (text, encoded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
        ] {
            let mut found = Vec::new();
            base64(text.as_bytes(), &mut found);
            assert_eq!(found, encoded.as_bytes());
        }
        assert_eq!(date(0).as_deref(), Some("Thu, 01 Jan 1970 00:00:00 +0000"));
        assert_eq!(
            date(1_705_478_401).as_deref(),
            Some("Wed, 17 Jan 2024 08:00:01 +0000")
        );
        assert_eq!(date(i64::MAX), None);
        assert_eq!(percent_decoded(b"a%40b%2"), "a@b%2");
    }
}
