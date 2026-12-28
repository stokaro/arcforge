//! Convert a Win32 label into the separate text and access key used by WinUI.

pub(crate) fn split(label: &str) -> (String, Option<char>) {
    let mut text = String::with_capacity(label.len());
    let mut key = None;
    let mut characters = label.chars();
    while let Some(character) = characters.next() {
        if character == '&' {
            if let Some(letter) = characters.next() {
                if letter.is_ascii_alphanumeric() {
                    key.get_or_insert(letter.to_ascii_uppercase());
                }
                text.push(letter);
            }
        } else {
            text.push(character);
        }
    }
    (text, key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winui_keeps_the_windows_dialog_access_keys() {
        assert_eq!(split("&Save"), ("Save".into(), Some('S')));
        assert_eq!(split("Do&n't Save"), ("Don't Save".into(), Some('N')));
        assert_eq!(split("R&&&D"), ("R&D".into(), Some('D')));
        assert_eq!(split("Cancel"), ("Cancel".into(), None));
        assert_eq!(split("A && B"), ("A & B".into(), None));
    }
}
