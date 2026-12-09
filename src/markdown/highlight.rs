//! Code block rendering: syntect highlighting (cached) plus copy-button chrome.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, OnceLock};

use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd};
use syntect::easy::HighlightLines;
use syntect::highlighting::{Theme, ThemeSet};
use syntect::html::{IncludeBackground, styled_line_to_highlighted_html};
use syntect::parsing::{SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;

use super::sanitize::escape_html;

/// Cleared entirely once this many highlighted blocks are cached.
const CACHE_CAPACITY: usize = 1024;

/// Renders a complete code block, or `None` if `events` is not exactly one code block.
pub(super) fn render_code_block(events: &[Event<'_>], dark: bool) -> Option<String> {
    let mut iter = events.iter();
    let Some(Event::Start(Tag::CodeBlock(kind))) = iter.next() else {
        return None;
    };
    let language = match kind {
        CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or(""),
        CodeBlockKind::Indented => "",
    };

    let mut code = String::new();
    for event in iter {
        match event {
            Event::Text(text) => code.push_str(text),
            Event::End(TagEnd::CodeBlock) => return Some(code_block_html(&code, language, dark)),
            _ => return None,
        }
    }
    None
}

fn code_block_html(code: &str, language: &str, dark: bool) -> String {
    if language.is_empty() {
        let body = escape_html(code);
        return format!(
            "<div class=\"code-block\"><button class=\"copy-btn floating\" type=\"button\" title=\"Code kopieren\">Kopieren</button><pre><code>{body}</code></pre></div>\n"
        );
    }
    let body = highlight_code_inner(code, language, dark);
    let lang_label = escape_html(language);
    format!(
        "<div class=\"code-block\"><div class=\"code-header\"><span class=\"code-lang\">{lang_label}</span><button class=\"copy-btn\" type=\"button\" title=\"Code kopieren\">Kopieren</button></div><pre><code>{body}</code></pre></div>\n"
    )
}

fn syntax_set() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

fn theme_set() -> &'static ThemeSet {
    static SET: OnceLock<ThemeSet> = OnceLock::new();
    SET.get_or_init(ThemeSet::load_defaults)
}

fn cache() -> &'static Mutex<HashMap<u64, String>> {
    static CACHE: OnceLock<Mutex<HashMap<u64, String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::with_capacity(256)))
}

/// Returns inner highlighted HTML (no outer `<pre><code>`), cached by `(lang, code, dark)`.
fn highlight_code_inner(code: &str, language: &str, dark: bool) -> String {
    let mut hasher = DefaultHasher::new();
    language.hash(&mut hasher);
    code.hash(&mut hasher);
    dark.hash(&mut hasher);
    let key = hasher.finish();

    if let Ok(guard) = cache().lock()
        && let Some(cached) = guard.get(&key)
    {
        return cached.clone();
    }

    let Some(body) = highlight_uncached(code, language, dark) else {
        // Highlighting failures fall back to escaped text and are not cached.
        return escape_html(code);
    };
    if let Ok(mut guard) = cache().lock() {
        if guard.len() >= CACHE_CAPACITY {
            guard.clear();
        }
        guard.insert(key, body.clone());
    }
    body
}

fn pick_theme(dark: bool) -> Option<&'static Theme> {
    let themes = theme_set();
    let name = if dark {
        "base16-eighties.dark"
    } else {
        "InspiredGitHub"
    };
    themes
        .themes
        .get(name)
        .or_else(|| themes.themes.values().next())
}

fn pick_syntax(language: &str) -> &'static SyntaxReference {
    let syntaxes = syntax_set();
    syntaxes
        .find_syntax_by_token(language)
        .unwrap_or_else(|| syntaxes.find_syntax_plain_text())
}

fn highlight_uncached(code: &str, language: &str, dark: bool) -> Option<String> {
    let theme = pick_theme(dark)?;
    let mut highlighter = HighlightLines::new(pick_syntax(language), theme);
    let mut body = String::with_capacity(code.len() * 3);
    for line in LinesWithEndings::from(code) {
        let ranges = highlighter.highlight_line(line, syntax_set()).ok()?;
        body.push_str(&styled_line_to_highlighted_html(&ranges[..], IncludeBackground::No).ok()?);
    }
    Some(body)
}
