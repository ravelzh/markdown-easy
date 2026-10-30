//! HTML-Vorschau in einer WebKitGTK-6.0-WebView.
//!
//! Das ist die Pipeline, die Apostrophe verwendet (Markdown → HTML → WebKit mit
//! GitHub-CSS) – mit einem Unterschied: Apostrophe ruft bei jeder Änderung
//! `load_html` auf und lädt das Dokument neu (daher das Flackern und der
//! Scrollsprung). Hier wird die Hülle genau einmal geladen und danach werden nur
//! die geänderten Blöcke per JavaScript ersetzt.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd, html};
use webkit6::prelude::*;

pub struct HtmlPreview {
    view: webkit6::WebView,
    /// Zuletzt gerenderte Blöcke (für den Vergleich im JS).
    blocks: RefCell<Vec<String>>,
    /// Blöcke, die auf das Ende des ersten Ladevorgangs warten.
    pending: RefCell<Option<Vec<String>>>,
    /// CSS und Basis-Pfad, die nach dem Laden gesetzt werden sollen.
    settings: webkit6::Settings,
    style: RefCell<Option<String>>,
    base: RefCell<Option<String>>,
    dark: Cell<bool>,
    ready: Cell<bool>,
}

impl HtmlPreview {
    pub fn create(
        dark: bool,
        background: &str,
        foreground: &str,
        base_uri: Option<String>,
    ) -> Rc<Self> {
        let view = webkit6::WebView::new();
        // Weniger Speicher: kein Audio/Video, kein WebGL, kein Caching ganzer Seiten.
        let settings = webkit6::Settings::new();
        settings.set_hardware_acceleration_policy(webkit6::HardwareAccelerationPolicy::Always);
        settings.set_enable_media(false);
        settings.set_enable_webaudio(false);
        settings.set_enable_webgl(false);
        view.set_settings(&settings);
        if let Some(context) = view.context() {
            context.set_cache_model(webkit6::CacheModel::DocumentViewer);
        }
        view.set_hexpand(true);
        view.set_vexpand(true);
        if let Ok(color) = gtk::gdk::RGBA::parse(background) {
            view.set_background_color(&color);
        }

        let preview = Rc::new(HtmlPreview {
            view,
            blocks: RefCell::new(Vec::new()),
            pending: RefCell::new(None),
            settings,
            style: RefCell::new(None),
            base: RefCell::new(None),
            dark: Cell::new(dark),
            ready: Cell::new(false),
        });

        // Erster Ladevorgang beendet: aufgelaufene Blöcke einsetzen.
        let weak = Rc::downgrade(&preview);
        preview.view.connect_load_changed(move |_, event| {
            if event == webkit6::LoadEvent::Finished
                && let Some(preview) = weak.upgrade()
            {
                preview.ready.set(true);
                if let Some(css) = preview.style.borrow().clone() {
                    let payload = serde_json::to_string(&css).unwrap_or_default();
                    preview.eval(&format!("window.__setStyle({payload});"));
                }
                if let Some(base) = preview.base.borrow().clone() {
                    let payload = serde_json::to_string(&base).unwrap_or_default();
                    preview.eval(&format!("document.querySelector('base').href = {payload};"));
                }
                if let Some(blocks) = preview.pending.borrow_mut().take() {
                    preview.apply(blocks);
                }
            }
        });

        // Links im Systembrowser öffnen statt in der Vorschau zu navigieren.
        preview.view.connect_decide_policy(|_, decision, kind| {
            if kind != webkit6::PolicyDecisionType::NavigationAction {
                return false;
            }
            let Some(navigation) = decision.downcast_ref::<webkit6::NavigationPolicyDecision>()
            else {
                return false;
            };
            let Some(action) = navigation.navigation_action() else {
                return false;
            };
            if !action.is_user_gesture() {
                return false;
            }
            let Some(request) = action.request() else {
                return false;
            };
            let Some(uri) = request.uri() else {
                return false;
            };
            if uri.starts_with("http://")
                || uri.starts_with("https://")
                || uri.starts_with("mailto:")
            {
                let _ = gtk::gio::AppInfo::launch_default_for_uri(
                    &uri,
                    gtk::gio::AppLaunchContext::NONE,
                );
                decision.ignore();
                return true;
            }
            false
        });

        preview.load_shell(dark, background, foreground, base_uri);
        preview
    }

    pub fn widget(&self) -> &webkit6::WebView {
        &self.view
    }

    fn load_shell(&self, dark: bool, background: &str, foreground: &str, base_uri: Option<String>) {
        self.ready.set(false);
        let shell = shell_html(
            &style(dark, background, foreground),
            base_uri.as_deref().unwrap_or("file:///"),
        );
        self.view.load_html(&shell, Some("file:///"));
    }

    /// Farben/Theme wechseln, ohne die Blöcke neu zu setzen.
    pub fn set_theme(&self, dark: bool, background: &str, foreground: &str) {
        if let Ok(color) = gtk::gdk::RGBA::parse(background) {
            self.view.set_background_color(&color);
        }
        self.dark.set(dark);
        let css = style(dark, background, foreground);
        *self.style.borrow_mut() = Some(css.clone());
        // Vor dem ersten Laden gibt es noch kein Dokument: dann genügt der Puffer,
        // der beim load-finished angewendet wird.
        if self.ready.get() {
            let payload = serde_json::to_string(&css).unwrap_or_default();
            self.eval(&format!("window.__setStyle({payload});"));
        }
    }

    pub fn set_markdown(&self, markdown: &str) {
        let blocks = to_blocks(markdown, self.dark.get());
        if self.ready.get() {
            self.apply(blocks);
        } else {
            *self.pending.borrow_mut() = Some(blocks);
        }
    }

    /// Basis-Pfad für relative Bilder setzen (ohne die Blöcke neu zu setzen).
    pub fn set_base_uri(&self, base_uri: Option<String>) {
        let Some(base) = base_uri else {
            return;
        };
        *self.base.borrow_mut() = Some(base.clone());
        if self.ready.get() {
            let payload = serde_json::to_string(&base).unwrap_or_default();
            self.eval(&format!("document.querySelector('base').href = {payload};"));
        }
    }

    /// GPU-Beschleunigung von WebKit umschalten (wirkt sofort).
    pub fn set_gpu(&self, enabled: bool) {
        self.settings.set_hardware_acceleration_policy(if enabled {
            webkit6::HardwareAccelerationPolicy::Always
        } else {
            webkit6::HardwareAccelerationPolicy::Never
        });
    }

    pub fn set_zoom(&self, percent: i32) {
        // WebKit-Zoom ist ein Faktor (1.0 = 100 %), kein Stufenindex.
        self.view.set_zoom_level(percent as f64 / 100.0);
    }

    pub fn scroll_fraction(&self, fraction: f64) {
        self.eval(&format!(
            "window.__scrollTo({:.5});",
            fraction.clamp(0.0, 1.0)
        ));
    }

    fn apply(&self, blocks: Vec<String>) {
        let payload = serde_json::to_string(&blocks).unwrap_or_else(|_| "[]".to_string());
        self.eval(&format!("window.__patch({payload});"));
        *self.blocks.borrow_mut() = blocks;
    }

    fn eval(&self, script: &str) {
        let debug = std::env::var_os("MARKDOWN_EASY_DEBUG").is_some();
        self.view.evaluate_javascript(
            script,
            None,
            None,
            gtk::gio::Cancellable::NONE,
            move |result| {
                if debug && let Err(error) = result {
                    eprintln!("[js] Fehler: {error}");
                }
            },
        );
    }
}

// --------------------------------------------------------------- Markdown

fn options() -> Options {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_GFM);
    options.insert(Options::ENABLE_YAML_STYLE_METADATA_BLOCKS);
    options.insert(Options::ENABLE_MATH);
    // pandoc (Apostrophe) kennt ^hoch^ und ~tief~ ebenfalls.
    options.insert(Options::ENABLE_SUPERSCRIPT);
    options.insert(Options::ENABLE_SUBSCRIPT);
    options
}

/// Zerlegt das Dokument in HTML-Blöcke auf oberster Ebene. Blöcke sind die
/// Einheit, die beim Tippen ersetzt wird – nur so bleibt der Rest unberührt.
fn to_blocks(markdown: &str, dark: bool) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut footnotes = Vec::new();
    let mut current: Vec<Event<'_>> = Vec::new();
    let mut depth: i32 = 0;

    for event in Parser::new_ext(markdown, options()) {
        match &event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
        current.push(event);
        if depth <= 0 {
            push_block(&mut blocks, &mut footnotes, &mut current, dark);
        }
    }
    push_block(&mut blocks, &mut footnotes, &mut current, dark);

    // GitHub/pandoc sammeln Fußnoten am Dokumentende.
    if !footnotes.is_empty() {
        blocks.push("<hr>\n".to_string());
        blocks.append(&mut footnotes);
    }
    blocks
}

fn push_block(
    blocks: &mut Vec<String>,
    footnotes: &mut Vec<String>,
    events: &mut Vec<Event<'_>>,
    dark: bool,
) {
    if events.is_empty() {
        return;
    }
    if let Some(html) = code_block_html(events, dark) {
        blocks.push(html);
        events.clear();
        return;
    }

    let mut html = String::new();
    html::push_html(&mut html, events.drain(..));
    let html = html.trim_end();
    if html.is_empty() {
        return;
    }
    if html.starts_with("<div class=\"footnote-definition\"") {
        footnotes.push(format!("{html}\n"));
    } else {
        blocks.push(format!("{html}\n"));
    }
}

/// Codeblock mit Syntax-Highlighting (syntect, reines Rust).
fn code_block_html(events: &[Event<'_>], dark: bool) -> Option<String> {
    let mut iter = events.iter();
    let Some(Event::Start(Tag::CodeBlock(kind))) = iter.next() else {
        return None;
    };
    let language = match kind {
        pulldown_cmark::CodeBlockKind::Fenced(info) => {
            info.split_whitespace().next().unwrap_or("").to_string()
        }
        pulldown_cmark::CodeBlockKind::Indented => String::new(),
    };
    let mut code = String::new();
    for event in iter.by_ref() {
        match event {
            Event::Text(text) => code.push_str(text),
            Event::End(TagEnd::CodeBlock) => {
                let body = if language.is_empty() {
                    escape_html_text(&code)
                } else {
                    highlight_code(&code, &language, dark)
                };
                return Some(format!("<pre><code>{body}</code></pre>\n"));
            }
            _ => return None,
        }
    }
    None
}

fn syntax_set() -> &'static syntect::parsing::SyntaxSet {
    static SET: std::sync::OnceLock<syntect::parsing::SyntaxSet> = std::sync::OnceLock::new();
    SET.get_or_init(syntect::parsing::SyntaxSet::load_defaults_newlines)
}

fn theme_set() -> &'static syntect::highlighting::ThemeSet {
    static SET: std::sync::OnceLock<syntect::highlighting::ThemeSet> = std::sync::OnceLock::new();
    SET.get_or_init(syntect::highlighting::ThemeSet::load_defaults)
}

fn highlight_code(code: &str, language: &str, dark: bool) -> String {
    use syntect::easy::HighlightLines;
    use syntect::html::{IncludeBackground, styled_line_to_highlighted_html};
    use syntect::util::LinesWithEndings;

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
        return escape_html_text(code);
    };

    // Ohne IncludeBackground: Hintergrund und Abstände kommen aus unserem CSS,
    // sonst entstünde ein zweiter Kasten im Codeblock.
    let mut highlighter = HighlightLines::new(syntax, theme);
    let mut body = String::with_capacity(code.len() * 4);
    for line in LinesWithEndings::from(code) {
        let Ok(ranges) = highlighter.highlight_line(line, syntaxes) else {
            return escape_html_text(code);
        };
        let Ok(html) = styled_line_to_highlighted_html(&ranges[..], IncludeBackground::No) else {
            return escape_html_text(code);
        };
        body.push_str(&html);
    }
    format!("<pre><code>{body}</code></pre>\n")
}

fn escape_html_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

// ------------------------------------------------------------- HTML-Hülle

fn shell_html(css: &str, base_uri: &str) -> String {
    SHELL.replace("$BASE$", base_uri).replace("$CSS$", css)
}

const SHELL: &str = r#"<!doctype html>
<html><head><meta charset="utf-8">
<base href="$BASE$">
<style id="style">$CSS$</style>
</head>
<body>
<article id="document"></article>
<script>
let previous = [];
window.__patch = function (blocks) {
  const root = document.getElementById('document');
  for (let i = 0; i < blocks.length; i++) {
    if (previous[i] === blocks[i]) continue;
    const node = root.children[i];
    if (!node) {
      root.insertAdjacentHTML('beforeend', blocks[i]);
      continue;
    }
    const holder = document.createElement('div');
    holder.innerHTML = blocks[i];
    node.replaceWith(...holder.childNodes);
  }
  while (root.children.length > blocks.length) {
    root.lastElementChild.remove();
  }
  previous = blocks;
};
window.__scrollTo = function (fraction) {
  const max = document.documentElement.scrollHeight - window.innerHeight;
  window.scrollTo(0, Math.max(0, max * fraction));
};
window.__setStyle = function (css) {
  document.getElementById('style').textContent = css;
};
</script>
</body></html>"#;

fn style(dark: bool, background: &str, foreground: &str) -> String {
    let (muted, border, code_bg, code_bg2, code_tag, link, quote_border) = if dark {
        (
            "rgba(255,255,255,0.62)",
            "rgba(255,255,255,0.16)",
            "rgba(255,255,255,0.10)",
            "rgba(0,0,0,0.30)",
            "rgba(120,174,237,0.65)",
            "#78aeed",
            "rgba(255,255,255,0.22)",
        )
    } else {
        (
            "#5c6066",
            "rgba(0,0,0,0.12)",
            "rgba(0,0,0,0.075)",
            "rgba(0,0,0,0.045)",
            "rgba(28,113,216,0.55)",
            "#1c71d8",
            "rgba(0,0,0,0.20)",
        )
    };

    TEMPLATE
        .replace("$BG$", background)
        .replace("$FG$", foreground)
        .replace("$MUTED$", muted)
        .replace("$BORDER$", border)
        .replace("$CODEBG$", code_bg)
        .replace("$CODEBG2$", code_bg2)
        .replace("$CODETAG$", code_tag)
        .replace("$LINK$", link)
        .replace("$QUOTEBORDER$", quote_border)
}

/// GitHub-CSS-Werte (wie Apostrophes base.css), eigenständig geschrieben.
const TEMPLATE: &str = r#"
* { box-sizing: border-box; }
html, body { margin: 0; padding: 0; background: $BG$; color: $FG$; }
body {
  font-family: sans-serif;
  font-size: 16px;
  line-height: 1.5;
  -webkit-font-smoothing: antialiased;
}
article {
  max-width: 760px;
  margin: 0 auto;
  padding: 40px 24px 64px 24px;
  overflow-wrap: break-word;
}
h1, h2, h3, h4, h5, h6 { font-weight: 600; line-height: 1.25; margin: 0; }
h1 { font-size: 2em; margin-top: 24px; padding-bottom: .25em; border-bottom: 1px solid $BORDER$; }
h2 { font-size: 1.5em; margin-top: 22px; padding-bottom: .25em; border-bottom: 1px solid $BORDER$; }
h3 { font-size: 1.25em; margin-top: 20px; margin-bottom: 8px; }
h4 { font-size: 1.1em; margin-top: 18px; margin-bottom: 6px; }
h5 { font-size: 0.95em; margin-top: 16px; margin-bottom: 6px; }
h6 { font-size: 0.85em; margin-top: 16px; margin-bottom: 6px; color: $MUTED$; }
p { margin: 0 0 12px 0; }
a { color: $LINK$; text-decoration: none; }
a:hover { text-decoration: underline; }
strong { font-weight: 600; }
hr { border: 0; height: 2px; background: $BORDER$; margin: 24px 0; }
blockquote {
  margin: 14px 0 12px 0;
  padding: 0 0 0 16px;
  border-left: 4px solid $QUOTEBORDER$;
  color: $MUTED$;
}
blockquote > :last-child { margin-bottom: 0; }
ul, ol { margin: 0 0 12px 0; padding-left: 1.75em; }
li { margin-top: 4px; }
li > p { margin-bottom: 8px; }
li::marker { color: $MUTED$; }
code, kbd, samp {
  font-family: monospace;
  font-size: 0.9em;
  background: $CODEBG$;
  border: 1px solid $BORDER$;
  border-radius: 4px;
  padding: 0.12em 0.32em;
}
pre {
  background: $CODEBG2$;
  border-left: 3px solid $CODETAG$;
  border-radius: 4px;
  padding: 14px 16px;
  margin: 14px 0;
  overflow-x: auto;
  line-height: 1.5;
  font-size: 0.95em;
}
pre code {
  background: none;
  border: 0;
  padding: 0;
  font-size: 1em;
  color: $FG$;
}
table {
  border-collapse: collapse;
  margin: 14px 0;
  font-size: 0.95em;
  display: block;
  overflow-x: auto;
}
th, td { border: 1px solid $BORDER$; padding: 6px 12px; }
th { font-weight: 600; background: $CODEBG$; }
table tr:nth-child(2n) td { background: rgba(127,127,127,0.04); }
img { max-width: 100%; height: auto; }
input[type="checkbox"] { margin: 0 0.4em 0 0; vertical-align: middle; }
.markdown-alert { border-left: 4px solid $LINK$; padding-left: 16px; }
sup, sub { font-size: 0.75em; line-height: 0; }
sup { vertical-align: super; }
sub { vertical-align: sub; }
.footnote-definition { font-size: 0.95em; color: $MUTED$; margin-bottom: 6px; }
.footnote-definition sup { color: $FG$; }
pre code span { background: none; }
hr, table, pre { page-break-inside: avoid; }
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_into_top_level_blocks() {
        let blocks = to_blocks("# Titel\n\nAbsatz\n\n- eins\n- zwei\n", false);
        assert_eq!(blocks.len(), 3);
        assert!(blocks[0].starts_with("<h1>"));
        assert!(blocks[1].starts_with("<p>"));
        assert!(blocks[2].starts_with("<ul>"));
    }

    #[test]
    fn table_is_one_block() {
        let blocks = to_blocks("| a | b |\n|---|---|\n| 1 | 2 |\n", false);
        assert_eq!(blocks.len(), 1);
        assert!(blocks[0].starts_with("<table>"));
    }

    #[test]
    fn code_is_highlighted() {
        let html = highlight_code("fn main() {\n    println!(\"hi\");\n}\n", "rust", true);
        assert!(html.contains("color:"), "keine Farben im HTML: {html}");
        assert_eq!(
            html.matches("<pre").count(),
            1,
            "verschachteltes pre: {html}"
        );
    }

    #[test]
    fn frontmatter_is_dropped() {
        let blocks = to_blocks("---\ntitle: x\n---\n\n# Titel\n", false);
        assert_eq!(blocks.len(), 1);
        assert!(blocks[0].starts_with("<h1>"));
    }
}
