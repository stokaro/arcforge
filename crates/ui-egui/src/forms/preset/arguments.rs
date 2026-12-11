//! A program's arguments as one line of text.
//!
//! Spaces separate them. An argument with a space, or an empty one, is in
//! quotation marks, and a quotation mark inside those is written twice. A
//! backslash is an ordinary character, so a Windows path needs nothing
//! special. No shell reads this line: the program gets each argument as it
//! is.

use arcforge_core::archive::post_action::ProgramArgument;

pub(super) fn text(arguments: &[ProgramArgument]) -> String {
    arguments
        .iter()
        .map(|argument| {
            let argument = argument.text();
            if argument.is_empty() || argument.contains([' ', '\t', '\n', '\r', '"']) {
                format!("\"{}\"", argument.replace('"', "\"\""))
            } else {
                argument
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn parse(text: &str) -> Result<Vec<ProgramArgument>, String> {
    let mut arguments = Vec::new();
    let mut current: Option<String> = None;
    let mut quoted = false;
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '"' if quoted && characters.peek() == Some(&'"') => {
                characters.next();
                current.get_or_insert_default().push('"');
            }
            '"' => {
                quoted = !quoted;
                current.get_or_insert_default();
            }
            space if space.is_whitespace() && !quoted => arguments.extend(current.take()),
            other => current.get_or_insert_default().push(other),
        }
    }
    if quoted {
        return Err("A quotation mark is missing at the end of an argument.".into());
    }
    arguments.extend(current);
    arguments
        .iter()
        .map(|argument| {
            ProgramArgument::parse(argument).map_err(|error| {
                let reason = error.to_string();
                format!("{}.", reason.trim_end_matches('.'))
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use arcforge_core::archive::post_action::Placeholder;

    fn words(words: &[&str]) -> Vec<ProgramArgument> {
        words
            .iter()
            .map(|word| ProgramArgument::Text((*word).into()))
            .collect()
    }

    #[test]
    fn every_argument_comes_back_from_the_line() {
        for arguments in [
            words(&[]),
            words(&["--scan", "-r"]),
            words(&[
                r"C:\Program Files\Tool\",
                "",
                "\"",
                "say \"hi\"",
                "a\tb",
                "é",
            ]),
            words(&["{archive}", "{{archive}", "{other}", "{"]),
            vec![
                ProgramArgument::Placeholder(Placeholder::Archive),
                ProgramArgument::Text("--to".into()),
                ProgramArgument::Placeholder(Placeholder::Result),
            ],
        ] {
            let line = text(&arguments);
            assert_eq!(parse(&line).as_ref(), Ok(&arguments), "{line}");
        }
    }

    #[test]
    fn the_line_is_read_as_people_write_it() {
        assert_eq!(
            parse("  -i   \"a b\"  --out=\"c d\"\\e ").unwrap(),
            words(&["-i", "a b", "--out=c d\\e"])
        );
        assert_eq!(
            parse("{archive}").unwrap(),
            [ProgramArgument::Placeholder(Placeholder::Archive)]
        );
        assert!(parse("\"a b").unwrap_err().contains("quotation mark"));
        assert!(parse("{archve}").unwrap_err().contains("{archive}"));
    }
}
