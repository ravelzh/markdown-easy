//! Converts bare `http://` and `https://` URLs in text into autolinks.

use pulldown_cmark::{CowStr, Event, LinkType, Tag, TagEnd};

fn contains_bare_url(text: &str) -> bool {
    text.contains("https://") || text.contains("http://")
}

/// True if any text event contains a bare URL candidate.
pub(super) fn has_bare_url(events: &[Event<'_>]) -> bool {
    events
        .iter()
        .any(|ev| matches!(ev, Event::Text(t) if contains_bare_url(t)))
}

/// Autolinks bare URLs in text events outside links/images.
pub(super) fn autolink_events<'a>(events: Vec<Event<'a>>) -> Vec<Event<'a>> {
    let mut out = Vec::with_capacity(events.len());
    let mut in_link_or_image: u32 = 0;

    for event in events {
        match &event {
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => in_link_or_image += 1,
            Event::End(TagEnd::Link | TagEnd::Image) => {
                in_link_or_image = in_link_or_image.saturating_sub(1);
            }
            Event::Text(text) if in_link_or_image == 0 && contains_bare_url(text) => {
                push_autolinked_text(&mut out, text);
                continue;
            }
            _ => {}
        }
        out.push(event);
    }
    out
}

fn push_autolinked_text<'a>(out: &mut Vec<Event<'a>>, text: &CowStr<'a>) {
    let raw = text.as_ref();
    let mut cursor = 0;

    while let Some((start, len)) = next_bare_url(&raw[cursor..]) {
        let abs_start = cursor + start;
        let abs_end = abs_start + len;
        if !is_link_boundary(raw, abs_start) {
            out.push(owned_text(&raw[cursor..abs_end]));
            cursor = abs_end;
            continue;
        }
        if abs_start > cursor {
            out.push(owned_text(&raw[cursor..abs_start]));
        }
        push_link(out, &raw[abs_start..abs_end]);
        cursor = abs_end;
    }

    if cursor == 0 {
        out.push(Event::Text(text.clone()));
    } else if cursor < raw.len() {
        out.push(owned_text(&raw[cursor..]));
    }
}

/// Only autolink at word boundaries or after opening delimiters.
fn is_link_boundary(raw: &str, start: usize) -> bool {
    start == 0
        || raw[..start]
            .chars()
            .next_back()
            .is_some_and(|ch| ch.is_whitespace() || matches!(ch, '(' | '[' | '<'))
}

fn owned_text<'a>(text: &str) -> Event<'a> {
    Event::Text(CowStr::from(text.to_string()))
}

fn push_link<'a>(out: &mut Vec<Event<'a>>, url: &str) {
    out.push(Event::Start(Tag::Link {
        link_type: LinkType::Autolink,
        dest_url: CowStr::from(url.to_string()),
        title: CowStr::from(""),
        id: CowStr::from(""),
    }));
    out.push(owned_text(url));
    out.push(Event::End(TagEnd::Link));
}

/// Returns `(start, len)` of the next bare URL in `s`.
fn next_bare_url(s: &str) -> Option<(usize, usize)> {
    let start = match (s.find("http://"), s.find("https://")) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => return None,
    };

    let rest = &s[start..];
    let raw_end = rest
        .find(|ch: char| ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\''))
        .unwrap_or(rest.len());
    let end = trim_trailing_punctuation(rest, raw_end);

    let min_len = if rest.starts_with("https://") { 9 } else { 8 };
    (end >= min_len).then_some((start, end))
}

/// Trims trailing punctuation while keeping balanced parentheses (e.g. Wikipedia URLs).
fn trim_trailing_punctuation(rest: &str, mut end: usize) -> usize {
    while let Some(last) = rest[..end].chars().next_back() {
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?') {
            end -= last.len_utf8();
        } else if last == ')' && has_unbalanced_close(&rest[..end]) {
            end -= 1;
        } else {
            break;
        }
    }
    end
}

fn has_unbalanced_close(candidate: &str) -> bool {
    let opens = candidate.bytes().filter(|&b| b == b'(').count();
    let closes = candidate.bytes().filter(|&b| b == b')').count();
    closes > opens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_bare_url_trims_punctuation_and_unbalanced_parens() {
        assert_eq!(next_bare_url("see https://a.b/x."), Some((4, 13)));
        assert_eq!(next_bare_url("(https://a.b/(y))"), Some((1, 15)));
        assert_eq!(next_bare_url("http://"), None);
        assert_eq!(next_bare_url("plain text"), None);
    }
}
