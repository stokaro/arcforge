use std::ops::Range;
use std::sync::OnceLock;

use arcforge_core::archive::CancellationToken;
use two_face::re_exports::syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxSet};

const MAX_BYTES: usize = 64 * 1024;
const MAX_LINE_BYTES: usize = 2048;
const MAX_LINES: usize = 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Token {
    Comment,
    Keyword,
    String,
    Constant,
    Name,
}

#[derive(Debug)]
pub(super) struct Span {
    bytes: Range<usize>,
    token: Token,
}

pub(super) fn highlight<'a>(
    name: &str,
    text: &str,
    rows: impl IntoIterator<Item = &'a str>,
    cancel: &CancellationToken,
) -> Vec<Vec<Span>> {
    let name = name.rsplit('/').next().unwrap_or(name).to_ascii_lowercase();
    let first_line = text.lines().next().unwrap_or_default();
    let shebang = first_line.starts_with("#!") && first_line.len() <= MAX_LINE_BYTES;
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    if extension.is_none() && !shebang && !matches!(name.as_str(), "dockerfile" | "makefile") {
        return Vec::new();
    }
    static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();
    let syntaxes = SYNTAXES.get_or_init(two_face::syntax::extra_newlines);
    let Some(syntax) = syntaxes
        .find_syntax_by_extension(extension.unwrap_or(&name))
        .or_else(|| {
            if shebang {
                syntaxes.find_syntax_by_first_line(first_line)
            } else {
                None
            }
        })
    else {
        return Vec::new();
    };
    let mut parser = ParseState::new(syntax);
    let mut scopes = ScopeStack::new();
    let mut spans = Vec::new();
    let mut offset = 0;
    // Syntect compiles regexes lazily. Use the same input limits on the first
    // and later previews, regardless of how much of the grammar is cached.
    for line in text.split_inclusive('\n').take(MAX_LINES) {
        if line.len() > MAX_LINE_BYTES || offset + line.len() > MAX_BYTES || cancel.is_cancelled() {
            break;
        }
        let Ok(changes) = parser.parse_line(line, syntaxes) else {
            break;
        };
        let mut start = 0;
        for (end, operation) in changes {
            if end < start || !line.is_char_boundary(end) {
                return Vec::new();
            }
            push_span(&mut spans, &scopes, offset + start..offset + end);
            if scopes.apply(&operation).is_err() {
                return Vec::new();
            }
            start = end;
        }
        push_span(&mut spans, &scopes, offset + start..offset + line.len());
        offset += line.len();
    }

    // Parsing follows actual newlines. Display rows also break up long lines
    // and omit their newline bytes. Clip spans to those same UTF-8 byte ranges.
    let mut highlighted = Vec::new();
    let mut offset = 0;
    let mut spans = spans.iter().peekable();
    for row in rows {
        if spans.peek().is_none() {
            break;
        }
        let end = offset + row.len();
        let mut row_spans = Vec::new();
        while let Some(span) = spans.peek() {
            if span.bytes.start >= end {
                break;
            }
            let start = span.bytes.start.max(offset);
            let stop = span.bytes.end.min(end);
            if start < stop {
                row_spans.push(Span {
                    bytes: start - offset..stop - offset,
                    token: span.token,
                });
            }
            if span.bytes.end > end {
                break;
            }
            spans.next();
        }
        highlighted.push(row_spans);
        offset = end + usize::from(text.as_bytes().get(end) == Some(&b'\n'));
    }
    highlighted
}

fn push_span(spans: &mut Vec<Span>, scopes: &ScopeStack, bytes: Range<usize>) {
    if bytes.is_empty() {
        return;
    }
    static TOKENS: OnceLock<Vec<(Scope, Token)>> = OnceLock::new();
    let tokens = TOKENS.get_or_init(|| {
        [
            ("comment", Token::Comment),
            ("keyword", Token::Keyword),
            ("storage", Token::Keyword),
            ("string", Token::String),
            ("constant", Token::Constant),
            ("entity.name", Token::Name),
            ("support.type", Token::Name),
            ("markup.heading", Token::Name),
        ]
        .into_iter()
        .map(|(name, token)| (Scope::new(name).expect("valid syntax scope"), token))
        .collect()
    });
    let token = scopes.as_slice().iter().rev().find_map(|scope| {
        tokens
            .iter()
            .find_map(|(prefix, token)| prefix.is_prefix_of(*scope).then_some(*token))
    });
    if let Some(token) = token {
        if let Some(previous) = spans.last_mut()
            && previous.bytes.end == bytes.start
            && previous.token == token
        {
            previous.bytes.end = bytes.end;
        } else {
            spans.push(Span { bytes, token });
        }
    }
}

pub(super) fn layout(ui: &egui::Ui, row: &str, spans: &[Span]) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let plain = egui::TextFormat {
        font_id: egui::TextStyle::Monospace.resolve(ui.style()),
        color: ui.visuals().text_color(),
        ..Default::default()
    };
    let mut start = 0;
    for span in spans {
        if start < span.bytes.start {
            job.append(&row[start..span.bytes.start], 0.0, plain.clone());
        }
        let format = egui::TextFormat {
            color: span.token.color(ui.visuals().dark_mode),
            ..plain.clone()
        };
        job.append(&row[span.bytes.clone()], 0.0, format);
        start = span.bytes.end;
    }
    if start < row.len() {
        job.append(&row[start..], 0.0, plain);
    }
    job
}

impl Token {
    fn color(self, dark: bool) -> egui::Color32 {
        let [red, green, blue] = match (self, dark) {
            (Self::Comment, false) => [93, 101, 113],
            (Self::Keyword, false) => [114, 40, 164],
            (Self::String, false) => [23, 101, 59],
            (Self::Constant, false) => [139, 69, 13],
            (Self::Name, false) => [0, 88, 147],
            (Self::Comment, true) => [163, 173, 186],
            (Self::Keyword, true) => [215, 166, 245],
            (Self::String, true) => [155, 218, 170],
            (Self::Constant, true) => [248, 183, 125],
            (Self::Name, true) => [142, 200, 255],
        };
        egui::Color32::from_rgb(red, green, blue)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colored<'a>(row: &'a str, spans: &[Span], token: Token) -> Vec<&'a str> {
        spans
            .iter()
            .filter(|span| span.token == token)
            .map(|span| &row[span.bytes.clone()])
            .collect()
    }

    #[test]
    fn recognized_syntax_keeps_utf8_and_multiline_context_across_display_rows() {
        let start = format!("/* {}", "é".repeat(195));
        let middle = " more comment";
        let last = "*/ let count = 42;";
        let first = format!("{start}{middle}");
        let text = format!("{first}\n{last}\n");
        let wrapped: String = first.chars().take(200).collect();
        let remainder = first[wrapped.len()..].to_owned();
        let rows = [wrapped, remainder, last.to_owned(), String::new()];
        let spans = highlight(
            "src/MODULE.RS",
            &text,
            rows.iter().map(String::as_str),
            &CancellationToken::new(),
        );
        assert_eq!(colored(&rows[0], &spans[0], Token::Comment), [&rows[0]]);
        assert_eq!(colored(&rows[1], &spans[1], Token::Comment), [&rows[1]]);
        assert!(colored(&rows[2], &spans[2], Token::Keyword).contains(&"let"));
        assert_eq!(colored(&rows[2], &spans[2], Token::Constant), ["42"]);
    }

    #[test]
    fn go_preview_highlights_the_end_of_a_regular_source_file() {
        use std::fmt::Write as _;
        let mut text =
            String::from("package fixture\n\nimport (\n\t\"database/sql\"\n\t\"testing\"\n)\n");
        for index in 0..24 {
            writeln!(
                text,
                "\nfunc test{index}(t *testing.T, db *sql.DB) {{\n\tname := \"tmp.db\"\n\tif name == \"\" {{\n\t\tt.Fatal(\"missing filename\")\n\t}}\n}}"
            )
            .unwrap();
        }
        text.push_str(
            "\n// End of the preview fixture.\nfunc last() string { return \"last literal\" }\n",
        );
        let rows: Vec<_> = text.lines().map(str::to_owned).collect();
        let spans = highlight(
            "fcntl_test.go",
            &text,
            rows.iter().map(String::as_str),
            &CancellationToken::new(),
        );
        let index = rows.len() - 1;
        assert!(
            spans.get(index).is_some_and(|spans| {
                colored(&rows[index], spans, Token::String).contains(&"\"last literal\"")
            }),
            "The last Go literal is plain text. Highlighted {} of {} rows.",
            spans.len(),
            rows.len()
        );
    }

    #[test]
    fn known_extensions_and_shebangs_use_grammars_and_unknown_text_stays_plain() {
        let cancel = CancellationToken::new();
        for (name, text) in [
            ("Cargo.toml", "version = \"0.1.0\""),
            ("index.ts", "const value: number = 42;"),
            ("Dockerfile", "FROM scratch"),
            ("run", "#!/bin/sh\necho \"hello\""),
        ] {
            let rows: Vec<_> = text.lines().map(str::to_owned).collect();
            assert!(
                highlight(name, text, rows.iter().map(String::as_str), &cancel)
                    .iter()
                    .any(|row| !row.is_empty()),
                "{name} should be highlighted"
            );
        }
        let plain = "This is ordinary text.";
        let rows = [plain];
        assert!(highlight("README.txt", plain, rows, &cancel).is_empty());
        assert!(highlight("file.unknown", plain, rows, &cancel).is_empty());
        cancel.cancel();
        assert!(highlight("main.rs", plain, rows, &cancel).is_empty());
    }
}
