//! XSS hardening: neutralizes unsafe link/image URIs and dangerous raw HTML.

use pulldown_cmark::{CowStr, Event, Tag};

const DANGEROUS_TAGS: &[&str] = &[
    "<script", "</script", "<iframe", "<object", "<embed", "<applet", "<base", "<meta", "<form",
    "<style", "<link",
];

pub(super) fn sanitize_event<'a>(event: Event<'a>) -> Event<'a> {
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
    if DANGEROUS_TAGS.iter().any(|tag| lower.contains(tag)) {
        return true;
    }
    if lower.contains("javascript:") || lower.contains("vbscript:") || lower.contains("srcdoc") {
        return true;
    }
    has_inline_event_handler(&lower)
}

/// Detects `on<name>=` attributes preceded by whitespace or `/`.
fn has_inline_event_handler(lower: &str) -> bool {
    let bytes = lower.as_bytes();
    (0..bytes.len().saturating_sub(3)).any(|i| {
        let prev_sep = bytes[i].is_ascii_whitespace() || bytes[i] == b'/';
        prev_sep
            && bytes[i + 1] == b'o'
            && bytes[i + 2] == b'n'
            && is_handler_assignment(bytes, i + 3)
    })
}

/// True if `bytes[start..]` is `<alpha>+<whitespace>*=`.
fn is_handler_assignment(bytes: &[u8], start: usize) -> bool {
    let mut j = start;
    while j < bytes.len() && bytes[j].is_ascii_alphabetic() {
        j += 1;
    }
    let has_name = j > start;
    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
        j += 1;
    }
    has_name && j < bytes.len() && bytes[j] == b'='
}

pub(super) fn escape_html(text: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_event_handlers_and_unsafe_urls() {
        assert!(has_inline_event_handler("<img src=x onerror=\"a\">"));
        assert!(has_inline_event_handler("<svg/onload =x>"));
        assert!(!has_inline_event_handler("<p>ongoing = fine</p>"));
        assert!(!has_inline_event_handler("<a title=\"on\">"));
        assert!(!has_inline_event_handler(" on="));
        assert!(is_unsafe_url(" Java\tScript:alert(1)"));
        assert!(is_unsafe_url("DATA:text/html;base64,AA"));
        assert!(!is_unsafe_url("https://example.com"));
    }
}
