//! Window actions (`win.*`). Accelerators are registered in `main.rs`.

use std::rc::Rc;

use gtk::glib::variant::ToVariant;
use gtk::prelude::*;
use gtk::{gio, glib};

use super::AppWindow;
use crate::settings::{ThemeMode, ViewMode};

type Handler = fn(&Rc<AppWindow>);

/// Parameterless actions: one row per action.
const ACTIONS: &[(&str, Handler)] = &[
    ("new", |s| s.new_document()),
    ("open", |s| s.open_dialog()),
    ("save", |s| s.save(false, None)),
    ("save-as", |s| s.save(true, None)),
    ("print", |s| s.preview.print(&s.window)),
    ("zoom-in", |s| s.zoom_by(1)),
    ("zoom-out", |s| s.zoom_by(-1)),
    ("zoom-reset", |s| {
        if s.zoom.reset() {
            s.after_zoom();
        }
    }),
    ("view-editor", |s| s.set_view_mode(ViewMode::Editor, true)),
    ("view-split", |s| s.set_view_mode(ViewMode::Split, true)),
    ("view-viewer", |s| s.set_view_mode(ViewMode::Viewer, true)),
    ("toggle-width", |s| {
        s.set_full_width(!s.preview.is_full_width())
    }),
    ("toc", |s| {
        if s.header.toc_button.is_visible() {
            s.header.toc_button.popup();
        }
    }),
    ("theme-cycle", |s| {
        s.set_theme_mode(next_theme(s.theme_mode.get()))
    }),
    ("find", |s| s.show_search(false)),
    ("find-replace", |s| s.show_search(true)),
    ("search-next", |s| s.find_step(true)),
    ("search-prev", |s| s.find_step(false)),
    ("search-close", |s| s.hide_search()),
    ("replace", |s| s.replace_current()),
    ("replace-all", |s| s.replace_all()),
    ("toggle-fullscreen", |s| {
        if s.window.is_fullscreen() {
            s.window.unfullscreen();
        } else {
            s.window.fullscreen();
        }
    }),
    ("menu", |s| s.header.menu_button.popup()),
    ("quit", |s| s.window.close()),
];

impl AppWindow {
    pub(super) fn wire_actions(self: &Rc<Self>) {
        for &(name, handler) in ACTIONS {
            self.add_simple_action(name, handler);
        }
        self.wire_view_mode_action();
    }

    /// Stateful `win.view-mode(s)`; without parameter it cycles (F9).
    fn wire_view_mode_action(self: &Rc<Self>) {
        let action = gio::SimpleAction::new_stateful(
            "view-mode",
            Some(glib::VariantTy::STRING),
            &self.mode.get().as_str().to_variant(),
        );
        let s = self.clone();
        action.connect_activate(move |action, parameter| {
            let mode = match parameter.and_then(|v| v.get::<String>()) {
                Some(val) => match ViewMode::parse(&val) {
                    Some(mode) => mode,
                    None => return,
                },
                None => s.mode.get().next(),
            };
            action.set_state(&mode.as_str().to_variant());
            s.set_view_mode(mode, true);
        });
        self.window.add_action(&action);
    }

    pub(super) fn add_simple_action(
        self: &Rc<Self>,
        name: &str,
        handler: impl Fn(&Rc<Self>) + 'static,
    ) {
        let action = gio::SimpleAction::new(name, None);
        let s = self.clone();
        action.connect_activate(move |_, _| handler(&s));
        self.window.add_action(&action);
    }

    fn zoom_by(&self, steps: i32) {
        if self.zoom.step(steps) {
            self.after_zoom();
        }
    }
}

fn next_theme(mode: ThemeMode) -> ThemeMode {
    match mode {
        ThemeMode::System => ThemeMode::Dark,
        ThemeMode::Dark => ThemeMode::Light,
        ThemeMode::Light => ThemeMode::System,
    }
}
