use super::*;

fn html(text: &str) -> FormattedDocument {
    parse(FormattedKind::Html, text, &CancellationToken::new()).unwrap()
}

fn markdown(text: &str) -> FormattedDocument {
    parse(FormattedKind::Markdown, text, &CancellationToken::new()).unwrap()
}

fn run(text: &str) -> Run {
    Run {
        text: text.to_owned(),
        style: Style::default(),
        link: None,
    }
}

fn styled(text: &str, style: Style) -> Run {
    Run { style, ..run(text) }
}

fn block(content: Content) -> Block {
    Block {
        quote: 0,
        list: 0,
        content,
    }
}

const BOLD: Style = Style {
    bold: true,
    italic: false,
    code: false,
    strike: false,
    underline: false,
    image: false,
};

#[test]
fn the_kind_comes_from_the_extension_of_the_name() {
    assert_eq!(
        FormattedKind::for_name("docs/Index.HTML"),
        Some(FormattedKind::Html)
    );
    assert_eq!(
        FormattedKind::for_name("page.htm"),
        Some(FormattedKind::Html)
    );
    assert_eq!(
        FormattedKind::for_name("README.md"),
        Some(FormattedKind::Markdown)
    );
    assert_eq!(
        FormattedKind::for_name("notes.markdown"),
        Some(FormattedKind::Markdown)
    );
    assert_eq!(FormattedKind::for_name("site.md\\index"), None);
    assert_eq!(FormattedKind::for_name("folder.html/notes.txt"), None);
    assert_eq!(FormattedKind::for_name("Makefile"), None);
}

#[test]
fn html_keeps_headings_paragraphs_styles_and_lists() {
    let document = html(
        "<!DOCTYPE html><html><head><title>Hidden title</title></head><body>\
         <h1>Read  me</h1><p>Some <b>bold</b> and\n <i>slanted</i> text.</p>\
         <ul><li>one<li>two</ul><ol start=\"3\"><li>three</li><li>four</li></ol>\
         <hr><pre>  kept\n    as written\n</pre></body></html>",
    );
    assert_eq!(document.stopped, None);
    assert_eq!(
        document.blocks,
        [
            block(Content::Heading {
                level: 1,
                runs: vec![run("Read me")],
            }),
            block(Content::Paragraph(vec![
                run("Some "),
                styled("bold", BOLD),
                run(" and "),
                styled(
                    "slanted",
                    Style {
                        italic: true,
                        ..Style::default()
                    }
                ),
                run(" text."),
            ])),
            Block {
                list: 1,
                ..block(Content::Item {
                    marker: Marker::Bullet,
                    runs: vec![run("one")],
                })
            },
            Block {
                list: 1,
                ..block(Content::Item {
                    marker: Marker::Bullet,
                    runs: vec![run("two")],
                })
            },
            Block {
                list: 1,
                ..block(Content::Item {
                    marker: Marker::Number(3),
                    runs: vec![run("three")],
                })
            },
            Block {
                list: 1,
                ..block(Content::Item {
                    marker: Marker::Number(4),
                    runs: vec![run("four")],
                })
            },
            block(Content::Rule),
            block(Content::Code("  kept\n    as written".to_owned())),
        ]
    );
}

#[test]
fn scripts_styles_and_event_handlers_leave_nothing_behind() {
    let document = html(
        "<p onclick=\"steal()\" onmouseover='alert(1)'>Visible</p>\
         <script>document.write('<p>injected</p>')</script>\
         <style>p { color: red } </style>\
         <noscript><p>no script</p></noscript>\
         <svg><text>vector</text><script>alert(2)</script></svg>\
         <template><p>template</p></template>\
         <iframe src=\"https://example.com/frame\">frame</iframe>\
         <object data=\"movie.swf\"><p>fallback</p></object>\
         <form action=\"https://example.com\"><select><option>choice</option></select>\
         <textarea>typed</textarea><button>Send</button></form>\
         <p>After</p>",
    );
    let text = document.plain_text();
    assert_eq!(text, "Visible\nSend\nAfter");
    for hidden in [
        "steal", "alert", "injected", "color", "vector", "template", "frame", "fallback",
    ] {
        assert!(!text.contains(hidden), "{hidden} in {text:?}");
    }
}

#[test]
fn images_and_links_are_shown_as_text_and_never_loaded() {
    let document = html(
        "<p>See <a href=\"https://example.com/docs\" onclick=\"x()\">the docs</a> and \
         <img src=\"https://tracker.example/pixel.gif\" alt=\"Logo\" onerror=\"y()\">\
         <img src=\"file:///etc/passwd\"></p>\
         <link rel=\"stylesheet\" href=\"https://example.com/site.css\">",
    );
    let [
        Block {
            content: Content::Paragraph(runs),
            ..
        },
    ] = document.blocks.as_slice()
    else {
        panic!("{:?}", document.blocks);
    };
    assert_eq!(
        runs.as_slice(),
        [
            run("See "),
            Run {
                link: Some("https://example.com/docs".to_owned()),
                ..run("the docs")
            },
            run(" and "),
            Run {
                text: "[Image: Logo]".to_owned(),
                style: Style {
                    image: true,
                    ..Style::default()
                },
                link: Some("https://tracker.example/pixel.gif".to_owned()),
            },
            Run {
                text: "[Image]".to_owned(),
                style: Style {
                    image: true,
                    ..Style::default()
                },
                link: Some("file:///etc/passwd".to_owned()),
            },
        ]
    );
}

#[test]
fn html_tables_keep_rows_cells_and_the_header() {
    let document = html(
        "<table><caption>Sizes</caption><thead><tr><th>Name</th><th>Size</th></tr></thead>\
         <tbody><tr><td>a.txt</td><td>1 KB</td></tr><tr><td>b<br>c</td><td><table><tr>\
         <td>inner</td><td>cell</td></tr></table></td></tr></tbody></table><p>Below</p>",
    );
    assert_eq!(
        document.blocks,
        [
            block(Content::Paragraph(vec![run("Sizes")])),
            block(Content::Table(vec![
                TableRow {
                    header: true,
                    cells: vec![vec![run("Name")], vec![run("Size")]],
                },
                TableRow {
                    header: false,
                    cells: vec![vec![run("a.txt")], vec![run("1 KB")]],
                },
                TableRow {
                    header: false,
                    cells: vec![vec![run("b\nc")], vec![run("inner cell")]],
                },
            ])),
            block(Content::Paragraph(vec![run("Below")])),
        ]
    );
}

#[test]
fn malformed_html_still_gives_its_text() {
    let document = html(
        "<p>open <b>bold <i>both</p><p>still</b> after</i> end\
         </div></li></ul></blockquote></table></a>&amp; &lt;tag&gt; &#x1F600; &bogus;\
         <h7>not a heading</h7><li>loose item<blockquote>quoted",
    );
    assert_eq!(
        document.plain_text(),
        "open bold both\nstill after end\n& <tag> \u{1F600} &bogus;not a heading\n\u{2022} loose item\nquoted"
    );
    let unclosed = html("<p>before</p><script>while (true) {}");
    assert_eq!(unclosed.plain_text(), "before");
}

#[test]
fn markdown_keeps_its_structure() {
    let document = markdown(
        "# Title\n\nText with **strong**, *emphasis*, `code` and ~~gone~~.\n\
         Same paragraph.  \nAfter a hard break.\n\n\
         > Quoted\n> > Nested\n\n\
         - one\n- two\n  1. inner\n\n\
         - [x] done\n- [ ] open\n\n\
         ```rust\nfn main() {}\n```\n\n---\n\n\
         | A | B |\n|---|---|\n| 1 | 2 |\n",
    );
    let text = document.plain_text();
    assert_eq!(
        text,
        "Title\nText with strong, emphasis, code and gone. Same paragraph.\nAfter a hard break.\n\
         Quoted\nNested\n\u{2022} one\n\u{2022} two\n1. inner\n\u{2611} done\n\u{2610} open\n\
         fn main() {}\n---\nA\tB\n1\t2"
    );
    let quote_depths: Vec<_> = document
        .blocks
        .iter()
        .filter(|block| block.quote > 0)
        .map(|block| block.quote)
        .collect();
    assert_eq!(quote_depths, [1, 2]);
    let inner = document
        .blocks
        .iter()
        .find(|block| {
            matches!(
                block.content,
                Content::Item {
                    marker: Marker::Number(1),
                    ..
                }
            )
        })
        .unwrap();
    assert_eq!(inner.list, 2);
    let Content::Paragraph(runs) = &document.blocks[1].content else {
        panic!("{:?}", document.blocks[1]);
    };
    assert!(
        runs.iter()
            .any(|run| run.text == "strong" && run.style.bold)
    );
    assert!(runs.iter().any(|run| run.text == "code" && run.style.code));
    assert!(
        runs.iter()
            .any(|run| run.text == "gone" && run.style.strike)
    );
}

#[test]
fn html_in_markdown_follows_the_html_rules() {
    let document = markdown(
        "Intro <b>bold</b> <img src=\"https://example.com/a.png\" onerror=\"x()\"> \
         <script>alert(1)</script> and <span onclick=\"y()\">span</span>.\n\n\
         <div>\n<script>\nalert(2)\n</script>\n<!--\nhidden comment\n-->\n<p>Block</p>\n</div>\n\n\
         <style>\nbody { display: none }\n</style>\n\n\
         ![Diagram](https://example.com/diagram.png \"title\")\n\n\
         [link](javascript:alert(3))\n",
    );
    let text = document.plain_text();
    assert_eq!(
        text,
        "Intro bold [Image]  and span.\nBlock\n[Image: Diagram]\nlink"
    );
    for hidden in ["alert", "hidden comment", "display"] {
        assert!(!text.contains(hidden), "{hidden} in {text:?}");
    }
    let link = document
        .blocks
        .iter()
        .flat_map(|block| match &block.content {
            Content::Paragraph(runs) => runs.as_slice(),
            _ => &[],
        })
        .find(|run| run.text == "link")
        .unwrap();
    assert_eq!(link.link.as_deref(), Some("javascript:alert(3)"));
}

#[test]
fn a_long_document_stops_at_the_block_limit() {
    let text = "<p>x</p>".repeat(MAX_BLOCKS + 10);
    let document = html(&text);
    assert_eq!(document.blocks.len(), MAX_BLOCKS);
    assert_eq!(document.stopped, Some(Stop::Blocks));
    let text = "line\n\n".repeat(MAX_BLOCKS + 10);
    let document = markdown(&text);
    assert_eq!(document.blocks.len(), MAX_BLOCKS);
    assert_eq!(document.stopped, Some(Stop::Blocks));
}

#[test]
fn a_huge_paragraph_stops_at_the_text_limit() {
    let text = "word ".repeat(MAX_TEXT_BYTES / 4);
    let document = markdown(&text);
    assert_eq!(document.stopped, Some(Stop::Text));
    let kept: usize = document
        .blocks
        .iter()
        .map(|block| match &block.content {
            Content::Paragraph(runs) => runs.iter().map(|run| run.text.len()).sum(),
            _ => 0,
        })
        .sum();
    assert!(kept <= MAX_TEXT_BYTES);
    let code = format!("<pre>{}</pre>", "x".repeat(MAX_TEXT_BYTES + 1));
    assert_eq!(html(&code).stopped, Some(Stop::Text));
}

#[test]
fn deep_nesting_is_drawn_at_the_depth_limit() {
    let text = format!("{}deep", "> ".repeat(200));
    let document = markdown(&text);
    assert_eq!(document.blocks.len(), 1);
    assert_eq!(document.blocks[0].quote, MAX_DEPTH);
    let text = format!("{}<li>deep", "<ul>".repeat(500));
    let document = html(&text);
    assert_eq!(document.blocks.last().unwrap().list, MAX_DEPTH);
}

#[test]
fn a_canceled_parse_returns_cancelled() {
    let cancel = CancellationToken::new();
    cancel.cancel();
    let text = "<p>x</p>".repeat(4 * CANCEL_INTERVAL);
    assert!(matches!(
        parse(FormattedKind::Html, &text, &cancel),
        Err(ArchiveError::Cancelled)
    ));
    let text = "x\n\n".repeat(4 * CANCEL_INTERVAL);
    assert!(matches!(
        parse(FormattedKind::Markdown, &text, &cancel),
        Err(ArchiveError::Cancelled)
    ));
}
