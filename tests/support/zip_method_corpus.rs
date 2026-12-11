//! Reads `tests/fixtures/zip-method-corpus.hex`: ZIPs other programs wrote
//! with each method and encryption (#77), whose first lines name the
//! programs. The passwords are in the generator,
//! `scripts/generate_zip_method_fixtures.py`.
// Each test module that includes this file uses part of it.
#![allow(dead_code)]

/// One archive of the corpus.
pub fn corpus(name: &str) -> Vec<u8> {
    let text = include_str!("../fixtures/zip-method-corpus.hex");
    let mut lines = text.lines().skip_while(|line| *line != name);
    assert!(lines.next().is_some(), "{name} is in the corpus");
    let digits: String = lines.take_while(|line| !line.ends_with(".zip")).collect();
    digits
        .as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

/// The payload the generator gives a file, from its name.
pub fn payload(name: &str) -> Vec<u8> {
    let mut text = format!("{name}: ArcForge ZIP method fixture\n");
    for number in 0..16 {
        text.push_str(&format!(
            "{} of {number}: the quick brown fox {name}\n",
            number * number % 97
        ));
    }
    text.into_bytes()
}
