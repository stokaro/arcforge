# Decision: Rendered previews of HTML and Markdown

Status: decided and implemented, 2026-12-17
([#330](https://github.com/stokaro/arcforge/issues/330)).
Contract: [preview](../zip-browser.md#preview-and-source-consistency).

## What was missing

An HTML or Markdown file inside an archive showed only as source text. The
issue asked for a formatted view beside the text in the inspector and the
preview window on macOS, Windows and Linux, with three limits: no script
runs, nothing outside the document is loaded, and links are not followed by
themselves.

## Options

| Option | For | Against |
| --- | --- | --- |
| A web view (WKWebView, WebView2, WebKitGTK) | Full HTML and CSS | A browser engine per platform, a second process on Windows, policy settings to keep scripts and loads off and to prove they stay off; nothing on Linux without a new system dependency |
| Quick Look on macOS, as for RTF | No new dependency | macOS only, and it renders with WebKit under its own rules |
| Parse the document into blocks and draw them in egui | One code path on every platform; scripts and loads are impossible by construction, since only text and structure survive the parse; bounded and testable | No CSS layout: colors, fonts, floats and positioned elements are dropped |

For the parse:

| Candidate | License | Notes |
| --- | --- | --- |
| html5ever 0.29 | MIT or Apache-2.0 | A full tree builder; brings markup5ever, string_cache, phf, tendril and more |
| html5gum 0.9.2 (2026-11-18) | MIT | A WHATWG tokenizer that passes the html5lib tokenizer tests, no dependencies, no unsafe code; with naive state switching it reads `script`, `style`, `title`, `textarea` and similar content as one string |
| tl, quick-xml | MIT | Not WHATWG tokenizers; raw text elements and tag soup need workarounds |
| pulldown-cmark 0.13.6 (2026-10-30) | MIT | CommonMark with the GitHub tables, strikethrough, task lists and footnotes; with default features off it needs bitflags, memchr and unicase |
| comrak, markdown-rs | BSD-2-Clause, MIT | Build a syntax tree first; more than a pull parser needs here |

## Decision

- ArcForge parses the preview into blocks: headings, paragraphs, list items,
  quotes, preformatted text, rules and tables, with runs of bold, italic,
  code, struck and underlined text and links (`arcforge_core::formatted`).
  The UI draws the blocks with the system font; links and image placeholders
  show their target on hover and are never opened or loaded.
- html5gum tokenizes HTML. The content of `script`, `style`, `template`,
  `title`, `iframe`, `noscript`, `object`, `svg`, `math`, form fields,
  `canvas`, `video` and `audio` is dropped. Attributes other than `href`,
  `src`, `alt` and `start` are never read, so event handlers have nowhere to
  go.
- pulldown-cmark parses Markdown, with tables, strikethrough, task lists and
  footnotes. Raw HTML in a Markdown file goes through the same HTML rules; an
  HTML block is read whole, so a comment or a `script` across lines stays
  hidden. Wiki links, the subject of both RustSec advisories against
  pulldown-cmark (RUSTSEC-2026-0414 and RUSTSEC-2026-0433, fixed in 0.13.5
  and 0.13.6), are not enabled.
- The parse runs with the rest of the preview on the worker, from the same
  verified bytes as the Text view, and checks cancellation every 1,024 parser
  events. It stops at 20,000 blocks or 2 MiB of text and says so; the Text
  view still shows the whole preview. Quotes and lists deeper than 16 levels
  are drawn at 16. The view lays out only the blocks on screen.
- Only UTF-8 previews have a Rendered view, as for Text. A byte order mark is
  skipped. A document in another encoding shows in Hex.

## Dependencies

The two crates add three packages to `Cargo.lock`: html5gum 0.9.2,
pulldown-cmark 0.13.6 and unicase 2.10.0 (MIT or Apache-2.0); bitflags and
memchr were already there. pulldown-cmark forbids unsafe code unless its
`simd` feature is on, and it is off; its build script does nothing without
the `gen-tests` feature. html5gum and unicase have no unsafe code. No target
gains a native prerequisite. RustSec had no advisory for html5gum or unicase on 2026-12-17.
Both crates are pinned in the workspace manifest like the other parsers.

## What the Rendered view does not do

It does not apply CSS, so colors, web fonts, columns and positioned elements
do not appear. It does not show images, even ones in the same archive, and
it does not follow links. HTML in other encodings than UTF-8 and HTML that
needs a script to build its content show little or nothing; Text and Hex
show the source.
