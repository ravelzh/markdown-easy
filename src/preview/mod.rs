//! WebKitGTK 6.0 preview backend.
//!
//! Built lazily on first preview reveal so editor-only mode allocates no WebKit process.
//! Loads the HTML shell once and patches changed top-level blocks (`div.md-block`) via JS.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use webkit6::prelude::*;

use crate::link::DocTarget;
use crate::markdown::{Heading, extract_headings, render};

mod nav;
mod shell;
mod web;

use web::{WebConfig, WebInner};

type LinkCallback = Rc<RefCell<Option<Box<dyn Fn(DocTarget)>>>>;
type SearchCountCallback = Rc<RefCell<Option<Box<dyn Fn(Option<u32>)>>>>;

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
    on_open_link: LinkCallback,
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
            on_open_link: Rc::new(RefCell::new(None)),
            on_search_count: Rc::new(RefCell::new(None)),
        }
    }

    pub fn widget(&self) -> gtk::Widget {
        self.container.clone().upcast()
    }

    pub fn connect_open_link(&self, callback: impl Fn(DocTarget) + 'static) {
        *self.on_open_link.borrow_mut() = Some(Box::new(callback));
    }

    pub fn connect_search_count(&self, callback: impl Fn(Option<u32>) + 'static) {
        *self.on_search_count.borrow_mut() = Some(Box::new(callback));
    }

    pub fn headings(&self) -> Vec<Heading> {
        self.headings.borrow().clone()
    }

    pub fn set_markdown(&self, markdown: &str) {
        *self.markdown.borrow_mut() = markdown.to_string();
        let rendered = render(markdown, self.dark.get());
        *self.headings.borrow_mut() = rendered.headings;

        let inner = self.ensure();
        inner.apply_blocks(rendered.blocks);
    }

    /// Updates headings without initializing WebView or rendering HTML.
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
            // Re-highlight code blocks when switching between light and dark.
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

    /// Line-accurate scroll sync via `data-line` attributes.
    pub fn scroll_to_line(&self, line: f64, fraction_fallback: f64) {
        let Some(inner) = self.inner.borrow().clone() else {
            return;
        };
        inner.scroll_to_line(line.max(1.0), fraction_fallback.clamp(0.0, 1.0));
    }

    /// Last top visible source line in preview (for seamless switch to editor).
    pub fn current_line(&self) -> Option<usize> {
        let inner = self.inner.borrow();
        let view = &inner.as_ref()?.view;
        view.title()?.as_str().parse::<usize>().ok()
    }

    pub fn scroll_to_heading(&self, id: &str) {
        self.ensure().scroll_to_id(id);
    }

    // -------------------------------------------------------- Preview search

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

    // -------------------------------------------------------- Print / PDF

    pub fn print(&self, parent: &impl IsA<gtk::Window>) {
        let inner = self.ensure();
        if !self.markdown.borrow().is_empty() && !inner.has_pending_blocks() {
            // Ensure current document is rendered before printing.
            let rendered = render(&self.markdown.borrow(), self.dark.get());
            inner.apply_blocks(rendered.blocks);
        }
        let op = webkit6::PrintOperation::new(&inner.view);
        let _ = op.run_dialog(Some(parent));
    }

    pub fn is_initialized(&self) -> bool {
        self.inner.borrow().is_some()
    }

    // -------------------------------------------------------- Internal setup

    fn ensure(&self) -> Rc<WebInner> {
        if let Some(existing) = self.inner.borrow().clone() {
            return existing;
        }

        let (bg, fg) = self.palette.borrow().clone();
        let inner = WebInner::create(WebConfig {
            dark: self.dark.get(),
            background: &bg,
            foreground: &fg,
            base_uri: self.base_uri.borrow().clone(),
            full_width: self.full_width.get(),
            gpu: self.gpu.get(),
            zoom_percent: self.zoom.get(),
            on_open_link: self.on_open_link.clone(),
            on_search_count: self.on_search_count.clone(),
        });
        self.container.append(&inner.view);
        *self.inner.borrow_mut() = Some(inner.clone());
        inner
    }
}

fn default_palette(dark: bool) -> (&'static str, &'static str) {
    if dark {
        ("#1e2227", "#dcdfe4")
    } else {
        ("#ffffff", "#1f2328")
    }
}
