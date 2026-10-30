//! Eine Vorschau, zwei Darstellungen: WebKit (Standard, wie Apostrophe) oder
//! die native GTK-Darstellung (`renderer=native` in der Konfiguration).

use std::rc::Rc;

use gtk::prelude::*;

use crate::htmlpreview::HtmlPreview;
use crate::preview::Preview;
use crate::settings::Renderer;

pub enum Viewer {
    Web(Rc<HtmlPreview>),
    Native(Preview),
}

impl Viewer {
    pub fn new(kind: Renderer, dark: bool) -> Self {
        match kind {
            Renderer::Web => {
                let (background, foreground) = default_palette(dark);
                Viewer::Web(HtmlPreview::create(dark, background, foreground, None))
            }
            Renderer::Native => Viewer::Native(Preview::new()),
        }
    }

    pub fn widget(&self) -> gtk::Widget {
        match self {
            Viewer::Web(web) => web.widget().clone().upcast(),
            Viewer::Native(native) => native.widget().clone().upcast(),
        }
    }

    pub fn is_web(&self) -> bool {
        matches!(self, Viewer::Web(_))
    }

    pub fn set_markdown(&self, markdown: &str) {
        match self {
            Viewer::Web(web) => web.set_markdown(markdown),
            Viewer::Native(native) => native.render_text(markdown),
        }
    }

    pub fn set_notice(&self, text: &str) {
        match self {
            Viewer::Web(web) => web.set_markdown(&format!("> {text}")),
            Viewer::Native(native) => native.set_notice(text),
        }
    }

    pub fn set_theme(&self, dark: bool, background: Option<&str>, foreground: Option<&str>) {
        let (default_background, default_foreground) = default_palette(dark);
        match self {
            Viewer::Web(web) => web.set_theme(
                dark,
                background.unwrap_or(default_background),
                foreground.unwrap_or(default_foreground),
            ),
            Viewer::Native(native) => native.set_palette(background, foreground, dark),
        }
    }

    /// Basis-Pfad für relative Bilder (nur WebKit braucht das).
    pub fn set_base_uri(&self, uri: Option<String>) {
        if let Viewer::Web(web) = self {
            web.set_base_uri(uri);
        }
    }

    /// Spaltenbreite: nativ wird gerechnet, WebKit macht das per CSS.
    pub fn fit_width(&self) {
        if let Viewer::Native(native) = self {
            native.fit_width();
        }
    }

    /// Zoom: nativ über CSS-Tags, WebKit über seinen eigenen Zoom-Faktor.
    pub fn set_zoom(&self, percent: i32) {
        if let Viewer::Web(web) = self {
            web.set_zoom(percent);
        }
    }

    pub fn scroll_fraction(&self, fraction: f64) {
        if let Viewer::Web(web) = self {
            web.scroll_fraction(fraction);
        }
    }
}

fn default_palette(dark: bool) -> (&'static str, &'static str) {
    if dark {
        ("#2e3436", "#d3d7cf")
    } else {
        ("#ffffff", "#1c1c1c")
    }
}
