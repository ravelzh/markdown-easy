//! Einheitliche Markdown-Vorschau auf Basis von WebKitGTK 6.0.
//!
//! KISS-Prinzip: genau ein Vorschau-Backend, verzögert gebaut (erst beim ersten
//! Einblenden der Vorschau – wer nur im Quelltext editiert, zahlt 0 MB WebKit).
//! Die HTML-Hülle wird einmalig geladen; danach ersetzt JavaScript nur geänderte
//! Top-Level-Blöcke (`div.md-block`), wodurch weder Flackern noch Scrollsprünge
//! entstehen.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use webkit6::prelude::*;

use crate::markdown::{BlockHtml, Heading, extract_headings, render};

type FileCallback = Rc<RefCell<Option<Box<dyn Fn(PathBuf)>>>>;
type SearchCountCallback = Rc<RefCell<Option<Box<dyn Fn(Option<u32>)>>>>;

struct WebInner {
    view: webkit6::WebView,
    settings: webkit6::Settings,
    ready: Cell<bool>,
    pending_blocks: RefCell<Option<Vec<BlockHtml>>>,
    pending_style: RefCell<Option<String>>,
    pending_base: RefCell<Option<String>>,
    pending_anchor: RefCell<Option<String>>,
    pending_scroll: Cell<Option<(f64, f64)>>,
    pending_full_width: Cell<bool>,
}

pub struct Preview {
    container: gtk::Box,
    inner: RefCell<Option<Rc<WebInner>>>,
    markdown: RefCell<String>,
    headings: RefCell<Vec<Heading>>,
    dark: Cell<bool>,
    palette: RefCell<(String, String)>,
    base_uri: RefCell<Option<String>>,
    zoom: Cell<i32>,
    full_width: Cell<bool>,
    gpu: Cell<bool>,
    on_open_file: FileCallback,
    on_search_count: SearchCountCallback,
}

impl Preview {
    pub fn new(dark: bool, full_width: bool, gpu: bool) -> Self {
        let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
        container.set_hexpand(true);
        container.set_vexpand(true);

        let (bg, fg) = default_palette(dark);
        Preview {
            container,
            inner: RefCell::new(None),
            markdown: RefCell::new(String::new()),
            headings: RefCell::new(Vec::new()),
            dark: Cell::new(dark),
            palette: RefCell::new((bg.to_string(), fg.to_string())),
            base_uri: RefCell::new(None),
            zoom: Cell::new(100),
            full_width: Cell::new(full_width),
            gpu: Cell::new(gpu),
            on_open_file: Rc::new(RefCell::new(None)),
            on_search_count: Rc::new(RefCell::new(None)),
        }
    }

    pub fn widget(&self) -> gtk::Widget {
        self.container.clone().upcast()
    }

    pub fn connect_open_file(&self, callback: impl Fn(PathBuf) + 'static) {
        *self.on_open_file.borrow_mut() = Some(Box::new(callback));
    }

    pub fn connect_search_count(&self, callback: impl Fn(Option<u32>) + 'static) {
        *self.on_search_count.borrow_mut() = Some(Box::new(callback));
    }

    pub fn headings(&self) -> Vec<Heading> {
        self.headings.borrow().clone()
    }

    /// Rendert Markdown in Blöcke + Gliederung und patcht das WebView-DOM.
    pub fn set_markdown(&self, markdown: &str) {
        *self.markdown.borrow_mut() = markdown.to_string();
        let rendered = render(markdown, self.dark.get());
        *self.headings.borrow_mut() = rendered.headings;

        let inner = self.ensure();
        inner.apply_blocks(rendered.blocks);
    }

    /// Nur die Überschriften aktualisieren (wenn die Vorschau ausgeblendet ist,
    /// ohne die WebView oder das HTML/Code-Highlighting aufzubauen).
    pub fn update_headings_only(&self, markdown: &str) {
        *self.markdown.borrow_mut() = markdown.to_string();
        *self.headings.borrow_mut() = extract_headings(markdown);
    }

    pub fn set_notice(&self, text: &str) {
        self.set_markdown(&format!("> [!NOTE]\n> {text}"));
    }

    pub fn set_theme(&self, dark: bool, background: Option<&str>, foreground: Option<&str>) {
        let dark_changed = self.dark.replace(dark) != dark;
        let (def_bg, def_fg) = default_palette(dark);
        let bg = background.unwrap_or(def_bg).to_string();
        let fg = foreground.unwrap_or(def_fg).to_string();
        *self.palette.borrow_mut() = (bg.clone(), fg.clone());

        if let Some(inner) = self.inner.borrow().clone() {
            inner.set_theme(dark, &bg, &fg);
            // Syntect-Farben hängen vom Hell/Dunkel-Modus ab -> Blöcke neu highlighten.
            if dark_changed && !self.markdown.borrow().is_empty() {
                let rendered = render(&self.markdown.borrow(), dark);
                inner.apply_blocks(rendered.blocks);
            }
        }
    }

    pub fn set_base_uri(&self, base_uri: Option<String>) {
        *self.base_uri.borrow_mut() = base_uri.clone();
        if let Some(inner) = self.inner.borrow().as_ref() {
            inner.set_base_uri(base_uri);
        }
    }

    pub fn set_zoom(&self, percent: i32) {
        self.zoom.set(percent);
        if let Some(inner) = self.inner.borrow().as_ref() {
            inner.view.set_zoom_level(percent as f64 / 100.0);
        }
    }

    pub fn set_full_width(&self, full_width: bool) {
        self.full_width.set(full_width);
        if let Some(inner) = self.inner.borrow().as_ref() {
            inner.set_full_width(full_width);
        }
    }

    pub fn is_full_width(&self) -> bool {
        self.full_width.get()
    }

    pub fn set_gpu(&self, enabled: bool) {
        self.gpu.set(enabled);
        if let Some(inner) = self.inner.borrow().as_ref() {
            inner.set_gpu(enabled);
        }
    }

    /// Zeilengenauer Scroll-Gleichlauf anhand der `data-line`-Attribute.
    pub fn scroll_to_line(&self, line: f64, fraction_fallback: f64) {
        let Some(inner) = self.inner.borrow().clone() else {
            return;
        };
        let clamped = (line.max(1.0), fraction_fallback.clamp(0.0, 1.0));
        if inner.ready.get() {
            inner.eval(&format!(
                "window.__scrollToLine({:.3}, {:.5});",
                clamped.0, clamped.1
            ));
        } else {
            inner.pending_scroll.set(Some(clamped));
        }
    }

    /// Zuletzt im Lesemodus oben sichtbare Quellzeile (für nahtlosen Wechsel in den Editor).
    pub fn current_line(&self) -> Option<usize> {
        let inner = self.inner.borrow();
        let view = &inner.as_ref()?.view;
        view.title()?.as_str().parse::<usize>().ok()
    }

    /// Springt weich zu einer Überschrift in der Vorschau und hebt sie kurz hervor.
    pub fn scroll_to_heading(&self, id: &str) {
        let inner = self.ensure();
        if inner.ready.get() {
            let payload = serde_json::to_string(id).unwrap_or_default();
            inner.eval(&format!("window.__scrollToId({payload});"));
        } else {
            *inner.pending_anchor.borrow_mut() = Some(id.to_string());
        }
    }

    // -------------------------------------------------------- Suche im Lesen

    pub fn search(&self, query: &str, case_sensitive: bool) {
        let inner = self.ensure();
        let Some(finder) = inner.view.find_controller() else {
            return;
        };
        if query.is_empty() {
            finder.search_finish();
            if let Some(cb) = self.on_search_count.borrow().as_ref() {
                cb(None);
            }
            return;
        }
        let mut opts = webkit6::FindOptions::WRAP_AROUND;
        if !case_sensitive {
            opts |= webkit6::FindOptions::CASE_INSENSITIVE;
        }
        finder.count_matches(query, opts.bits(), 10_000);
        finder.search(query, opts.bits(), 10_000);
    }

    pub fn search_next(&self) {
        if let Some(inner) = self.inner.borrow().as_ref()
            && let Some(finder) = inner.view.find_controller()
        {
            finder.search_next();
        }
    }

    pub fn search_prev(&self) {
        if let Some(inner) = self.inner.borrow().as_ref()
            && let Some(finder) = inner.view.find_controller()
        {
            finder.search_previous();
        }
    }

    pub fn search_finish(&self) {
        if let Some(inner) = self.inner.borrow().as_ref()
            && let Some(finder) = inner.view.find_controller()
        {
            finder.search_finish();
        }
    }

    // -------------------------------------------------------- Drucken / PDF

    pub fn print(&self, parent: &impl IsA<gtk::Window>) {
        let inner = self.ensure();
        if !self.markdown.borrow().is_empty() && inner.pending_blocks.borrow().is_none() {
            // Sicherstellen, dass aktuelles Dokument gerendert vorliegt.
            let rendered = render(&self.markdown.borrow(), self.dark.get());
            inner.apply_blocks(rendered.blocks);
        }
        let op = webkit6::PrintOperation::new(&inner.view);
        let _ = op.run_dialog(Some(parent));
    }

    pub fn is_initialized(&self) -> bool {
        self.inner.borrow().is_some()
    }

    // -------------------------------------------------------- Interner Aufbau

    fn ensure(&self) -> Rc<WebInner> {
        if let Some(existing) = self.inner.borrow().clone() {
            return existing;
        }

        let (bg, fg) = self.palette.borrow().clone();
        let inner = WebInner::create(
            self.dark.get(),
            &bg,
            &fg,
            self.base_uri.borrow().clone(),
            self.full_width.get(),
            self.gpu.get(),
            self.zoom.get(),
            self.on_open_file.clone(),
            self.on_search_count.clone(),
        );
        self.container.append(&inner.view);
        *self.inner.borrow_mut() = Some(inner.clone());
        inner
    }
}

impl WebInner {
    #[allow(clippy::too_many_arguments)]
    fn create(
        dark: bool,
        background: &str,
        foreground: &str,
        base_uri: Option<String>,
        full_width: bool,
        gpu: bool,
        zoom_percent: i32,
        on_open_file: FileCallback,
        on_search_count: SearchCountCallback,
    ) -> Rc<Self> {
        let view = webkit6::WebView::new();
        let settings = webkit6::Settings::new();
        settings.set_hardware_acceleration_policy(if gpu {
            webkit6::HardwareAccelerationPolicy::Always
        } else {
            webkit6::HardwareAccelerationPolicy::Never
        });
        settings.set_enable_media(false);
        settings.set_enable_webaudio(false);
        settings.set_enable_webgl(false);
        settings.set_enable_back_forward_navigation_gestures(false);
        view.set_settings(&settings);

        if let Some(context) = view.context() {
            context.set_cache_model(webkit6::CacheModel::DocumentViewer);
        }
        view.set_hexpand(true);
        view.set_vexpand(true);
        view.set_zoom_level(zoom_percent as f64 / 100.0);
        if let Ok(color) = gtk::gdk::RGBA::parse(background) {
            view.set_background_color(&color);
        }

        // Trefferzähler für die integrierte Vorschau-Suche.
        if let Some(finder) = view.find_controller() {
            let count_cb = on_search_count.clone();
            finder.connect_counted_matches(move |_, count| {
                if let Some(cb) = count_cb.borrow().as_ref() {
                    cb(Some(count));
                }
            });
            finder.connect_failed_to_find_text(move |_| {
                if let Some(cb) = on_search_count.borrow().as_ref() {
                    cb(Some(0));
                }
            });
        }

        let inner = Rc::new(WebInner {
            view,
            settings,
            ready: Cell::new(false),
            pending_blocks: RefCell::new(None),
            pending_style: RefCell::new(None),
            pending_base: RefCell::new(base_uri.clone()),
            pending_anchor: RefCell::new(None),
            pending_scroll: Cell::new(None),
            pending_full_width: Cell::new(full_width),
        });

        let weak = Rc::downgrade(&inner);
        inner.view.connect_load_changed(move |_, event| {
            if event == webkit6::LoadEvent::Finished
                && let Some(inner) = weak.upgrade()
            {
                inner.ready.set(true);
                if let Some(css) = inner.pending_style.borrow_mut().take() {
                    let payload = serde_json::to_string(&css).unwrap_or_default();
                    inner.eval(&format!("window.__setStyle({payload});"));
                }
                if let Some(base) = inner.pending_base.borrow_mut().take() {
                    let payload = serde_json::to_string(&base).unwrap_or_default();
                    inner.eval(&format!("document.querySelector('base').href = {payload};"));
                }
                inner.apply_full_width_js(inner.pending_full_width.get());
                if let Some(blocks) = inner.pending_blocks.borrow_mut().take() {
                    inner.send_patch(&blocks);
                }
                if let Some((line, frac)) = inner.pending_scroll.take() {
                    inner.eval(&format!("window.__scrollToLine({line:.3}, {frac:.5});"));
                }
                if let Some(anchor) = inner.pending_anchor.borrow_mut().take() {
                    let payload = serde_json::to_string(&anchor).unwrap_or_default();
                    inner.eval(&format!("window.__scrollToId({payload});"));
                }
            }
        });

        // Navigation abfangen:
        // - http/https/mailto -> Systembrowser
        // - lokale .md/.txt   -> direkt in Markdown Easy öffnen
        // - andere Dateien    -> Standard-App des Systems
        // Damit navigiert WebKit niemals aus unserer Shell-Seite heraus.
        inner.view.connect_decide_policy(move |_, decision, kind| {
            if kind != webkit6::PolicyDecisionType::NavigationAction {
                return false;
            }
            let Some(nav) = decision.downcast_ref::<webkit6::NavigationPolicyDecision>() else {
                return false;
            };
            let Some(action) = nav.navigation_action() else {
                return false;
            };
            if !action.is_user_gesture() {
                return false;
            }
            let Some(uri) = action.request().and_then(|req| req.uri()) else {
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

            if uri.starts_with("file://") {
                // Reine Anker-Sprünge werden schon in JS behandelt; zur Sicherheit blocken.
                let clean_uri = uri.split('#').next().unwrap_or(&uri);
                if let Some(path) = gtk::gio::File::for_uri(clean_uri).path()
                    && path.is_file()
                {
                    if is_markdown_or_text(&path) {
                        if let Some(cb) = on_open_file.borrow().as_ref() {
                            cb(path);
                        }
                    } else {
                        let _ = gtk::gio::AppInfo::launch_default_for_uri(
                            clean_uri,
                            gtk::gio::AppLaunchContext::NONE,
                        );
                    }
                }
                decision.ignore();
                return true;
            }

            false
        });

        let shell = shell_html(
            &style(dark, background, foreground),
            base_uri.as_deref().unwrap_or("file:///"),
            full_width,
        );
        inner.view.load_html(&shell, Some("file:///"));
        inner
    }

    fn set_theme(&self, dark: bool, background: &str, foreground: &str) {
        if let Ok(color) = gtk::gdk::RGBA::parse(background) {
            self.view.set_background_color(&color);
        }
        let css = style(dark, background, foreground);
        if self.ready.get() {
            let payload = serde_json::to_string(&css).unwrap_or_default();
            self.eval(&format!("window.__setStyle({payload});"));
        } else {
            *self.pending_style.borrow_mut() = Some(css);
        }
    }

    fn set_base_uri(&self, base_uri: Option<String>) {
        let base = base_uri.unwrap_or_else(|| "file:///".to_string());
        if self.ready.get() {
            let payload = serde_json::to_string(&base).unwrap_or_default();
            self.eval(&format!("document.querySelector('base').href = {payload};"));
        } else {
            *self.pending_base.borrow_mut() = Some(base);
        }
    }

    fn set_full_width(&self, full_width: bool) {
        self.pending_full_width.set(full_width);
        if self.ready.get() {
            self.apply_full_width_js(full_width);
        }
    }

    fn apply_full_width_js(&self, full_width: bool) {
        let flag = if full_width { "true" } else { "false" };
        self.eval(&format!("window.__setFullWidth({flag});"));
    }

    fn set_gpu(&self, enabled: bool) {
        self.settings.set_hardware_acceleration_policy(if enabled {
            webkit6::HardwareAccelerationPolicy::Always
        } else {
            webkit6::HardwareAccelerationPolicy::Never
        });
    }

    fn apply_blocks(&self, blocks: Vec<BlockHtml>) {
        if self.ready.get() {
            self.send_patch(&blocks);
        } else {
            *self.pending_blocks.borrow_mut() = Some(blocks);
        }
    }

    fn send_patch(&self, blocks: &[BlockHtml]) {
        let lines: Vec<usize> = blocks.iter().map(|b| b.line).collect();
        let htmls: Vec<&str> = blocks.iter().map(|b| b.html.as_str()).collect();
        let lines_json = serde_json::to_string(&lines).unwrap_or_else(|_| "[]".to_string());
        let htmls_json = serde_json::to_string(&htmls).unwrap_or_else(|_| "[]".to_string());
        self.eval(&format!("window.__patch({lines_json}, {htmls_json});"));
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

fn is_markdown_or_text(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "md" | "markdown" | "mdown" | "mkd" | "txt"
            )
        })
}

fn default_palette(dark: bool) -> (&'static str, &'static str) {
    if dark {
        ("#1e2227", "#dcdfe4")
    } else {
        ("#ffffff", "#1f2328")
    }
}

// ------------------------------------------------------------- HTML-Hülle & JS

fn shell_html(css: &str, base_uri: &str, full_width: bool) -> String {
    let body_class = if full_width { "full-width" } else { "" };
    let nonce = generate_csp_nonce();
    SHELL
        .replace("$BASE$", base_uri)
        .replace("$CSS$", css)
        .replace("$BODY_CLASS$", body_class)
        .replace("$NONCE$", &nonce)
}

fn generate_csp_nonce() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::BuildHasher;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let marker: u8 = 0;
    let addr = (&marker as *const u8) as usize;
    let h1 = RandomState::new().hash_one((nanos, addr));
    let h2 = RandomState::new().hash_one((addr, nanos));
    format!("{h1:016x}{h2:016x}")
}

const SHELL: &str = r#"<!doctype html>
<html lang="de">
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src file: http: https: data:; style-src 'unsafe-inline'; script-src 'nonce-$NONCE$'; base-uri file:;">
<base href="$BASE$">
<style id="style">$CSS$</style>
</head>
<body class="$BODY_CLASS$">
<article id="document"></article>
<script nonce="$NONCE$">
let prevHtml = [];

window.__patch = function (lines, htmls) {
  const root = document.getElementById('document');
  for (let i = 0; i < htmls.length; i++) {
    let wrapper = root.children[i];
    if (!wrapper) {
      wrapper = document.createElement('div');
      wrapper.className = 'md-block';
      wrapper.dataset.line = lines[i];
      wrapper.innerHTML = htmls[i];
      root.appendChild(wrapper);
    } else {
      if (prevHtml[i] !== htmls[i]) {
        wrapper.innerHTML = htmls[i];
      }
      if (wrapper.dataset.line != lines[i]) {
        wrapper.dataset.line = lines[i];
      }
    }
  }
  while (root.children.length > htmls.length) {
    root.lastElementChild.remove();
  }
  prevHtml = htmls;
  reportTopLine();
};

let scrollTick = false;
function reportTopLine() {
  const blocks = document.getElementById('document').children;
  if (!blocks.length) { document.title = '1'; return; }
  const probeY = window.scrollY + 32;
  let line = blocks[0].dataset.line || '1';
  for (let i = 0; i < blocks.length; i++) {
    if (blocks[i].offsetTop <= probeY) {
      line = blocks[i].dataset.line || line;
    } else {
      break;
    }
  }
  document.title = String(line);
}
window.addEventListener('scroll', function () {
  if (scrollTick) return;
  scrollTick = true;
  requestAnimationFrame(function () {
    scrollTick = false;
    reportTopLine();
  });
}, { passive: true });

window.__setStyle = function (css) {
  document.getElementById('style').textContent = css;
};

window.__setFullWidth = function (enabled) {
  document.body.classList.toggle('full-width', !!enabled);
};

window.__scrollToLine = function (targetLine, fractionFallback) {
  const maxScroll = Math.max(0, document.documentElement.scrollHeight - window.innerHeight);
  if (maxScroll <= 0) return;
  if (fractionFallback <= 0.002) { window.scrollTo(0, 0); return; }
  if (fractionFallback >= 0.998) { window.scrollTo(0, maxScroll); return; }

  const blocks = document.getElementById('document').children;
  if (!blocks.length) {
    window.scrollTo(0, maxScroll * fractionFallback);
    return;
  }

  let prev = blocks[0];
  let prevLine = Number(prev.dataset.line || 1);
  if (targetLine <= prevLine) {
    window.scrollTo(0, Math.max(0, prev.offsetTop - 24));
    return;
  }

  for (let i = 1; i < blocks.length; i++) {
    const cur = blocks[i];
    const curLine = Number(cur.dataset.line || prevLine);
    if (curLine >= targetLine) {
      const span = Math.max(1, curLine - prevLine);
      const t = Math.min(1, Math.max(0, (targetLine - prevLine) / span));
      const y = prev.offsetTop + t * (cur.offsetTop - prev.offsetTop) - 24;
      window.scrollTo(0, Math.min(maxScroll, Math.max(0, y)));
      return;
    }
    prev = cur;
    prevLine = curLine;
  }

  const tailOffset = prev.offsetTop + prev.offsetHeight * 0.5 - 24;
  window.scrollTo(0, Math.min(maxScroll, Math.max(0, tailOffset)));
};

window.__scrollToId = function (id) {
  const target = document.getElementById(id);
  if (!target) return;
  target.scrollIntoView({ behavior: 'smooth', block: 'start' });
  target.classList.remove('heading-flash');
  void target.offsetWidth;
  target.classList.add('heading-flash');
};

function copyToClipboard(text) {
  if (navigator.clipboard && navigator.clipboard.writeText) {
    return navigator.clipboard.writeText(text).catch(() => fallbackCopy(text));
  }
  return Promise.resolve(fallbackCopy(text));
}

function fallbackCopy(text) {
  const area = document.createElement('textarea');
  area.value = text;
  area.style.position = 'fixed';
  area.style.opacity = '0';
  document.body.appendChild(area);
  area.focus();
  area.select();
  try { document.execCommand('copy'); } catch (_) {}
  area.remove();
}

document.addEventListener('click', function (ev) {
  const copyBtn = ev.target.closest('.copy-btn');
  if (copyBtn) {
    ev.preventDefault();
    const code = copyBtn.closest('.code-block')?.querySelector('code');
    if (!code) return;
    copyToClipboard(code.innerText).then(() => {
      const orig = copyBtn.textContent;
      copyBtn.textContent = '✓ Kopiert';
      copyBtn.classList.add('copied');
      setTimeout(() => {
        copyBtn.textContent = orig;
        copyBtn.classList.remove('copied');
      }, 1600);
    });
    return;
  }

  const link = ev.target.closest('a');
  if (!link) return;
  const rawHref = link.getAttribute('href') || '';
  if (rawHref.startsWith('#') && rawHref.length > 1) {
    ev.preventDefault();
    const id = decodeURIComponent(rawHref.slice(1));
    window.__scrollToId(id);
  }
});
</script>
</body>
</html>"#;

// ------------------------------------------------------------- Lesetypografie & CSS

fn style(dark: bool, background: &str, foreground: &str) -> String {
    let (muted, border, subtle_bg, code_bg, link, row_hover, flash_bg) = if dark {
        (
            "rgba(255,255,255,0.64)",
            "rgba(255,255,255,0.14)",
            "rgba(255,255,255,0.06)",
            "rgba(0,0,0,0.28)",
            "#78aeed",
            "rgba(255,255,255,0.055)",
            "rgba(120,174,237,0.22)",
        )
    } else {
        (
            "#57606a",
            "rgba(31,35,40,0.14)",
            "rgba(31,35,40,0.05)",
            "rgba(31,35,40,0.04)",
            "#0969da",
            "rgba(31,35,40,0.045)",
            "rgba(9,105,218,0.14)",
        )
    };

    TEMPLATE
        .replace("$BG$", background)
        .replace("$FG$", foreground)
        .replace("$MUTED$", muted)
        .replace("$BORDER$", border)
        .replace("$SUBTLE$", subtle_bg)
        .replace("$CODEBG$", code_bg)
        .replace("$LINK$", link)
        .replace("$ROW_HOVER$", row_hover)
        .replace("$FLASH$", flash_bg)
}

const TEMPLATE: &str = r#"
:root {
  --content-max: 800px;
  --pad-x: clamp(20px, 4vw, 48px);
}
body.full-width {
  --content-max: 100%;
}
* { box-sizing: border-box; }
html { scroll-padding-top: 20px; }
html, body {
  margin: 0;
  padding: 0;
  background: $BG$;
  color: $FG$;
}
body {
  font-family: system-ui, -apple-system, "Inter", "Noto Sans", "Ubuntu", "Cantarell", sans-serif;
  font-size: 16px;
  line-height: 1.65;
  -webkit-font-smoothing: antialiased;
  text-rendering: optimizeLegibility;
}
article#document {
  max-width: var(--content-max);
  margin: 0 auto;
  padding: 36px var(--pad-x) 76px var(--pad-x);
  overflow-wrap: break-word;
}
.md-block > :first-child { margin-top: 0; }

h1, h2, h3, h4, h5, h6 {
  font-weight: 650;
  line-height: 1.25;
  margin: 0 0 12px 0;
  text-wrap: balance;
}
.md-block + .md-block h1 { margin-top: 28px; }
.md-block + .md-block h2 { margin-top: 26px; }
.md-block + .md-block h3 { margin-top: 22px; }
.md-block + .md-block h4,
.md-block + .md-block h5,
.md-block + .md-block h6 { margin-top: 18px; }

h1 { font-size: 2em; padding-bottom: 0.28em; border-bottom: 1px solid $BORDER$; }
h2 { font-size: 1.5em; padding-bottom: 0.24em; border-bottom: 1px solid $BORDER$; }
h3 { font-size: 1.25em; }
h4 { font-size: 1.08em; }
h5 { font-size: 0.96em; }
h6 { font-size: 0.88em; color: $MUTED$; }

@keyframes flashHeading {
  0%   { background-color: $FLASH$; border-radius: 4px; }
  100% { background-color: transparent; }
}
.heading-flash {
  animation: flashHeading 1.2s ease-out;
}

p { margin: 0 0 14px 0; }
a { color: $LINK$; text-decoration: none; text-underline-offset: 2px; }
a:hover { text-decoration: underline; }
strong { font-weight: 650; }
hr { border: 0; height: 1px; background: $BORDER$; margin: 28px 0; }

blockquote {
  margin: 16px 0;
  padding: 2px 0 2px 16px;
  border-left: 4px solid $BORDER$;
  color: $MUTED$;
}
blockquote > :last-child { margin-bottom: 0; }

/* GFM-Hinweisboxen ([!NOTE], [!TIP], [!IMPORTANT], [!WARNING], [!CAUTION]) */
.markdown-alert {
  margin: 16px 0;
  padding: 12px 16px;
  border-left: 4px solid $LINK$;
  border-radius: 0 6px 6px 0;
  background: $SUBTLE$;
  color: $FG$;
}
.markdown-alert > :last-child { margin-bottom: 0; }
.markdown-alert-title {
  font-weight: 650;
  margin: 0 0 6px 0;
  font-size: 0.95em;
}
.markdown-alert-note      { border-left-color: #2f81f7; }
.markdown-alert-note .markdown-alert-title      { color: #2f81f7; }
.markdown-alert-tip       { border-left-color: #2ea043; }
.markdown-alert-tip .markdown-alert-title       { color: #2ea043; }
.markdown-alert-important { border-left-color: #8957e5; }
.markdown-alert-important .markdown-alert-title { color: #8957e5; }
.markdown-alert-warning   { border-left-color: #d29922; }
.markdown-alert-warning .markdown-alert-title   { color: #d29922; }
.markdown-alert-caution   { border-left-color: #f85149; }
.markdown-alert-caution .markdown-alert-title   { color: #f85149; }

ul, ol { margin: 0 0 14px 0; padding-left: 1.75em; }
li { margin-top: 4px; }
li > p { margin-bottom: 8px; }
li::marker { color: $MUTED$; }
dl { margin: 0 0 14px 0; }
dt { font-weight: 650; margin-top: 10px; }
dd { margin: 4px 0 8px 1.5em; color: $MUTED$; }

input[type="checkbox"] {
  margin: 0 0.45em 0.12em 0;
  vertical-align: middle;
  accent-color: $LINK$;
}

code, samp {
  font-family: "JetBrains Mono", "Fira Code", "Source Code Pro", ui-monospace, monospace;
  font-size: 0.88em;
  background: $SUBTLE$;
  border: 1px solid $BORDER$;
  border-radius: 5px;
  padding: 0.14em 0.36em;
}
kbd {
  font-family: "JetBrains Mono", ui-monospace, monospace;
  font-size: 0.82em;
  background: $SUBTLE$;
  border: 1px solid $BORDER$;
  border-bottom-width: 2px;
  border-radius: 5px;
  padding: 0.12em 0.42em;
}

/* Codeblöcke mit Sprach-Label & Kopieren-Schaltfläche */
.code-block {
  position: relative;
  margin: 16px 0;
  border: 1px solid $BORDER$;
  border-radius: 8px;
  background: $CODEBG$;
  overflow: hidden;
}
.code-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 5px 10px 5px 14px;
  border-bottom: 1px solid $BORDER$;
  background: $SUBTLE$;
  font-size: 0.78em;
}
.code-lang {
  font-family: "JetBrains Mono", ui-monospace, monospace;
  color: $MUTED$;
  text-transform: lowercase;
  user-select: none;
}
.copy-btn {
  appearance: none;
  border: 1px solid $BORDER$;
  background: $BG$;
  color: $MUTED$;
  font: inherit;
  font-size: 12px;
  padding: 2px 9px;
  border-radius: 5px;
  cursor: pointer;
  transition: opacity 120ms ease, color 120ms ease, border-color 120ms ease;
}
.copy-btn:hover {
  color: $FG$;
  border-color: $MUTED$;
}
.copy-btn.copied {
  color: #2ea043;
  border-color: #2ea043;
}
.copy-btn.floating {
  position: absolute;
  top: 8px;
  right: 8px;
  opacity: 0;
}
.code-block:hover .copy-btn.floating {
  opacity: 1;
}
.code-block pre {
  margin: 0;
  padding: 14px 16px;
  overflow-x: auto;
  line-height: 1.5;
  font-size: 0.9em;
}
pre code {
  background: none;
  border: 0;
  padding: 0;
  font-size: 1em;
  color: $FG$;
}
pre code span { background: none !important; }

/* Tabellen: sauber scrollbar auf schmaler Spalte, volle Entfaltung bei Vollbreite */
.table-wrap {
  overflow-x: auto;
  max-width: 100%;
  margin: 18px 0;
  border-radius: 6px;
}
table {
  border-collapse: collapse;
  width: auto;
  min-width: 0;
  font-size: 0.94em;
  line-height: 1.45;
  font-variant-numeric: tabular-nums;
}
body.full-width table {
  max-width: none;
}
th, td {
  border: 1px solid $BORDER$;
  padding: 8px 13px;
}
th {
  font-weight: 650;
  background: $SUBTLE$;
}
tbody tr:nth-child(2n) td {
  background: rgba(127,127,127,0.035);
}
tbody tr:hover td {
  background: $ROW_HOVER$;
}

img {
  max-width: 100%;
  height: auto;
  border-radius: 6px;
}

/* Mathe-Ausdrücke */
.math-inline {
  font-family: "Cambria Math", "STIX Two Math", ui-monospace, monospace;
  font-size: 0.96em;
}
.math-display {
  display: block;
  overflow-x: auto;
  padding: 10px 14px;
  margin: 12px 0;
  background: $SUBTLE$;
  border-radius: 6px;
  font-family: "Cambria Math", "STIX Two Math", ui-monospace, monospace;
  text-align: center;
}

sup, sub { font-size: 0.75em; line-height: 0; }
sup { vertical-align: super; }
sub { vertical-align: sub; }

.footnotes-sep { margin-top: 36px; }
.footnote-definition {
  font-size: 0.92em;
  color: $MUTED$;
  margin-bottom: 8px;
}
.footnote-definition p { display: inline; margin: 0; }
.footnote-definition sup { color: $FG$; margin-right: 6px; font-weight: 600; }

@media print {
  :root, body.full-width { --content-max: 100%; }
  html, body { background: #ffffff !important; color: #000000 !important; }
  article#document { padding: 0; }
  .copy-btn { display: none !important; }
  a { color: #000000; text-decoration: underline; }
  pre, table, blockquote, .markdown-alert { break-inside: avoid; }
  h1, h2, h3, h4 { break-after: avoid; }
}
"#;
