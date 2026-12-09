//! Pure Markdown-to-HTML compiler without GTK dependencies.
//!
//! Emits per-top-level-block HTML with source line numbers (`line`) for scroll sync
//! and extracted headings for the table of contents.

mod autolink;
mod headings;
mod highlight;
mod sanitize;
mod stats;
#[cfg(test)]
mod tests;

use pulldown_cmark::{Event, MetadataBlockKind, Options, Parser, Tag, html};

pub use headings::{extract_headings, slugify};
pub use stats::DocStats;

/// Live preview disables above this character count to save memory and CPU.
pub const PREVIEW_LIMIT_CHARS: usize = 3_000_000;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Heading {
    pub level: u8,
    pub title: String,
    pub id: String,
    /// 1-based source line.
    pub line: usize,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BlockHtml {
    /// 1-based start line in source.
    pub line: usize,
    pub html: String,
}

pub struct Rendered {
    pub blocks: Vec<BlockHtml>,
    pub headings: Vec<Heading>,
}

pub fn render(markdown: &str, dark: bool) -> Rendered {
    let line_index = LineIndex::new(markdown);
    let mut state = RenderState::new(dark);
    let mut current: Vec<Event<'_>> = Vec::new();
    let mut block_start: usize = 0;
    let mut depth: i32 = 0;

    for (event, range) in Parser::new_ext(markdown, options()).into_offset_iter() {
        if current.is_empty() {
            block_start = range.start;
        }
        match &event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
        current.push(event);
        if depth <= 0 {
            state.flush_block(
                std::mem::take(&mut current),
                line_index.line_at(block_start),
            );
            depth = 0;
        }
    }
    state.flush_block(current, line_index.line_at(block_start));
    state.finish(line_index.total_lines())
}

fn options() -> Options {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_FOOTNOTES);
    opts.insert(Options::ENABLE_GFM);
    opts.insert(Options::ENABLE_YAML_STYLE_METADATA_BLOCKS);
    opts.insert(Options::ENABLE_MATH);
    opts.insert(Options::ENABLE_SUPERSCRIPT);
    opts.insert(Options::ENABLE_SUBSCRIPT);
    opts.insert(Options::ENABLE_HEADING_ATTRIBUTES);
    opts.insert(Options::ENABLE_DEFINITION_LIST);
    opts
}

/// Accumulates rendered top-level blocks; footnotes are appended at the end.
struct RenderState {
    dark: bool,
    blocks: Vec<BlockHtml>,
    footnotes: Vec<BlockHtml>,
    headings: Vec<Heading>,
    seen_slugs: headings::SeenSlugs,
}

impl RenderState {
    fn new(dark: bool) -> Self {
        RenderState {
            dark,
            blocks: Vec::new(),
            footnotes: Vec::new(),
            headings: Vec::new(),
            seen_slugs: headings::SeenSlugs::new(),
        }
    }

    fn flush_block(&mut self, mut events: Vec<Event<'_>>, line: usize) {
        if events.is_empty() || is_frontmatter(&events) {
            return;
        }
        if let Some(html) = highlight::render_code_block(&events, self.dark) {
            self.blocks.push(BlockHtml { line, html });
            return;
        }
        if let Some(heading) = headings::assign_heading_id(&mut events, &mut self.seen_slugs, line)
        {
            self.headings.push(heading);
        }
        let is_table = matches!(events.first(), Some(Event::Start(Tag::Table(_))));
        let html = events_to_html(events);
        self.push_html(html.trim_end(), line, is_table);
    }

    /// Routes non-empty block HTML to footnotes or body (tables get a scroll wrapper).
    fn push_html(&mut self, trimmed: &str, line: usize, is_table: bool) {
        if trimmed.is_empty() {
            return;
        }
        if trimmed.starts_with("<div class=\"footnote-definition\"") {
            self.footnotes.push(BlockHtml {
                line,
                html: format!("{trimmed}\n"),
            });
        } else {
            let html = if is_table {
                format!("<div class=\"table-wrap\">{trimmed}</div>\n")
            } else {
                format!("{trimmed}\n")
            };
            self.blocks.push(BlockHtml { line, html });
        }
    }

    fn finish(mut self, end_line: usize) -> Rendered {
        if !self.footnotes.is_empty() {
            self.blocks.push(BlockHtml {
                line: end_line,
                html: "<hr class=\"footnotes-sep\">\n".to_string(),
            });
            self.blocks.append(&mut self.footnotes);
        }
        Rendered {
            blocks: self.blocks,
            headings: self.headings,
        }
    }
}

/// Frontmatter metadata blocks are stripped from the preview.
fn is_frontmatter(events: &[Event<'_>]) -> bool {
    matches!(
        events.first(),
        Some(Event::Start(Tag::MetadataBlock(
            MetadataBlockKind::YamlStyle | MetadataBlockKind::PlusesStyle
        )))
    )
}

/// Autolinks bare URLs, sanitizes every event, then emits HTML.
fn events_to_html(events: Vec<Event<'_>>) -> String {
    let events = if autolink::has_bare_url(&events) {
        autolink::autolink_events(events)
    } else {
        events
    };
    let mut out = String::new();
    html::push_html(&mut out, events.into_iter().map(sanitize::sanitize_event));
    out
}

/// Maps byte offsets to 1-based line numbers.
struct LineIndex {
    newlines: Vec<usize>,
}

impl LineIndex {
    fn new(text: &str) -> Self {
        let newlines = text
            .bytes()
            .enumerate()
            .filter_map(|(idx, byte)| (byte == b'\n').then_some(idx))
            .collect();
        LineIndex { newlines }
    }

    /// 1-based line number for a byte offset.
    fn line_at(&self, byte_offset: usize) -> usize {
        self.newlines.partition_point(|&pos| pos < byte_offset) + 1
    }

    fn total_lines(&self) -> usize {
        self.newlines.len() + 1
    }
}
