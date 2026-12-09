//! Heading extraction and stable, unique GitHub-style anchor slugs.

use std::collections::HashMap;

use pulldown_cmark::{CowStr, Event, HeadingLevel, Parser, Tag, TagEnd};

use super::{Heading, LineIndex, options};

/// Base slug -> number of times it has been issued.
pub(super) type SeenSlugs = HashMap<String, usize>;

/// Heading collected during the fast scan, finalized at its end tag.
struct PendingHeading {
    level: u8,
    custom_id: Option<String>,
    line: usize,
    title: String,
}

impl PendingHeading {
    /// Empty titles produce no entry and consume no slug.
    fn finish(self, seen: &mut SeenSlugs) -> Option<Heading> {
        let title = self.title.trim().to_string();
        if title.is_empty() {
            return None;
        }
        let base = self.custom_id.unwrap_or_else(|| slugify(&title));
        Some(Heading {
            level: self.level,
            id: unique_slug(seen, &base),
            title,
            line: self.line,
        })
    }
}

/// Fast heading scan without HTML rendering or syntax highlighting (for editor-only TOC).
pub fn extract_headings(markdown: &str) -> Vec<Heading> {
    let line_index = LineIndex::new(markdown);
    let mut headings = Vec::new();
    let mut seen = SeenSlugs::new();
    let mut pending: Option<PendingHeading> = None;

    for (event, range) in Parser::new_ext(markdown, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, id, .. }) => {
                pending = Some(PendingHeading {
                    level: heading_level_num(level),
                    custom_id: id.map(|s| s.to_string()),
                    line: line_index.line_at(range.start),
                    title: String::new(),
                });
            }
            Event::End(TagEnd::Heading(_)) => {
                headings.extend(pending.take().and_then(|p| p.finish(&mut seen)));
            }
            other => {
                if let Some(p) = &mut pending {
                    push_plain_text(&mut p.title, &other);
                }
            }
        }
    }
    headings
}

/// If `events` is a heading block, sets its unique anchor id and returns the TOC entry.
///
/// A slug is consumed even for empty titles, which yield no TOC entry.
pub(super) fn assign_heading_id(
    events: &mut [Event<'_>],
    seen: &mut SeenSlugs,
    line: usize,
) -> Option<Heading> {
    let Some(Event::Start(Tag::Heading { level, id, .. })) = events.first() else {
        return None;
    };
    let level = *level;
    let custom_id = id.as_ref().map(|s| s.to_string());
    let title = plain_text_of(events);
    let unique_id = unique_slug(seen, &custom_id.unwrap_or_else(|| slugify(&title)));
    if let Some(Event::Start(Tag::Heading { id, .. })) = events.first_mut() {
        *id = Some(CowStr::from(unique_id.clone()));
    }
    (!title.is_empty()).then(|| Heading {
        level: heading_level_num(level),
        title,
        id: unique_id,
        line,
    })
}

fn plain_text_of(events: &[Event<'_>]) -> String {
    let mut text = String::new();
    for event in events {
        push_plain_text(&mut text, event);
    }
    text.trim().to_string()
}

fn push_plain_text(text: &mut String, event: &Event<'_>) {
    match event {
        Event::Text(part) | Event::Code(part) | Event::InlineMath(part) => text.push_str(part),
        Event::SoftBreak | Event::HardBreak => text.push(' '),
        _ => {}
    }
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

/// Generates GitHub-style anchor slugs (preserving Unicode alphanumerics).
pub fn slugify(title: &str) -> String {
    let mut slug = String::with_capacity(title.len());
    for ch in title.chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == '-' {
            slug.extend(ch.to_lowercase());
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

fn unique_slug(seen: &mut SeenSlugs, base: &str) -> String {
    let count = seen.entry(base.to_string()).or_insert(0);
    let result = if *count == 0 {
        base.to_string()
    } else {
        format!("{base}-{count}")
    };
    *count += 1;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugify_and_unique_slug_are_stable() {
        assert_eq!(slugify("Über uns: Teil 2!"), "über-uns-teil-2");
        assert_eq!(slugify("???"), "abschnitt");
        let mut seen = SeenSlugs::new();
        assert_eq!(unique_slug(&mut seen, "a"), "a");
        assert_eq!(unique_slug(&mut seen, "a"), "a-1");
    }

    #[test]
    fn extract_headings_matches_render_ids() {
        let md = "# A\n\n## A\n\n### `x` y {#eigen}\n";
        let fast = extract_headings(md);
        assert_eq!(fast, super::super::render(md, false).headings);
        assert_eq!(fast[2].id, "eigen");
        assert_eq!(fast[2].title, "x y");
    }
}
