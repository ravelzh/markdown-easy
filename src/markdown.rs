//! Reiner Markdown-zu-HTML-Compiler ohne GTK-Abhängigkeit.
//!
//! Liefert pro Top-Level-Block fertiges HTML samt Quellzeile (`line`) für
//! zeilengenauen Scroll-Gleichlauf sowie alle Überschriften für die Gliederung.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, OnceLock};

use pulldown_cmark::{
    CodeBlockKind, CowStr, Event, HeadingLevel, LinkType, MetadataBlockKind, Options, Parser, Tag,
    TagEnd, html,
};

/// Ab dieser Dokumentgröße schaltet die Live-Vorschau ab, um Speicher und CPU zu schonen.
pub const PREVIEW_LIMIT_CHARS: usize = 3_000_000;

/// Eintrag im Inhaltsverzeichnis (Gliederung).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Heading {
    pub level: u8,
    pub title: String,
    pub id: String,
    /// 1-basierte Zeile im Quelltext.
    pub line: usize,
}

/// Ein einzelner Top-Level-Block für inkrementelles DOM-Patching.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BlockHtml {
    /// 1-basierte Startzeile im Quelltext.
    pub line: usize,
    pub html: String,
}

/// Ergebnis eines Render-Durchlaufs.
pub struct Rendered {
    pub blocks: Vec<BlockHtml>,
    pub headings: Vec<Heading>,
}

/// Kennzahlen für die Statusleiste.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DocStats {
    pub lines: usize,
    pub words: usize,
    pub chars: usize,
    pub reading_minutes: usize,
}

impl DocStats {
    pub fn compute(text: &str) -> Self {
        let lines = if text.is_empty() {
            1
        } else {
            text.bytes().filter(|&b| b == b'\n').count() + usize::from(!text.ends_with('\n'))
        };
        let words = text.split_whitespace().count();
        let chars = text.chars().count();
        // Übliches Lesetempo für Sachtexte/Doku: ~220 Wörter pro Minute.
        let reading_minutes = if words == 0 { 0 } else { words.div_ceil(220) };
        DocStats {
            lines,
            words,
            chars,
            reading_minutes,
        }
    }
}

pub fn render(markdown: &str, dark: bool) -> Rendered {
    let line_index = LineIndex::new(markdown);
    let mut blocks = Vec::new();
    let mut footnotes = Vec::new();
    let mut headings = Vec::new();
    let mut seen_slugs: HashMap<String, usize> = HashMap::new();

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
            let line = line_index.line_at(block_start);
            flush_block(
                &mut blocks,
                &mut footnotes,
                &mut headings,
                &mut seen_slugs,
                &mut current,
                line,
                dark,
            );
            depth = 0;
        }
    }
    if !current.is_empty() {
        let line = line_index.line_at(block_start);
        flush_block(
            &mut blocks,
            &mut footnotes,
            &mut headings,
            &mut seen_slugs,
            &mut current,
            line,
            dark,
        );
    }

    if !footnotes.is_empty() {
        let end_line = line_index.total_lines();
        blocks.push(BlockHtml {
            line: end_line,
            html: "<hr class=\"footnotes-sep\">\n".to_string(),
        });
        blocks.append(&mut footnotes);
    }

    Rendered { blocks, headings }
}

/// Schneller Überschriften-Scan ohne HTML-Erzeugung oder Code-Highlighting
/// (für die Gliederung im reinen Quelltext-Modus).
pub fn extract_headings(markdown: &str) -> Vec<Heading> {
    let line_index = LineIndex::new(markdown);
    let mut headings = Vec::new();
    let mut seen_slugs: HashMap<String, usize> = HashMap::new();
    let mut in_heading: Option<(u8, Option<String>, usize, String)> = None;

    for (event, range) in Parser::new_ext(markdown, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, id, .. }) => {
                in_heading = Some((
                    heading_level_num(level),
                    id.map(|s| s.to_string()),
                    line_index.line_at(range.start),
                    String::new(),
                ));
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some((level, custom_id, line, raw_title)) = in_heading.take() {
                    let title = raw_title.trim().to_string();
                    if !title.is_empty() {
                        let base = custom_id.unwrap_or_else(|| slugify(&title));
                        let id = unique_slug(&mut seen_slugs, &base);
                        headings.push(Heading {
                            level,
                            title,
                            id,
                            line,
                        });
                    }
                }
            }
            Event::Text(part) | Event::Code(part) | Event::InlineMath(part) => {
                if let Some((_, _, _, title)) = &mut in_heading {
                    title.push_str(&part);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some((_, _, _, title)) = &mut in_heading {
                    title.push(' ');
                }
            }
            _ => {}
        }
    }
    headings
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

fn flush_block(
    blocks: &mut Vec<BlockHtml>,
    footnotes: &mut Vec<BlockHtml>,
    headings: &mut Vec<Heading>,
    seen_slugs: &mut HashMap<String, usize>,
    events: &mut Vec<Event<'_>>,
    line: usize,
    dark: bool,
) {
    if events.is_empty() {
        return;
    }

    // YAML-Frontmatter ausblenden.
    if matches!(
        events.first(),
        Some(Event::Start(Tag::MetadataBlock(
            MetadataBlockKind::YamlStyle | MetadataBlockKind::PlusesStyle
        )))
    ) {
        events.clear();
        return;
    }

    // Codeblöcke erhalten Syntax-Highlighting + Kopieren-Schaltfläche.
    if let Some(code_html) = render_code_block(events, dark) {
        blocks.push(BlockHtml {
            line,
            html: code_html,
        });
        events.clear();
        return;
    }

    // Überschriften mit stabiler Anker-ID versehen und für die Gliederung merken.
    if let Some((level, custom_id, classes, attrs)) = extract_heading_start(events) {
        let title = plain_text_of(events);
        let base_slug = custom_id.unwrap_or_else(|| slugify(&title));
        let unique_id = unique_slug(seen_slugs, &base_slug);
        events[0] = Event::Start(Tag::Heading {
            level,
            id: Some(CowStr::from(unique_id.clone())),
            classes,
            attrs,
        });
        if !title.is_empty() {
            headings.push(Heading {
                level: heading_level_num(level),
                title,
                id: unique_id,
                line,
            });
        }
    }

    let is_table = matches!(events.first(), Some(Event::Start(Tag::Table(_))));
    let has_bare_http = events.iter().any(|ev| {
        matches!(
            ev,
            Event::Text(t) if t.contains("https://") || t.contains("http://")
        )
    });

    let sanitized: Vec<Event<'_>> = if has_bare_http {
        autolink_events(std::mem::take(events))
            .into_iter()
            .map(sanitize_event)
            .collect()
    } else {
        events.drain(..).map(sanitize_event).collect()
    };

    let mut out = String::new();
    html::push_html(&mut out, sanitized.into_iter());
    let trimmed = out.trim_end();
    if trimmed.is_empty() {
        return;
    }

    if trimmed.starts_with("<div class=\"footnote-definition\"") {
        footnotes.push(BlockHtml {
            line,
            html: format!("{trimmed}\n"),
        });
    } else if is_table {
        blocks.push(BlockHtml {
            line,
            html: format!("<div class=\"table-wrap\">{trimmed}</div>\n"),
        });
    } else {
        blocks.push(BlockHtml {
            line,
            html: format!("{trimmed}\n"),
        });
    }
}

type HeadingStart<'a> = (
    HeadingLevel,
    Option<String>,
    Vec<CowStr<'a>>,
    Vec<(CowStr<'a>, Option<CowStr<'a>>)>,
);

fn extract_heading_start<'a>(events: &[Event<'a>]) -> Option<HeadingStart<'a>> {
    match events.first()? {
        Event::Start(Tag::Heading {
            level,
            id,
            classes,
            attrs,
        }) => Some((
            *level,
            id.as_ref().map(|s| s.to_string()),
            classes.clone(),
            attrs.clone(),
        )),
        _ => None,
    }
}

fn plain_text_of(events: &[Event<'_>]) -> String {
    let mut text = String::new();
    for event in events {
        match event {
            Event::Text(part) | Event::Code(part) | Event::InlineMath(part) => text.push_str(part),
            Event::SoftBreak | Event::HardBreak => text.push(' '),
            _ => {}
        }
    }
    text.trim().to_string()
}

fn heading_level_num(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// Erzeugt GitHub-kompatible Anker-Slugs (inkl. Umlaute/Unicode-Alphanumerik).
pub fn slugify(title: &str) -> String {
    let mut slug = String::with_capacity(title.len());
    for ch in title.chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == '-' {
            for lower in ch.to_lowercase() {
                slug.push(lower);
            }
        } else if ch.is_whitespace() {
            slug.push('-');
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "abschnitt".to_string()
    } else {
        trimmed.to_string()
    }
}

fn unique_slug(seen: &mut HashMap<String, usize>, base: &str) -> String {
    let count = seen.entry(base.to_string()).or_insert(0);
    let result = if *count == 0 {
        base.to_string()
    } else {
        format!("{base}-{count}")
    };
    *count += 1;
    result
}

/// Wandelt nackte `http://`- und `https://`-URLs außerhalb bestehender Links/Code-Spans
/// in klickbare GFM-Autolinks um.
fn autolink_events<'a>(events: Vec<Event<'a>>) -> Vec<Event<'a>> {
    let mut out = Vec::with_capacity(events.len());
    let mut in_link_or_image: u32 = 0;

    for event in events {
        match &event {
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => {
                in_link_or_image += 1;
                out.push(event);
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                in_link_or_image = in_link_or_image.saturating_sub(1);
                out.push(event);
            }
            Event::Text(text)
                if in_link_or_image == 0
                    && (text.contains("https://") || text.contains("http://")) =>
            {
                push_autolinked_text(&mut out, text);
            }
            _ => out.push(event),
        }
    }
    out
}

fn push_autolinked_text<'a>(out: &mut Vec<Event<'a>>, text: &CowStr<'a>) {
    let raw = text.as_ref();
    let mut cursor = 0;

    while let Some((start, len)) = next_bare_url(&raw[cursor..]) {
        let abs_start = cursor + start;
        let abs_end = abs_start + len;

        // Nur verlinken, wenn vor dem Schema kein Wortzeichen/Anführungszeichen klebt.
        let valid_boundary = abs_start == 0
            || raw[..abs_start]
                .chars()
                .next_back()
                .is_some_and(|ch| ch.is_whitespace() || matches!(ch, '(' | '[' | '<'));

        if !valid_boundary {
            out.push(Event::Text(CowStr::from(raw[cursor..abs_end].to_string())));
            cursor = abs_end;
            continue;
        }

        if abs_start > cursor {
            out.push(Event::Text(CowStr::from(
                raw[cursor..abs_start].to_string(),
            )));
        }
        let url = raw[abs_start..abs_end].to_string();
        out.push(Event::Start(Tag::Link {
            link_type: LinkType::Autolink,
            dest_url: CowStr::from(url.clone()),
            title: CowStr::from(""),
            id: CowStr::from(""),
        }));
        out.push(Event::Text(CowStr::from(url)));
        out.push(Event::End(TagEnd::Link));
        cursor = abs_end;
    }

    if cursor == 0 {
        out.push(Event::Text(text.clone()));
    } else if cursor < raw.len() {
        out.push(Event::Text(CowStr::from(raw[cursor..].to_string())));
    }
}

fn next_bare_url(s: &str) -> Option<(usize, usize)> {
    let http = s.find("http://");
    let https = s.find("https://");
    let start = match (http, https) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => return None,
    };

    let rest = &s[start..];
    let mut end = rest
        .find(|ch: char| ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\''))
        .unwrap_or(rest.len());

    // Satzzeichen am Ende abschneiden, balancierte Klammern (z. B. Wikipedia) behalten.
    while end > 0 {
        let candidate = &rest[..end];
        let Some(last) = candidate.chars().next_back() else {
            break;
        };
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?') {
            end -= last.len_utf8();
        } else if last == ')' {
            let opens = candidate.bytes().filter(|&b| b == b'(').count();
            let closes = candidate.bytes().filter(|&b| b == b')').count();
            if closes > opens {
                end -= 1;
            } else {
                break;
            }
        } else {
            break;
        }
    }

    let min_len = if rest.starts_with("https://") { 9 } else { 8 };
    if end < min_len {
        return None;
    }
    Some((start, end))
}

// ------------------------------------------------------------- Code-Blöcke

fn render_code_block(events: &[Event<'_>], dark: bool) -> Option<String> {
    let mut iter = events.iter();
    let Some(Event::Start(Tag::CodeBlock(kind))) = iter.next() else {
        return None;
    };
    let language = match kind {
        CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or("").to_string(),
        CodeBlockKind::Indented => String::new(),
    };

    let mut code = String::new();
    for event in iter {
        match event {
            Event::Text(text) => code.push_str(text),
            Event::End(TagEnd::CodeBlock) => {
                let body = if language.is_empty() {
                    escape_html(&code)
                } else {
                    highlight_code_inner(&code, &language, dark)
                };
                return if language.is_empty() {
                    Some(format!(
                        "<div class=\"code-block\"><button class=\"copy-btn floating\" type=\"button\" title=\"Code kopieren\">Kopieren</button><pre><code>{body}</code></pre></div>\n"
                    ))
                } else {
                    let lang_label = escape_html(&language);
                    Some(format!(
                        "<div class=\"code-block\"><div class=\"code-header\"><span class=\"code-lang\">{lang_label}</span><button class=\"copy-btn\" type=\"button\" title=\"Code kopieren\">Kopieren</button></div><pre><code>{body}</code></pre></div>\n"
                    ))
                };
            }
            _ => return None,
        }
    }
    None
}

fn syntax_set() -> &'static syntect::parsing::SyntaxSet {
    static SET: OnceLock<syntect::parsing::SyntaxSet> = OnceLock::new();
    SET.get_or_init(syntect::parsing::SyntaxSet::load_defaults_newlines)
}

fn theme_set() -> &'static syntect::highlighting::ThemeSet {
    static SET: OnceLock<syntect::highlighting::ThemeSet> = OnceLock::new();
    SET.get_or_init(syntect::highlighting::ThemeSet::load_defaults)
}

/// Gibt ausschließlich den inneren HTML-Inhalt zurück (ohne äußeres `<pre><code>`),
/// gecacht nach `(Sprache, Code, Dark-Mode)` für verzögerungsfreies Live-Tippen.
fn highlight_code_inner(code: &str, language: &str, dark: bool) -> String {
    use syntect::easy::HighlightLines;
    use syntect::html::{IncludeBackground, styled_line_to_highlighted_html};
    use syntect::util::LinesWithEndings;

    static CACHE: OnceLock<Mutex<HashMap<u64, String>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::with_capacity(256)));

    let mut hasher = DefaultHasher::new();
    language.hash(&mut hasher);
    code.hash(&mut hasher);
    dark.hash(&mut hasher);
    let key = hasher.finish();

    if let Ok(guard) = cache.lock()
        && let Some(cached) = guard.get(&key)
    {
        return cached.clone();
    }

    let syntaxes = syntax_set();
    let syntax = syntaxes
        .find_syntax_by_token(language)
        .unwrap_or_else(|| syntaxes.find_syntax_plain_text());
    let themes = theme_set();
    let theme = themes
        .themes
        .get(if dark {
            "base16-eighties.dark"
        } else {
            "InspiredGitHub"
        })
        .or_else(|| themes.themes.values().next());
    let Some(theme) = theme else {
        return escape_html(code);
    };

    let mut highlighter = HighlightLines::new(syntax, theme);
    let mut body = String::with_capacity(code.len() * 3);
    for line in LinesWithEndings::from(code) {
        let Ok(ranges) = highlighter.highlight_line(line, syntaxes) else {
            return escape_html(code);
        };
        let Ok(html) = styled_line_to_highlighted_html(&ranges[..], IncludeBackground::No) else {
            return escape_html(code);
        };
        body.push_str(&html);
    }

    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 1024 {
            guard.clear();
        }
        guard.insert(key, body.clone());
    }
    body
}

fn sanitize_event<'a>(event: Event<'a>) -> Event<'a> {
    match event {
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) if is_unsafe_url(&dest_url) => Event::Start(Tag::Link {
            link_type,
            dest_url: CowStr::Borrowed(""),
            title,
            id,
        }),
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        }) if is_unsafe_url(&dest_url) => Event::Start(Tag::Image {
            link_type,
            dest_url: CowStr::Borrowed(""),
            title,
            id,
        }),
        Event::Html(raw) | Event::InlineHtml(raw) if is_dangerous_html(&raw) => {
            Event::Html(CowStr::from(escape_html(&raw)))
        }
        other => other,
    }
}

fn is_unsafe_url(url: &str) -> bool {
    let normalized: String = url
        .chars()
        .filter(|ch| !ch.is_ascii_whitespace() && !ch.is_ascii_control())
        .flat_map(|ch| ch.to_lowercase())
        .collect();
    normalized.starts_with("javascript:")
        || normalized.starts_with("vbscript:")
        || normalized.starts_with("data:text/html")
}

fn is_dangerous_html(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    const DANGEROUS_TAGS: &[&str] = &[
        "<script", "</script", "<iframe", "<object", "<embed", "<applet", "<base", "<meta",
        "<form", "<style", "<link",
    ];
    if DANGEROUS_TAGS.iter().any(|tag| lower.contains(tag)) {
        return true;
    }
    if lower.contains("javascript:") || lower.contains("vbscript:") || lower.contains("srcdoc") {
        return true;
    }
    has_inline_event_handler(&lower)
}

fn has_inline_event_handler(lower: &str) -> bool {
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i + 3 < bytes.len() {
        let prev_sep = bytes[i].is_ascii_whitespace() || bytes[i] == b'/';
        if prev_sep && bytes[i + 1] == b'o' && bytes[i + 2] == b'n' {
            let mut j = i + 3;
            let has_name = j < bytes.len() && bytes[j].is_ascii_alphabetic();
            while j < bytes.len() && bytes[j].is_ascii_alphabetic() {
                j += 1;
            }
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if has_name && j < bytes.len() && bytes[j] == b'=' {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

// ------------------------------------------------------------- Zeilen-Index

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

    /// 1-basierte Zeilennummer für ein Byte-Offset.
    fn line_at(&self, byte_offset: usize) -> usize {
        self.newlines.partition_point(|&pos| pos < byte_offset) + 1
    }

    fn total_lines(&self) -> usize {
        self.newlines.len() + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_blocks_with_accurate_lines_and_headings() {
        let md =
            "---\ntitle: Test\n---\n\n# Einführung\n\nErster Absatz.\n\n## Details\n\n## Details\n";
        let rendered = render(md, false);

        assert_eq!(rendered.blocks.len(), 4);
        assert_eq!(rendered.blocks[0].line, 5);
        assert!(rendered.blocks[0].html.contains("id=\"einführung\""));
        assert_eq!(rendered.blocks[1].line, 7);

        assert_eq!(rendered.headings.len(), 3);
        assert_eq!(rendered.headings[0].id, "einführung");
        assert_eq!(rendered.headings[0].line, 5);
        assert_eq!(rendered.headings[1].id, "details");
        assert_eq!(rendered.headings[2].id, "details-1");
    }

    #[test]
    fn wraps_tables_for_scroll_and_full_width() {
        let md = "| Spalte A | Spalte B |\n|:---|---:|\n| 1 | 2 |\n";
        let rendered = render(md, false);
        assert_eq!(rendered.blocks.len(), 1);
        assert!(
            rendered.blocks[0]
                .html
                .starts_with("<div class=\"table-wrap\"><table>")
        );
    }

    #[test]
    fn code_blocks_have_single_pre_and_copy_button() {
        let md = "```rust\nfn main() {\n    println!(\"Hallo\");\n}\n```\n";
        let rendered = render(md, true);
        assert_eq!(rendered.blocks.len(), 1);
        let html = &rendered.blocks[0].html;
        assert_eq!(
            html.matches("<pre>").count(),
            1,
            "verschachteltes <pre>: {html}"
        );
        assert!(html.contains("class=\"copy-btn\""));
        assert!(html.contains("class=\"code-lang\">rust</span>"));
        assert!(html.contains("color:"));
    }

    #[test]
    fn autolinks_bare_urls_without_breaking_markdown_links() {
        let md = "Siehe https://example.com/docs(v2), oder [Link](https://rust-lang.org).\n";
        let rendered = render(md, false);
        let html = &rendered.blocks[0].html;
        assert!(html.contains(
            "<a href=\"https://example.com/docs(v2)\">https://example.com/docs(v2)</a>,"
        ));
        assert_eq!(html.matches("<a href=").count(), 2);
    }

    #[test]
    fn stats_compute_words_and_reading_time() {
        let stats = DocStats::compute("eins zwei drei\nvier fünf");
        assert_eq!(stats.lines, 2);
        assert_eq!(stats.words, 5);
        assert_eq!(stats.reading_minutes, 1);
    }

    #[test]
    fn gfm_alerts_and_footnotes_at_end() {
        let md = "Text mit Fußnote[^1].\n\n[^1]: Inhalt der Fußnote.\n\n> [!WARNING]\n> Achtung!\n";
        let rendered = render(md, false);
        assert_eq!(rendered.blocks.len(), 4);
        assert!(rendered.blocks[1].html.contains("markdown-alert-warning"));
        assert!(rendered.blocks[2].html.contains("footnotes-sep"));
        assert!(rendered.blocks[3].html.contains("footnote-definition"));
    }

    #[test]
    fn respects_custom_heading_id() {
        let md = "## Eigenes Kapitel {#anker-id}\n";
        let rendered = render(md, false);
        assert_eq!(rendered.headings[0].id, "anker-id");
        assert!(rendered.blocks[0].html.contains("id=\"anker-id\""));
    }

    #[test]
    fn sanitizes_dangerous_raw_html_and_event_handlers() {
        let md = concat!(
            "<script>alert(1)</script>\n\n",
            "<img src=x onerror=\"alert(1)\">\n\n",
            "<iframe src=\"https://evil.example\"></iframe>\n\n",
            "[click](javascript:alert(1))\n\n",
            "<details><summary>Info</summary><kbd>F8</kbd></details>\n\n",
            "<img src=\"pic.png\" alt=\"ok\">\n"
        );
        let rendered = render(md, false);
        let combined: String = rendered.blocks.iter().map(|b| b.html.as_str()).collect();

        assert!(!combined.contains("<script>"));
        assert!(combined.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(!combined.contains("<img src=x onerror="));
        assert!(combined.contains("&lt;img src=x onerror=&quot;alert(1)&quot;&gt;"));
        assert!(!combined.contains("<iframe "));
        assert!(combined.contains("&lt;iframe "));
        assert!(!combined.contains("javascript:alert(1)"));
        assert!(combined.contains("<a href=\"\">click</a>"));
        assert!(combined.contains("<details><summary>Info</summary><kbd>F8</kbd></details>"));
        assert!(combined.contains("<img src=\"pic.png\" alt=\"ok\">"));
    }

    #[test]
    #[ignore = "Benchmark: cargo test --release -- --ignored --nocapture bench_render"]
    fn bench_render() {
        let sample = "# Kapitel\n\nEin Absatz mit **Fettdruck**, `code` und https://example.org.\n\n| A | B | C |\n|---|---|---|\n| 1 | 2 | 3 |\n\n```rust\nfn add(a: i32, b: i32) -> i32 { a + b }\n```\n";
        let big = sample.repeat(2_000); // ~350 KB inkl. 2000 Rust-Codeblöcke & Tabellen
        let plain_big =
            "# Titel\n\nAbsatz mit **Text** und Liste:\n- Punkt A\n- Punkt B\n\n".repeat(12_000);

        for (label, doc, runs) in [
            ("prosa-700kb", &plain_big, 20u32),
            ("code+tabellen-350kb", &big, 3u32),
        ] {
            std::hint::black_box(render(doc, true).blocks.len());
            let start = std::time::Instant::now();
            for _ in 0..runs {
                std::hint::black_box(render(doc, true));
            }
            let elapsed = start.elapsed() / runs;
            println!(
                "{label:<22} {:>6.1} KB  {:>6.2} ms/Render  ({:.1} MB/s)",
                doc.len() as f64 / 1024.0,
                elapsed.as_secs_f64() * 1000.0,
                (doc.len() as f64 / 1e6) / elapsed.as_secs_f64()
            );
        }
    }
}
