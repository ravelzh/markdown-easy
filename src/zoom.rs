//! Zoom für Editor und Vorschau.
//!
//! Warum so: `GtkSourceView` hat keinen eigenen Zoom. Der einzige Weg, der
//! Schrift *und* Zeilenumbruch *und* die Vorschau konsistent skaliert, ist
//! `font-size` per CSS-Provider je Widget. Ein Provider pro View mit eigener
//! Klasse verhindert, dass beide Views sich gegenseitig überschreiben.

use std::cell::{Cell, RefCell};

use gtk::prelude::*;

/// Stufen wie im Browser: 50 % … 320 %, 100 % ist Standard.
pub const STEPS: [f64; 15] = [
    0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.25, 1.4, 1.6, 1.8, 2.0, 2.4, 2.8, 3.2,
];
pub const DEFAULT_LEVEL: usize = 5;

struct Target {
    provider: gtk::CssProvider,
    class: String,
    base_px: f64,
}

pub struct Zoom {
    level: Cell<usize>,
    targets: RefCell<Vec<Target>>,
}

impl Zoom {
    pub fn new(level: usize) -> Self {
        Zoom {
            level: Cell::new(level.min(STEPS.len() - 1)),
            targets: RefCell::new(Vec::new()),
        }
    }

    /// Hängt ein Widget (TextView) an den Zoom. `base_px` ist die Größe bei 100 %.
    pub fn attach(&self, widget: &impl IsA<gtk::Widget>, class: &str, base_px: f64) {
        widget.as_ref().add_css_class(class);

        let provider = gtk::CssProvider::new();
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }

        self.targets.borrow_mut().push(Target {
            provider,
            class: class.to_string(),
            base_px,
        });
        self.apply();
    }

    pub fn level(&self) -> usize {
        self.level.get()
    }

    pub fn percent(&self) -> i32 {
        (STEPS[self.level.get()] * 100.0).round() as i32
    }

    /// Gibt `true` zurück, wenn sich die Stufe tatsächlich geändert hat.
    pub fn step(&self, delta: i32) -> bool {
        let next = (self.level.get() as i32 + delta).clamp(0, STEPS.len() as i32 - 1) as usize;
        if next == self.level.get() {
            return false;
        }
        self.level.set(next);
        self.apply();
        true
    }

    pub fn reset(&self) -> bool {
        if self.level.get() == DEFAULT_LEVEL {
            return false;
        }
        self.level.set(DEFAULT_LEVEL);
        self.apply();
        true
    }

    fn apply(&self) {
        let scale = STEPS[self.level.get()];
        for target in self.targets.borrow().iter() {
            let px = target.base_px * scale;
            let css = format!(
                "textview.{cls}, textview.{cls} text {{ font-size: {px:.2}px; }}",
                cls = target.class,
                px = px
            );
            target.provider.load_from_string(&css);
        }
    }
}
