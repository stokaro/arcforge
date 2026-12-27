//! Sentences about what an image or a page of a PDF does not show.

use uturis_base::{Gap, NotShown};

/// One text for all of it, or `None` if a person would miss nothing.
pub(super) fn note(not_shown: &[NotShown]) -> Option<String> {
    let sentences: Vec<_> = not_shown.iter().filter_map(sentence).collect();
    (!sentences.is_empty()).then(|| sentences.join(" "))
}

/// The `match` names every kind, so that a new one of the library gets a
/// sentence here.
fn sentence(not_shown: &NotShown) -> Option<String> {
    let count = |count: u32, one: &str, many: &str| match count {
        1 => format!("1 {one}"),
        _ => format!("{count} {many}"),
    };
    Some(match *not_shown {
        // Only something after the last row is wrong.
        NotShown::Rows {
            missing: Some(0), ..
        } => return None,
        NotShown::Rows {
            missing,
            at_least,
            why,
            ..
        } => {
            let why = match why {
                Gap::EndMissing => "The file ends too early",
                Gap::Damaged => "The image is damaged",
            };
            let missing_rows = |rows| count(rows, "row is missing", "rows are missing");
            let rows = match (missing, at_least) {
                (Some(rows), _) => missing_rows(rows),
                (None, 0) => "a part of it can be missing or wrong".into(),
                (None, rows) => format!("at least {}", missing_rows(rows)),
            };
            format!("{why}: {rows}.")
        }
        // The window has no more colors either.
        NotShown::Depth { .. } => return None,
        NotShown::Images { count: images } => {
            let images = count(images, "image", "images");
            format!("{images} on this page could not be decoded.")
        }
        NotShown::Characters { count: characters } => {
            let characters = count(characters, "character is", "characters are");
            format!("{characters} left out, because the PDF does not have the font.")
        }
        NotShown::Fonts { count: fonts } => {
            let fonts = count(fonts, "font", "fonts");
            format!("{fonts} in the PDF could not be read, so the text can look different.")
        }
        NotShown::Annotations { count: annotations } => {
            let annotations = count(annotations, "annotation is", "annotations are");
            format!("{annotations} not shown.")
        }
    })
}

#[cfg(test)]
mod tests {
    use uturis_base::Instead;

    use super::*;

    #[test]
    fn a_note_says_what_is_missing_and_how_much() {
        let at_least = |rows, why| NotShown::Rows {
            missing: None,
            at_least: rows,
            why,
            instead: Instead::White,
        };
        let rows = |missing: Option<u32>, why| NotShown::Rows {
            missing,
            at_least: missing.unwrap_or(0),
            why,
            instead: Instead::White,
        };
        for (not_shown, wanted) in [
            (vec![], None),
            (
                vec![NotShown::Depth { bits: 16 }, rows(Some(0), Gap::Damaged)],
                None,
            ),
            (
                vec![rows(Some(1), Gap::EndMissing)],
                Some("The file ends too early: 1 row is missing."),
            ),
            (
                vec![rows(Some(40), Gap::Damaged)],
                Some("The image is damaged: 40 rows are missing."),
            ),
            (
                vec![rows(None, Gap::Damaged)],
                Some("The image is damaged: a part of it can be missing or wrong."),
            ),
            (
                vec![at_least(12, Gap::EndMissing)],
                Some("The file ends too early: at least 12 rows are missing."),
            ),
            (
                vec![
                    NotShown::Images { count: 1 },
                    NotShown::Annotations { count: 2 },
                ],
                Some("1 image on this page could not be decoded. 2 annotations are not shown."),
            ),
        ] {
            assert_eq!(note(&not_shown).as_deref(), wanted, "{not_shown:?}");
        }
    }
}
