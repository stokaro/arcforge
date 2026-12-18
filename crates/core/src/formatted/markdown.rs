//! Markdown to formatted blocks, with the GitHub extensions that most
//! README files use: tables, strikethrough, task lists and footnotes. Raw
//! HTML in the document goes through the same rules as an HTML document.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::html::Html;
use super::{Builder, CANCEL_INTERVAL, check_cancel};
use crate::archive::{ArchiveError, CancellationToken};

pub(super) fn parse(
    text: &str,
    builder: &mut Builder,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES;
    let mut html = Html::default();
    // An HTML block arrives line by line; it is read as one piece so that a
    // comment or an element across lines stays whole.
    let mut html_block: Option<String> = None;
    // The source and alternative text of an image being read.
    let mut image: Option<(String, String)> = None;
    for (index, event) in Parser::new_ext(text, options).enumerate() {
        if index.is_multiple_of(CANCEL_INTERVAL) {
            check_cancel(cancel)?;
        }
        if builder.full() {
            break;
        }
        if let Some((_, alt)) = &mut image {
            match event {
                Event::End(TagEnd::Image) => {
                    if let Some((source, alt)) = image.take() {
                        builder.image(&alt, Some(&source));
                    }
                }
                Event::Text(text) | Event::Code(text) => alt.push_str(&text),
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => builder.paragraph(),
                Tag::Heading { level, .. } => builder.heading(level as u8),
                Tag::BlockQuote(_) => builder.start_quote(),
                Tag::CodeBlock(_) => builder.code_block(),
                Tag::HtmlBlock => {
                    builder.end_block();
                    html_block = Some(String::new());
                }
                Tag::List(start) => builder.start_list(start),
                Tag::Item => builder.start_item(),
                Tag::FootnoteDefinition(label) => {
                    builder.paragraph();
                    builder.text(&format!("[{label}] "));
                }
                Tag::DefinitionList
                | Tag::DefinitionListTitle
                | Tag::DefinitionListDefinition
                | Tag::MetadataBlock(_) => builder.paragraph(),
                Tag::Table(_) => builder.start_table(),
                Tag::TableHead => builder.start_row(true),
                Tag::TableRow => builder.start_row(false),
                Tag::TableCell => builder.start_cell(false),
                Tag::Emphasis => builder.counts.italic += 1,
                Tag::Strong => builder.counts.bold += 1,
                Tag::Strikethrough => builder.counts.strike += 1,
                Tag::Superscript | Tag::Subscript => {}
                Tag::Link { dest_url, .. } => builder.start_link(&dest_url),
                Tag::Image { dest_url, .. } => {
                    image = Some((dest_url.into_string(), String::new()))
                }
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::FootnoteDefinition
                | TagEnd::DefinitionList
                | TagEnd::DefinitionListTitle
                | TagEnd::DefinitionListDefinition
                | TagEnd::MetadataBlock(_) => builder.end_block(),
                TagEnd::CodeBlock => builder.end_block(),
                TagEnd::HtmlBlock => {
                    if let Some(block) = html_block.take() {
                        html.feed(&block, builder, cancel)?;
                    }
                    builder.end_block();
                }
                TagEnd::BlockQuote(_) => builder.end_quote(),
                TagEnd::List(_) => builder.end_list(),
                TagEnd::Item => builder.end_item(),
                TagEnd::Table => builder.end_table(),
                TagEnd::TableHead | TagEnd::TableRow => builder.end_row(),
                TagEnd::TableCell => builder.end_cell(),
                TagEnd::Emphasis => builder.counts.italic = builder.counts.italic.saturating_sub(1),
                TagEnd::Strong => builder.counts.bold = builder.counts.bold.saturating_sub(1),
                TagEnd::Strikethrough => {
                    builder.counts.strike = builder.counts.strike.saturating_sub(1);
                }
                TagEnd::Superscript | TagEnd::Subscript | TagEnd::Image => {}
                TagEnd::Link => builder.end_link(),
            },
            Event::Text(text) => builder.text(&text),
            Event::Code(code) | Event::InlineMath(code) | Event::DisplayMath(code) => {
                builder.counts.code += 1;
                builder.text(&code);
                builder.counts.code -= 1;
            }
            Event::Html(raw) => match &mut html_block {
                Some(block) => block.push_str(&raw),
                None => html.feed(&raw, builder, cancel)?,
            },
            Event::InlineHtml(raw) => html.feed(&raw, builder, cancel)?,
            Event::FootnoteReference(label) => builder.text(&format!("[{label}]")),
            Event::SoftBreak => builder.text(" "),
            Event::HardBreak => builder.line_break(),
            Event::Rule => builder.rule(),
            Event::TaskListMarker(checked) => builder.task(checked),
        }
    }
    html.close(builder);
    Ok(())
}
