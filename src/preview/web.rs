//! Lazily created WebKit view: settings, signal wiring and JS bridge.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use webkit6::prelude::*;

use super::nav::decide_policy;
use super::shell::{shell_html, style};
use super::{LinkCallback, SearchCountCallback};
use crate::markdown::BlockHtml;

/// Initial state for [`WebInner::create`].
pub(super) struct WebConfig<'a> {
    pub dark: bool,
    pub background: &'a str,
    pub foreground: &'a str,
    pub base_uri: Option<String>,
    pub full_width: bool,
    pub gpu: bool,
    pub zoom_percent: i32,
    pub on_open_link: LinkCallback,
    pub on_search_count: SearchCountCallback,
}

/// WebView plus state queued until the shell page has finished loading.
pub(super) struct WebInner {
    pub view: webkit6::WebView,
    settings: webkit6::Settings,
    pub ready: Cell<bool>,
    pending_blocks: RefCell<Option<Vec<BlockHtml>>>,
    pending_style: RefCell<Option<String>>,
    pending_base: RefCell<Option<String>>,
    pending_anchor: RefCell<Option<String>>,
    pending_scroll: Cell<Option<(f64, f64)>>,
    pending_full_width: Cell<bool>,
}

impl WebInner {
    pub fn create(cfg: WebConfig<'_>) -> Rc<Self> {
        let view = webkit6::WebView::new();
        let settings = new_settings(cfg.gpu);
        view.set_settings(&settings);
        configure_view(&view, cfg.zoom_percent, cfg.background);
        wire_find_controller(&view, cfg.on_search_count);

        let inner = Rc::new(WebInner {
            view,
            settings,
            ready: Cell::new(false),
            pending_blocks: RefCell::new(None),
            pending_style: RefCell::new(None),
            pending_base: RefCell::new(cfg.base_uri.clone()),
            pending_anchor: RefCell::new(None),
            pending_scroll: Cell::new(None),
            pending_full_width: Cell::new(cfg.full_width),
        });

        let weak = Rc::downgrade(&inner);
        inner.view.connect_load_changed(move |_, event| {
            if event == webkit6::LoadEvent::Finished
                && let Some(inner) = weak.upgrade()
            {
                inner.flush_pending();
            }
        });
        let on_open_link = cfg.on_open_link;
        inner.view.connect_decide_policy(move |_, decision, kind| {
            decide_policy(decision, kind, &on_open_link)
        });

        let shell = shell_html(
            &style(cfg.dark, cfg.background, cfg.foreground),
            cfg.base_uri.as_deref().unwrap_or("file:///"),
            cfg.full_width,
        );
        inner.view.load_html(&shell, Some("file:///"));
        inner
    }

    /// Applies everything queued before the shell finished loading.
    fn flush_pending(&self) {
        self.ready.set(true);
        if let Some(css) = self.pending_style.borrow_mut().take() {
            self.eval_set_style(&css);
        }
        if let Some(base) = self.pending_base.borrow_mut().take() {
            self.eval_set_base(&base);
        }
        self.apply_full_width_js(self.pending_full_width.get());
        if let Some(blocks) = self.pending_blocks.borrow_mut().take() {
            self.send_patch(&blocks);
        }
        if let Some((line, frac)) = self.pending_scroll.take() {
            self.eval_scroll_line(line, frac);
        }
        if let Some(anchor) = self.pending_anchor.borrow_mut().take() {
            self.eval_scroll_id(&anchor);
        }
    }

    pub fn set_theme(&self, dark: bool, background: &str, foreground: &str) {
        if let Ok(color) = gtk::gdk::RGBA::parse(background) {
            self.view.set_background_color(&color);
        }
        let css = style(dark, background, foreground);
        if self.ready.get() {
            self.eval_set_style(&css);
        } else {
            *self.pending_style.borrow_mut() = Some(css);
        }
    }

    pub fn set_base_uri(&self, base_uri: Option<String>) {
        let base = base_uri.unwrap_or_else(|| "file:///".to_string());
        if self.ready.get() {
            self.eval_set_base(&base);
        } else {
            *self.pending_base.borrow_mut() = Some(base);
        }
    }

    pub fn set_full_width(&self, full_width: bool) {
        self.pending_full_width.set(full_width);
        if self.ready.get() {
            self.apply_full_width_js(full_width);
        }
    }

    pub fn set_gpu(&self, enabled: bool) {
        self.settings
            .set_hardware_acceleration_policy(acceleration_policy(enabled));
    }

    pub fn scroll_to_line(&self, line: f64, fraction: f64) {
        if self.ready.get() {
            self.eval_scroll_line(line, fraction);
        } else {
            self.pending_scroll.set(Some((line, fraction)));
        }
    }

    pub fn scroll_to_id(&self, id: &str) {
        if self.ready.get() {
            self.eval_scroll_id(id);
        } else {
            *self.pending_anchor.borrow_mut() = Some(id.to_string());
        }
    }

    pub fn has_pending_blocks(&self) -> bool {
        self.pending_blocks.borrow().is_some()
    }

    pub fn apply_blocks(&self, blocks: Vec<BlockHtml>) {
        if self.ready.get() {
            self.send_patch(&blocks);
        } else {
            *self.pending_blocks.borrow_mut() = Some(blocks);
        }
    }

    fn apply_full_width_js(&self, full_width: bool) {
        let flag = if full_width { "true" } else { "false" };
        self.eval(&format!("window.__setFullWidth({flag});"));
    }

    fn eval_set_style(&self, css: &str) {
        let payload = serde_json::to_string(css).unwrap_or_default();
        self.eval(&format!("window.__setStyle({payload});"));
    }

    fn eval_set_base(&self, base: &str) {
        let payload = serde_json::to_string(base).unwrap_or_default();
        self.eval(&format!("document.querySelector('base').href = {payload};"));
    }

    fn eval_scroll_line(&self, line: f64, fraction: f64) {
        self.eval(&format!("window.__scrollToLine({line:.3}, {fraction:.5});"));
    }

    fn eval_scroll_id(&self, id: &str) {
        let payload = serde_json::to_string(id).unwrap_or_default();
        self.eval(&format!("window.__scrollToId({payload});"));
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

fn acceleration_policy(gpu: bool) -> webkit6::HardwareAccelerationPolicy {
    if gpu {
        webkit6::HardwareAccelerationPolicy::Always
    } else {
        webkit6::HardwareAccelerationPolicy::Never
    }
}

fn new_settings(gpu: bool) -> webkit6::Settings {
    let settings = webkit6::Settings::new();
    settings.set_hardware_acceleration_policy(acceleration_policy(gpu));
    settings.set_enable_media(false);
    settings.set_enable_webaudio(false);
    settings.set_enable_webgl(false);
    settings.set_enable_back_forward_navigation_gestures(false);
    settings
}

fn configure_view(view: &webkit6::WebView, zoom_percent: i32, background: &str) {
    if let Some(context) = view.context() {
        context.set_cache_model(webkit6::CacheModel::DocumentViewer);
    }
    view.set_hexpand(true);
    view.set_vexpand(true);
    view.set_zoom_level(zoom_percent as f64 / 100.0);
    if let Ok(color) = gtk::gdk::RGBA::parse(background) {
        view.set_background_color(&color);
    }
}

fn wire_find_controller(view: &webkit6::WebView, on_search_count: SearchCountCallback) {
    let Some(finder) = view.find_controller() else {
        return;
    };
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
