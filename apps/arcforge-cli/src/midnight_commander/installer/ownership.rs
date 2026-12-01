use std::io::Write as _;

use sha2::{Digest, Sha256};

pub(super) enum Edit {
    None,
    Write(Vec<u8>),
    Remove,
}

pub(super) struct Tag {
    pub label: &'static str,
    pub conflict: &'static str,
}

pub(super) struct Block<'a> {
    pub start: usize,
    pub end: usize,
    pub seed: Option<&'a str>,
    pub pad_from: Option<&'a str>,
}

impl Block<'_> {
    pub fn without(&self, bytes: &[u8]) -> Vec<u8> {
        // A later edit may have changed the prefix or may need its line separator.
        let drop_pad = self.end == bytes.len()
            && self.start > 0
            && self
                .pad_from
                .is_some_and(|prior| prior == hash(&bytes[..self.start - 1]));
        let mut outside = bytes[..self.start - usize::from(drop_pad)].to_vec();
        outside.extend_from_slice(&bytes[self.end..]);
        outside
    }

    pub fn remove(&self, bytes: &[u8]) -> Edit {
        let remainder = self.without(bytes);
        if self.seed.is_some_and(|seed| seed == hash(&remainder)) {
            Edit::Remove
        } else {
            Edit::Write(remainder)
        }
    }
}

impl Tag {
    pub fn find<'a>(&self, bytes: &'a [u8]) -> Result<Option<Block<'a>>, String> {
        let begin = format!("# BEGIN ArcForge {}", self.label);
        let end = format!("# END ArcForge {}", self.label);
        let mut pending = None;
        let mut block = None;
        let mut offset = 0;
        let conflict = self.conflict;
        for line in bytes.split_inclusive(|&byte| byte == b'\n') {
            if line.starts_with(begin.as_bytes()) {
                if pending.is_some() || block.is_some() {
                    return Err(conflict.into());
                }
                let header = line
                    .strip_prefix(begin.as_bytes())
                    .and_then(|line| line.strip_prefix(b" "))
                    .and_then(|line| line.strip_suffix(b"\n"))
                    .and_then(|line| std::str::from_utf8(line).ok())
                    .ok_or(conflict)?;
                let mut fields = header.split(' ');
                let (Some("v1"), Some(seed), Some(pad), Some(expected), None) = (
                    fields.next(),
                    fields.next(),
                    fields.next(),
                    fields.next(),
                    fields.next(),
                ) else {
                    return Err(conflict.into());
                };
                if !valid_hash(expected)
                    || [seed, pad]
                        .into_iter()
                        .any(|value| value != "-" && !valid_hash(value))
                {
                    return Err(conflict.into());
                }
                pending = Some((offset, offset + line.len(), seed, pad, expected));
            } else if line.starts_with(end.as_bytes()) {
                let (start, body, seed, pad, expected) = pending.take().ok_or(conflict)?;
                if line.strip_suffix(b"\n") != Some(end.as_bytes())
                    || checksum(seed, pad, &bytes[body..offset]) != expected
                {
                    return Err(conflict.into());
                }
                block = Some(Block {
                    start,
                    end: offset + line.len(),
                    seed: (seed != "-").then_some(seed),
                    pad_from: (pad != "-").then_some(pad),
                });
            }
            offset += line.len();
        }
        if pending.is_some() {
            return Err(conflict.into());
        }
        Ok(block)
    }

    pub fn append(&self, bytes: &mut Vec<u8>, body: &[u8], seed: Option<&str>, pad: Option<&str>) {
        let seed = seed.unwrap_or("-");
        let pad = pad.unwrap_or("-");
        let digest = checksum(seed, pad, body);
        writeln!(
            bytes,
            "# BEGIN ArcForge {} v1 {seed} {pad} {digest}",
            self.label
        )
        .expect("write to byte vector");
        bytes.extend_from_slice(body);
        writeln!(bytes, "# END ArcForge {}", self.label).expect("write to byte vector");
    }
}

pub(super) fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn checksum(seed: &str, pad: &str, body: &[u8]) -> String {
    let mut digest = Sha256::new();
    digest.update(format!("v1 {seed} {pad}\n"));
    digest.update(body);
    format!("{:x}", digest.finalize())
}
