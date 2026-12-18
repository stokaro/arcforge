//! HTML to formatted blocks. The tokenizer follows the WHATWG rules, with
//! the raw text states of `script`, `style` and similar elements, so their
//! content is one string that is dropped. Elements are read from tags alone;
//! there is no tree, and a missing or misplaced end tag only ends a style or
//! a block early or late.

use html5gum::{DefaultEmitter, Token, Tokenizer};

use super::{Builder, CANCEL_INTERVAL, check_cancel};
use crate::archive::{ArchiveError, CancellationToken};

/// Elements whose content is not shown: code, styles, metadata, embedded
/// objects, form fields and media that the preview never loads. `head` is not
/// one of them: its end tag may be left out, and what it holds is hidden or
/// empty anyway.
const HIDDEN: &[&[u8]] = &[
    b"script",
    b"style",
    b"template",
    b"title",
    b"iframe",
    b"frameset",
    b"noscript",
    b"noembed",
    b"noframes",
    b"object",
    b"applet",
    b"svg",
    b"math",
    b"select",
    b"textarea",
    b"datalist",
    b"canvas",
    b"video",
    b"audio",
    b"map",
];

/// Elements that end the current block and start a new one.
const BLOCKS: &[&[u8]] = &[
    b"p",
    b"div",
    b"section",
    b"article",
    b"header",
    b"footer",
    b"main",
    b"nav",
    b"aside",
    b"address",
    b"figure",
    b"figcaption",
    b"details",
    b"summary",
    b"center",
    b"dl",
    b"dt",
    b"dd",
    b"form",
    b"fieldset",
    b"legend",
    b"body",
    b"html",
    b"hgroup",
    b"search",
    b"dialog",
];

/// HTML read from one or more pieces. Markdown hands over its raw HTML
/// piece by piece, so the hidden elements still open carry over.
#[derive(Debug, Default)]
pub(super) struct Html {
    /// Open hidden elements: the name and how many of the same name are
    /// nested in it.
    hidden: Vec<(Vec<u8>, u32)>,
    /// Open `pre` elements, whose white space is kept.
    preformatted: u32,
    /// Open links, so that an end tag of `a` without a target ends nothing.
    links: Vec<bool>,
    events: usize,
}

pub(super) fn parse(
    text: &str,
    builder: &mut Builder,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    let mut html = Html::default();
    html.feed(text, builder, cancel)?;
    html.close(builder);
    Ok(())
}

impl Html {
    pub(super) fn feed(
        &mut self,
        text: &str,
        builder: &mut Builder,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        let mut emitter = DefaultEmitter::default();
        emitter.naively_switch_states(true);
        for token in Tokenizer::new_with_emitter(text, emitter) {
            self.events += 1;
            if self.events.is_multiple_of(CANCEL_INTERVAL) {
                check_cancel(cancel)?;
            }
            if builder.full() {
                break;
            }
            let Ok(token) = token;
            match token {
                Token::StartTag(tag) => {
                    let alt = tag.attributes.get(b"alt".as_slice());
                    let target = tag
                        .attributes
                        .get(b"href".as_slice())
                        .or_else(|| tag.attributes.get(b"src".as_slice()));
                    let start = tag.attributes.get(b"start".as_slice());
                    let attribute =
                        |value: Option<&html5gum::Spanned<html5gum::HtmlString, ()>>| {
                            value.map(|value| String::from_utf8_lossy(&value.value).into_owned())
                        };
                    self.start(
                        &tag.name,
                        tag.self_closing,
                        Attributes {
                            alt: attribute(alt),
                            target: attribute(target),
                            start: attribute(start),
                        },
                        builder,
                    );
                }
                Token::EndTag(tag) => self.end(&tag.name, builder),
                Token::String(text) => {
                    if self.hidden.is_empty() {
                        let text = String::from_utf8_lossy(&text.value);
                        if self.preformatted > 0 {
                            builder.text(&text);
                        } else {
                            builder.collapsed_text(&text);
                        }
                    }
                }
                Token::Comment(_)
                | Token::Doctype(_)
                | Token::ProcessingInstruction(_)
                | Token::Error(_) => {}
            }
        }
        builder.suppressed = u32::try_from(self.hidden.len()).unwrap_or(u32::MAX);
        Ok(())
    }

    /// The end of the document: hidden elements left open hide nothing more.
    pub(super) fn close(&mut self, builder: &mut Builder) {
        self.hidden.clear();
        builder.suppressed = 0;
    }

    fn start(
        &mut self,
        name: &[u8],
        self_closing: bool,
        attributes: Attributes,
        builder: &mut Builder,
    ) {
        if let Some((open, nested)) = self.hidden.last_mut() {
            if open.as_slice() == name && !self_closing {
                *nested += 1;
            }
            return;
        }
        if HIDDEN.contains(&name) {
            if !self_closing {
                self.hidden.push((name.to_vec(), 0));
                builder.suppressed = u32::try_from(self.hidden.len()).unwrap_or(u32::MAX);
            }
            return;
        }
        match name {
            b"h1" | b"h2" | b"h3" | b"h4" | b"h5" | b"h6" => builder.heading(name[1] - b'0'),
            b"ul" | b"menu" | b"dir" => builder.start_list(None),
            b"ol" => {
                let start = attributes
                    .start
                    .and_then(|start| start.trim().parse::<u64>().ok())
                    .unwrap_or(1);
                builder.start_list(Some(start));
            }
            b"li" => builder.start_item(),
            b"blockquote" => builder.start_quote(),
            b"pre" | b"listing" | b"xmp" | b"plaintext" => {
                builder.code_block();
                self.preformatted = self.preformatted.saturating_add(1);
            }
            b"hr" => builder.rule(),
            b"br" => builder.line_break(),
            b"table" => builder.start_table(),
            b"tr" => builder.start_row(false),
            b"td" => builder.start_cell(false),
            b"th" => builder.start_cell(true),
            b"img" => builder.image(
                attributes.alt.as_deref().unwrap_or(""),
                attributes.target.as_deref(),
            ),
            b"a" => {
                let target = attributes.target.filter(|target| !target.trim().is_empty());
                if let Some(target) = &target {
                    builder.start_link(target);
                }
                self.links.push(target.is_some());
            }
            b"b" | b"strong" => builder.counts.bold += 1,
            b"i" | b"em" | b"cite" | b"var" | b"dfn" => builder.counts.italic += 1,
            b"code" | b"kbd" | b"samp" | b"tt" => builder.counts.code += 1,
            b"s" | b"strike" | b"del" => builder.counts.strike += 1,
            b"u" | b"ins" => builder.counts.underline += 1,
            name if BLOCKS.contains(&name) => builder.paragraph(),
            _ => {}
        }
    }

    fn end(&mut self, name: &[u8], builder: &mut Builder) {
        if let Some((open, nested)) = self.hidden.last_mut() {
            if open.as_slice() == name {
                if *nested == 0 {
                    self.hidden.pop();
                    builder.suppressed = u32::try_from(self.hidden.len()).unwrap_or(u32::MAX);
                } else {
                    *nested -= 1;
                }
            }
            return;
        }
        let less = |count: &mut u32| *count = count.saturating_sub(1);
        match name {
            b"h1" | b"h2" | b"h3" | b"h4" | b"h5" | b"h6" => builder.end_block(),
            b"ul" | b"menu" | b"dir" | b"ol" => builder.end_list(),
            b"li" => builder.end_item(),
            b"blockquote" => builder.end_quote(),
            b"pre" | b"listing" | b"xmp" | b"plaintext" => {
                if self.preformatted > 0 {
                    self.preformatted -= 1;
                    builder.end_block();
                }
            }
            b"table" => builder.end_table(),
            b"tr" => builder.end_row(),
            b"td" | b"th" => builder.end_cell(),
            b"a" => {
                if self.links.pop() == Some(true) {
                    builder.end_link();
                }
            }
            b"b" | b"strong" => less(&mut builder.counts.bold),
            b"i" | b"em" | b"cite" | b"var" | b"dfn" => less(&mut builder.counts.italic),
            b"code" | b"kbd" | b"samp" | b"tt" => less(&mut builder.counts.code),
            b"s" | b"strike" | b"del" => less(&mut builder.counts.strike),
            b"u" | b"ins" => less(&mut builder.counts.underline),
            name if BLOCKS.contains(&name) => builder.end_block(),
            _ => {}
        }
    }
}

struct Attributes {
    alt: Option<String>,
    /// `href` of a link, `src` of an image: shown, never opened or loaded.
    target: Option<String>,
    start: Option<String>,
}
