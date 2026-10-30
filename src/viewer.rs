//! Eine Vorschau, zwei Darstellungen – und beides erst, wenn man sie braucht.
//!
//! Der WebKit-Zweig kostet ~450 MB (eigener Prozess). Deshalb wird das Backend
//! erst gebaut, wenn die Vorschau zum ersten Mal sichtbar wird, und bei sehr
//! großen Dokumenten greift automatisch die native Darstellung.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;

use crate::htmlpreview::HtmlPreview;
use crate::preview::Preview;
use crate::settings::Renderer;

/// Ab dieser Größe ist die native Darstellung keine gute Idee: sie setzt pro
/// Zeile mehrere Text-Tags und wächst dadurch mit dem Dokument (gemessen:
/// 1,8 MB Markdown ≈ 1,3 GB RSS). WebKit bleibt dagegen bei ~390 MB.
const NATIVE_LIMIT_CHARS: usize = 100_000;

enum Inner {
    Web(Rc<HtmlPreview>),
    Native(Preview),
}

pub struct Viewer {
    kind: Renderer,
    container: gtk::Box,
    inner: RefCell<Option<Inner>>,
    /// Zuletzt gesetztes Markdown (wird beim Bauen des Backends angewendet).
    markdown: RefCell<String>,
    dark: Cell<bool>,
    palette: RefCell<(String, String)>,
    base_uri: RefCell<Option<String>>,
    zoom: Cell<i32>,
    /// CSS-Provider für den Zoom der nativen Darstellung.
    native_css: gtk::CssProvider,
}

impl Viewer {
    pub fn new(kind: Renderer, dark: bool) -> Self {
        let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
        container.set_hexpand(true);
        container.set_vexpand(true);

        let native_css = gtk::CssProvider::new();
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &native_css,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }

        let (background, foreground) = default_palette(dark);
        Viewer {
            kind,
            container,
            inner: RefCell::new(None),
            markdown: RefCell::new(String::new()),
            dark: Cell::new(dark),
            palette: RefCell::new((background.to_string(), foreground.to_string())),
            base_uri: RefCell::new(None),
            zoom: Cell::new(100),
            native_css,
        }
    }

    pub fn widget(&self) -> gtk::Widget {
        self.container.clone().upcast()
    }

    pub fn is_web(&self) -> bool {
        match &*self.inner.borrow() {
            Some(Inner::Web(_)) => true,
            Some(Inner::Native(_)) => false,
            None => self.kind == Renderer::Web,
        }
    }

    pub fn set_markdown(&self, markdown: &str) {
        *self.markdown.borrow_mut() = markdown.to_string();
        self.apply_markdown();
    }

    fn apply_markdown(&self) {
        // Wachsen über die Grenze hinaus: auf die native Darstellung wechseln.
        self.ensure();
        let markdown = self.markdown.borrow().clone();
        if markdown.is_empty() {
            return;
        }
        match &*self.inner.borrow() {
            Some(Inner::Web(web)) => web.set_markdown(&markdown),
            Some(Inner::Native(native)) => {
                native.fit_width();
                native.render_text(&markdown);
            }
            None => {}
        }
    }

    pub fn set_notice(&self, text: &str) {
        self.set_markdown(&format!("> {text}"));
    }

    pub fn set_theme(&self, dark: bool, background: Option<&str>, foreground: Option<&str>) {
        self.dark.set(dark);
        let (default_background, default_foreground) = default_palette(dark);
        let background = background.unwrap_or(default_background).to_string();
        let foreground = foreground.unwrap_or(default_foreground).to_string();
        *self.palette.borrow_mut() = (background.clone(), foreground.clone());

        match &*self.inner.borrow() {
            Some(Inner::Web(web)) => web.set_theme(dark, &background, &foreground),
            Some(Inner::Native(native)) => {
                native.set_palette(Some(&background), Some(&foreground), dark)
            }
            None => {}
        }
    }

    /// Basis-Pfad für relative Bilder (nur WebKit braucht das).
    pub fn set_base_uri(&self, uri: Option<String>) {
        *self.base_uri.borrow_mut() = uri.clone();
        if let Some(Inner::Web(web)) = &*self.inner.borrow() {
            web.set_base_uri(uri);
        }
    }

    /// Spaltenbreite: nativ wird gerechnet, WebKit macht das per CSS.
    pub fn fit_width(&self) {
        if let Some(Inner::Native(native)) = &*self.inner.borrow() {
            native.fit_width();
        }
    }

    /// Zoom: nativ über CSS, WebKit über seinen eigenen Zoom-Faktor.
    /// GPU-Beschleunigung (WebKit sofort, GTK-Renderer über den Neustart).
    pub fn set_gpu(&self, enabled: bool) {
        if let Some(Inner::Web(web)) = &*self.inner.borrow() {
            web.set_gpu(enabled);
        }
    }

    pub fn set_zoom(&self, percent: i32) {
        self.zoom.set(percent);
        match &*self.inner.borrow() {
            Some(Inner::Web(web)) => web.set_zoom(percent),
            Some(Inner::Native(_)) => self.apply_native_zoom(),
            None => {}
        }
    }

    pub fn scroll_fraction(&self, fraction: f64) {
        if let Some(Inner::Web(web)) = &*self.inner.borrow() {
            web.scroll_fraction(fraction);
        }
    }

    /// Hinweis für die Statusleiste, wenn wegen der Größe umgeschaltet wurde.
    pub fn used_fallback(&self) -> bool {
        self.kind == Renderer::Native && matches!(&*self.inner.borrow(), Some(Inner::Web(_)))
    }

    /// Welches Backend läuft gerade (für die Statusleiste/Diagnose)?
    pub fn backend_name(&self) -> &'static str {
        match &*self.inner.borrow() {
            Some(Inner::Web(_)) => "WebKit",
            Some(Inner::Native(_)) => "nativ",
            None => match self.kind {
                Renderer::Web => "WebKit (noch nicht gebaut)",
                Renderer::Native => "nativ (noch nicht gebaut)",
            },
        }
    }

    fn ensure(&self) {
        let length = self.markdown.borrow().chars().count();
        // Rückfall in beide Richtungen: WebKit ist Standard, und bei großen
        // Dokumenten gewinnt WebKit auch dann, wenn „nativ" eingestellt ist.
        let want_web = self.kind == Renderer::Web || length > NATIVE_LIMIT_CHARS;

        let matches = match &*self.inner.borrow() {
            Some(Inner::Web(_)) => want_web,
            Some(Inner::Native(_)) => !want_web,
            None => false,
        };
        if matches {
            return;
        }

        while let Some(child) = self.container.first_child() {
            self.container.remove(&child);
        }

        if want_web {
            let (background, foreground) = self.palette.borrow().clone();
            let web = HtmlPreview::create(
                self.dark.get(),
                &background,
                &foreground,
                self.base_uri.borrow().clone(),
            );
            web.set_theme(self.dark.get(), &background, &foreground);
            web.set_zoom(self.zoom.get());
            self.container.append(web.widget());
            *self.inner.borrow_mut() = Some(Inner::Web(web));
        } else {
            let native = Preview::new();
            let (background, foreground) = self.palette.borrow().clone();
            native.set_palette(Some(&background), Some(&foreground), self.dark.get());
            native.widget().add_css_class("zoom-preview");
            self.container.append(native.widget());
            self.apply_native_zoom();
            *self.inner.borrow_mut() = Some(Inner::Native(native));
        }
    }

    fn apply_native_zoom(&self) {
        let px = 16.0 * (self.zoom.get() as f64 / 100.0);
        let css = format!(
            "textview.zoom-preview, textview.zoom-preview text {{ font-size: {px:.2}px; }}"
        );
        self.native_css.load_from_string(&css);
    }
}

fn default_palette(dark: bool) -> (&'static str, &'static str) {
    if dark {
        ("#2e3436", "#d3d7cf")
    } else {
        ("#ffffff", "#1c1c1c")
    }
}
