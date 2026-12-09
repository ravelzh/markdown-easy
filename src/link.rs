//! Classifies URIs of clicked preview links (GTK-free apart from GIO URI parsing).

use std::path::PathBuf;

use gtk::glib;
use gtk::prelude::*;

use crate::io::is_markdown_path;

/// A local Markdown document targeted by a link, optionally with a heading fragment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocTarget {
    pub path: PathBuf,
    pub fragment: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Link {
    /// http(s)/mailto: hand over to the system browser / mail client.
    External(String),
    /// Local Markdown/text file: open in this window (it may not exist).
    Document(DocTarget),
    /// Other existing local file: open with the system default app.
    OtherFile(String),
    /// Anything else (missing non-Markdown file, unknown scheme): do nothing.
    Ignore,
}

pub fn classify(uri: &str) -> Link {
    let lower = uri.get(..8).unwrap_or(uri).to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
    {
        return Link::External(uri.to_string());
    }
    if !lower.starts_with("file://") {
        return Link::Ignore;
    }

    let (base, fragment) = match uri.split_once('#') {
        Some((base, frag)) => (base, decode_fragment(frag)),
        None => (uri, None),
    };
    let Some(path) = gtk::gio::File::for_uri(base).path() else {
        return Link::Ignore;
    };
    if is_markdown_path(&path) {
        Link::Document(DocTarget { path, fragment })
    } else if path.is_file() {
        Link::OtherFile(base.to_string())
    } else {
        Link::Ignore
    }
}

fn decode_fragment(raw: &str) -> Option<String> {
    let decoded = glib::Uri::unescape_string(raw, None::<&str>)
        .map(|s| s.to_string())
        .unwrap_or_else(|| raw.to_string());
    (!decoded.is_empty()).then_some(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_and_mail_links_are_external() {
        for uri in ["https://example.org/a", "HTTP://x.y", "mailto:a@b.c"] {
            assert_eq!(classify(uri), Link::External(uri.to_string()));
        }
    }

    #[test]
    fn unknown_schemes_are_ignored() {
        assert_eq!(classify("javascript:alert(1)"), Link::Ignore);
        assert_eq!(classify("ftp://host/file.md"), Link::Ignore);
    }

    #[test]
    fn markdown_links_resolve_even_if_missing() {
        let link = classify("file:///nonexistent-dir/Read%20Me.md#Install%C3%A4tion");
        assert_eq!(
            link,
            Link::Document(DocTarget {
                path: PathBuf::from("/nonexistent-dir/Read Me.md"),
                fragment: Some("Installätion".to_string()),
            })
        );
    }

    #[test]
    fn empty_fragment_is_dropped() {
        let Link::Document(target) = classify("file:///nonexistent-dir/a.md#") else {
            panic!("expected document");
        };
        assert_eq!(target.fragment, None);
    }

    #[test]
    fn missing_other_files_are_ignored_existing_ones_opened() {
        assert_eq!(classify("file:///nonexistent-dir/a.pdf"), Link::Ignore);
        let manifest = gtk::gio::File::for_path(env!("CARGO_MANIFEST_PATH")).uri();
        assert_eq!(
            classify(manifest.as_str()),
            Link::OtherFile(manifest.to_string())
        );
    }
}
