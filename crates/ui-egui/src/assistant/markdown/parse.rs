// SPDX-License-Identifier: GPL-3.0-or-later
//! Model output parsed into the blocks the bubble draws. HTML stays text, images
//! become their alt text, only web and mail links are kept, and the size, the
//! nesting, the block count and tables are capped so hostile text cannot make
//! the parse or the drawing run away.

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

/// Longest text formatted, in bytes; anything past it is left out (Copy still has it).
const MAX_SOURCE_BYTES: usize = 64 * 1024;
/// Most blocks kept from one answer.
const MAX_BLOCKS: usize = 1500;
/// Most lists, list items and quotes open at once; deeper ones flatten into their parent.
const MAX_NESTING: usize = 12;
const MAX_TABLE_COLUMNS: usize = 12;
const MAX_TABLE_ROWS: usize = 200;

/// A run of text with one look.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    /// Only `http`, `https` and `mailto` addresses are kept.
    pub link: Option<String>,
}

/// One block of an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Block {
    Heading {
        level: u8,
        spans: Vec<Span>,
    },
    Paragraph(Vec<Span>),
    /// `start` is the first number of an ordered list.
    List {
        start: Option<u64>,
        items: Vec<Vec<Block>>,
    },
    Quote(Vec<Block>),
    Code {
        lang: String,
        code: String,
    },
    Rule,
    Table {
        header: Vec<Vec<Span>>,
        rows: Vec<Vec<Vec<Span>>>,
    },
}

/// A parsed answer. `cut_short` is set when a cap left part of it out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Document {
    pub blocks: Vec<Block>,
    pub cut_short: bool,
}

fn safe_link(url: &str) -> Option<String> {
    let lower = url.trim().to_ascii_lowercase();
    ["https://", "http://", "mailto:"]
        .iter()
        .any(|p| lower.starts_with(p))
        .then(|| url.trim().to_owned())
}

enum Kind {
    Root,
    Quote,
    List(Option<u64>),
    Item,
}

struct Container {
    kind: Kind,
    blocks: Vec<Block>,
    items: Vec<Vec<Block>>,
}

impl Container {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            blocks: Vec::new(),
            items: Vec::new(),
        }
    }

    /// The block this container becomes inside its parent.
    fn into_parent(self, parent: &mut Self) {
        match self.kind {
            Kind::Root => parent.blocks.extend(self.blocks),
            Kind::Quote => parent.blocks.push(Block::Quote(self.blocks)),
            Kind::List(start) => parent.blocks.push(Block::List {
                start,
                items: self.items,
            }),
            Kind::Item => parent.items.push(self.blocks),
        }
    }
}

#[derive(Default)]
struct TableBuild {
    header: Vec<Vec<Span>>,
    rows: Vec<Vec<Vec<Span>>>,
    row: Vec<Vec<Span>>,
}

/// Turns parser events into [`Block`]s.
struct Builder {
    stack: Vec<Container>,
    /// For each open list, item or quote: whether it got its own container.
    opened: Vec<bool>,
    inline: Vec<Span>,
    bold: u32,
    italic: u32,
    strike: u32,
    link: Option<String>,
    heading: Option<u8>,
    code: Option<(String, String)>,
    table: Option<TableBuild>,
    blocks: usize,
    full: bool,
}

impl Builder {
    fn new() -> Self {
        Self {
            stack: vec![Container::new(Kind::Root)],
            opened: Vec::new(),
            inline: Vec::new(),
            bold: 0,
            italic: 0,
            strike: 0,
            link: None,
            heading: None,
            code: None,
            table: None,
            blocks: 0,
            full: false,
        }
    }

    fn depth(&self) -> usize {
        self.stack.len().saturating_sub(1)
    }

    fn push_block(&mut self, block: Block) {
        if self.blocks >= MAX_BLOCKS {
            self.full = true;
            return;
        }
        self.blocks += 1;
        if let Some(top) = self.stack.last_mut() {
            top.blocks.push(block);
        }
    }

    fn text(&mut self, text: &str, code: bool) {
        if text.is_empty() {
            return;
        }
        let span = Span {
            text: text.to_owned(),
            bold: self.bold > 0 || self.heading.is_some(),
            italic: self.italic > 0,
            strike: self.strike > 0,
            code,
            link: self.link.clone(),
        };
        match self.inline.last_mut() {
            Some(last)
                if (last.bold, last.italic, last.strike, last.code, &last.link)
                    == (span.bold, span.italic, span.strike, span.code, &span.link) =>
            {
                last.text.push_str(text);
            }
            _ => self.inline.push(span),
        }
    }

    fn flush(&mut self) {
        if self.inline.iter().any(|s| !s.text.trim().is_empty()) {
            let mut spans = std::mem::take(&mut self.inline);
            if let Some(last) = spans.last_mut() {
                let kept = last.text.trim_end_matches('\n').len();
                last.text.truncate(kept);
            }
            self.push_block(Block::Paragraph(spans));
        }
        self.inline.clear();
    }

    fn open(&mut self, kind: Kind) {
        self.flush();
        let fits = match kind {
            Kind::Item => matches!(self.stack.last().map(|c| &c.kind), Some(Kind::List(_))),
            _ => self.depth() < MAX_NESTING,
        };
        if fits {
            self.stack.push(Container::new(kind));
        } else if matches!(kind, Kind::Item) {
            self.text("- ", false);
        }
        self.opened.push(fits);
    }

    fn close(&mut self) {
        self.flush();
        if self.opened.pop() == Some(true)
            && self.stack.len() > 1
            && let Some(done) = self.stack.pop()
            && let Some(parent) = self.stack.last_mut()
        {
            done.into_parent(parent);
        }
    }

    fn event(&mut self, event: Event<'_>) {
        if let Some((_, code)) = self.code.as_mut() {
            match event {
                Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => code.push_str(&t),
                Event::End(TagEnd::CodeBlock) => {
                    if let Some((lang, code)) = self.code.take() {
                        let code = code.trim_end_matches('\n').to_owned();
                        self.push_block(Block::Code { lang, code });
                    }
                }
                _ => {}
            }
            return;
        }
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) => self.text(&t, false),
            Event::Code(t) => self.text(&t, true),
            // Raw HTML is never rendered: show the tags as typed.
            Event::Html(t) | Event::InlineHtml(t) => self.text(&t, false),
            Event::InlineMath(t) | Event::DisplayMath(t) => self.text(&t, true),
            Event::FootnoteReference(t) => self.text(&format!("[{t}]"), false),
            Event::SoftBreak => self.text(" ", false),
            Event::HardBreak => self.text("\n", false),
            Event::Rule => {
                self.flush();
                self.push_block(Block::Rule);
            }
            Event::TaskListMarker(done) => self.text(if done { "[x] " } else { "[ ] " }, false),
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph | Tag::HtmlBlock => self.flush(),
            Tag::Heading { level, .. } => {
                self.flush();
                self.heading = Some(level as u8);
            }
            Tag::BlockQuote(_) => self.open(Kind::Quote),
            Tag::List(start) => self.open(Kind::List(start)),
            Tag::Item => self.open(Kind::Item),
            Tag::CodeBlock(kind) => {
                self.flush();
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split_whitespace()
                        .next()
                        .unwrap_or_default()
                        .chars()
                        .take(24)
                        .collect(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((lang, String::new()));
            }
            Tag::Table(_) => {
                self.flush();
                self.table = Some(TableBuild::default());
            }
            Tag::TableHead | Tag::TableRow | Tag::TableCell => self.inline.clear(),
            Tag::Emphasis => self.italic = self.italic.saturating_add(1),
            Tag::Strong => self.bold = self.bold.saturating_add(1),
            Tag::Strikethrough => self.strike = self.strike.saturating_add(1),
            Tag::Link { dest_url, .. } => self.link = safe_link(&dest_url),
            // Never load an image: show its alt text, linked to its address.
            Tag::Image { dest_url, .. } => {
                self.link = safe_link(&dest_url);
                self.text("[image: ", false);
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::HtmlBlock => self.flush(),
            TagEnd::Heading(_) => {
                let spans = std::mem::take(&mut self.inline);
                if let Some(level) = self.heading.take() {
                    self.push_block(Block::Heading { level, spans });
                }
            }
            TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item => self.close(),
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.inline);
                if let Some(t) = self.table.as_mut()
                    && t.row.len() < MAX_TABLE_COLUMNS
                {
                    t.row.push(cell);
                }
            }
            TagEnd::TableHead => {
                if let Some(t) = self.table.as_mut() {
                    t.header = std::mem::take(&mut t.row);
                }
            }
            TagEnd::TableRow => {
                if let Some(t) = self.table.as_mut() {
                    let row = std::mem::take(&mut t.row);
                    if t.rows.len() < MAX_TABLE_ROWS {
                        t.rows.push(row);
                    }
                }
            }
            TagEnd::Table => {
                if let Some(t) = self.table.take() {
                    self.push_block(Block::Table {
                        header: t.header,
                        rows: t.rows,
                    });
                }
            }
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => self.link = None,
            TagEnd::Image => {
                self.text("]", false);
                self.link = None;
            }
            _ => {}
        }
    }

    fn finish(mut self) -> Vec<Block> {
        if let Some((lang, code)) = self.code.take() {
            self.push_block(Block::Code { lang, code });
        }
        self.flush();
        while self.stack.len() > 1 {
            if let Some(done) = self.stack.pop()
                && let Some(parent) = self.stack.last_mut()
            {
                done.into_parent(parent);
            }
        }
        self.stack.pop().map(|root| root.blocks).unwrap_or_default()
    }
}

/// Parse model output into blocks, within the caps above.
pub(crate) fn parse(text: &str) -> Document {
    let mut end = text.len().min(MAX_SOURCE_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let source = text.get(..end).unwrap_or_default();
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    let mut builder = Builder::new();
    for event in Parser::new_ext(source, options) {
        builder.event(event);
        if builder.full {
            break;
        }
    }
    let cut_short = builder.full || end < text.len();
    Document {
        blocks: builder.finish(),
        cut_short,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(spans: &[Span]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    fn kind(block: &Block) -> &'static str {
        match block {
            Block::Heading { .. } => "heading",
            Block::Paragraph(_) => "paragraph",
            Block::List { .. } => "list",
            Block::Quote(_) => "quote",
            Block::Code { .. } => "code",
            Block::Rule => "rule",
            Block::Table { .. } => "table",
        }
    }

    fn paragraph_spans(doc: &Document) -> Vec<Span> {
        doc.blocks
            .iter()
            .flat_map(|b| match b {
                Block::Paragraph(s) => s.clone(),
                _ => Vec::new(),
            })
            .collect()
    }

    #[test]
    fn main_block_types_parse_into_the_render_model() {
        let doc = parse(
            "### Title\n\nSome **bold**, *it* and `code` [site](https://example.org).\n\n\
             * one\n  1. inner\n* two\n\n> quoted\n\n---\n\n```rust\nfn main() {}\n```\n\n\
             | A | B |\n|---|---|\n| 1 | 2 |\n",
        );
        assert!(!doc.cut_short);
        let kinds: Vec<_> = doc.blocks.iter().map(kind).collect();
        assert_eq!(
            kinds,
            [
                "heading",
                "paragraph",
                "list",
                "quote",
                "rule",
                "code",
                "table"
            ]
        );
        assert!(
            matches!(&doc.blocks[0], Block::Heading { level: 3, spans } if plain(spans) == "Title")
        );
        let para = paragraph_spans(&doc);
        assert!(para.iter().any(|s| s.bold && s.text == "bold"));
        assert!(para.iter().any(|s| s.italic && s.text == "it"));
        assert!(para.iter().any(|s| s.code && s.text == "code"));
        assert!(
            para.iter()
                .any(|s| s.link.as_deref() == Some("https://example.org"))
        );
        assert!(matches!(&doc.blocks[2], Block::List { start: None, items }
            if items.len() == 2
                && matches!(items[0].last(), Some(Block::List { start: Some(1), .. }))));
        assert!(matches!(&doc.blocks[3], Block::Quote(q) if q.len() == 1));
        assert!(matches!(&doc.blocks[5], Block::Code { lang, code }
            if lang == "rust" && code == "fn main() {}"));
        assert!(matches!(&doc.blocks[6], Block::Table { header, rows }
            if header.len() == 2 && rows.len() == 1));
    }

    #[test]
    fn html_and_images_stay_text_and_unsafe_links_do_not_open() {
        let doc = parse(
            "<script>alert(1)</script>\n\nHi <b>there</b> ![logo](https://x.test/a.png) \
             [run](javascript:alert(1))",
        );
        let spans = paragraph_spans(&doc);
        let text = plain(&spans);
        assert!(text.contains("<script>alert(1)</script>"));
        assert!(text.contains("<b>there</b>"));
        assert!(text.contains("[image: logo]"));
        let links: Vec<_> = spans.iter().filter_map(|s| s.link.as_deref()).collect();
        assert_eq!(links, ["https://x.test/a.png"]);
    }

    #[test]
    fn partial_and_hostile_input_is_capped_without_panicking() {
        let open_fence = parse("Here:\n```python\nprint(1)\n");
        assert!(
            matches!(open_fence.blocks.last(), Some(Block::Code { code, .. }) if code == "print(1)")
        );

        let deep = parse(&format!("{}x", "> ".repeat(5000)));
        assert!(!deep.blocks.is_empty());
        let nested: String = (0..200)
            .map(|i| format!("{}- x\n", "  ".repeat(i)))
            .collect();
        assert!(!parse(&nested).blocks.is_empty());

        let huge = parse(&"---\n".repeat(40_000));
        assert!(huge.cut_short);
        assert!(huge.blocks.len() <= MAX_BLOCKS);
    }
}
