//! Link navigation: trail bar (pathbar of followed links), back/forward, position restore.
//!
//! UX rules (GNOME HIG / browser conventions):
//! - The bar only appears once a link was followed (progressive disclosure).
//! - Entries ahead of the current one stay visible but dimmed (Nautilus pathbar).
//! - Back/forward: buttons, Alt+←/→, mouse side buttons, XF86Back/Forward; Alt+Home = start.
//!   Plain arrow keys stay reserved for cursor movement and scrolling.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib, pango};

use super::AppWindow;
use crate::history::Entry;
use crate::link::DocTarget;
use crate::markdown::slugify;

pub(super) struct TrailBar {
    pub(super) root: gtk::Box,
    scroller: gtk::ScrolledWindow,
    crumbs: gtk::Box,
}

impl TrailBar {
    pub(super) fn new() -> Self {
        let back = gtk::Button::builder()
            .icon_name("go-previous-symbolic")
            .tooltip_text("Zurück (Alt+←)")
            .action_name("win.go-back")
            .build();
        let forward = gtk::Button::builder()
            .icon_name("go-next-symbolic")
            .tooltip_text("Vor (Alt+→)")
            .action_name("win.go-forward")
            .build();
        let nav = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        nav.add_css_class("linked");
        nav.append(&back);
        nav.append(&forward);

        let crumbs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .hexpand(true)
            .child(&crumbs)
            .build();

        let root = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        root.add_css_class("trail-bar");
        root.set_visible(false);
        root.append(&nav);
        root.append(&scroller);

        TrailBar {
            root,
            scroller,
            crumbs,
        }
    }
}

impl AppWindow {
    pub(super) fn wire_navigation(self: &Rc<Self>) {
        // Bind the index first: `go_to` may borrow the history mutably right away.
        self.add_simple_action("go-back", |s| {
            let target = s.history.borrow().back_index();
            if let Some(index) = target {
                s.go_to(index);
            }
        });
        self.add_simple_action("go-forward", |s| {
            let target = s.history.borrow().forward_index();
            if let Some(index) = target {
                s.go_to(index);
            }
        });
        self.add_simple_action("go-start", |s| s.go_to(0));

        let s = self.clone();
        self.preview
            .connect_open_link(move |target| s.follow_link(target));

        // Mouse side buttons (8 = back, 9 = forward), also over the WebView.
        let gesture = gtk::GestureClick::new();
        gesture.set_button(0);
        gesture.set_propagation_phase(gtk::PropagationPhase::Capture);
        let s = self.clone();
        gesture.connect_pressed(move |g, _, _, _| {
            let action = match g.current_button() {
                8 => "go-back",
                9 => "go-forward",
                _ => return,
            };
            g.set_state(gtk::EventSequenceState::Claimed);
            s.activate_nav(action);
        });
        self.window.add_controller(gesture);

        self.refresh_trail();
    }

    /// Keyboard shortcuts; only consumed while a trail exists so editor bindings stay intact.
    pub(super) fn handle_nav_key(self: &Rc<Self>, key: gdk::Key, state: gdk::ModifierType) -> bool {
        if self.history.borrow().entries().len() < 2 {
            return false;
        }
        let mods = state
            & (gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::SHIFT_MASK
                | gdk::ModifierType::ALT_MASK
                | gdk::ModifierType::SUPER_MASK);
        let alt = mods == gdk::ModifierType::ALT_MASK;
        let action = match key {
            gdk::Key::Left | gdk::Key::KP_Left if alt => "go-back",
            gdk::Key::Right | gdk::Key::KP_Right if alt => "go-forward",
            gdk::Key::Home | gdk::Key::KP_Home if alt => "go-start",
            gdk::Key::Back if mods.is_empty() => "go-back",
            gdk::Key::Forward if mods.is_empty() => "go-forward",
            _ => return false,
        };
        self.activate_nav(action);
        true
    }

    fn activate_nav(&self, action: &str) {
        gtk::prelude::ActionGroupExt::activate_action(&self.window, action, None);
    }

    /// A link in the preview was clicked.
    fn follow_link(self: &Rc<Self>, target: DocTarget) {
        let DocTarget { path, fragment } = target;
        if self.path.borrow().as_deref() == Some(path.as_path()) {
            if let Some(fragment) = fragment {
                self.reveal_fragment(&fragment);
            }
            return;
        }
        if !path.is_file() {
            self.notify(&format!(
                "Verlinkte Datei nicht gefunden: {}",
                path.display()
            ));
            return;
        }
        self.confirm_unsaved_then(move |w| {
            w.remember_position();
            w.load(path.clone(), move |w| {
                w.history.borrow_mut().follow(path);
                w.refresh_trail();
                match fragment {
                    Some(fragment) => w.reveal_fragment(&fragment),
                    None => w.reveal_line(1),
                }
            });
        });
    }

    /// Jumps to a trail entry (back, forward, or a crumb click).
    fn go_to(self: &Rc<Self>, index: usize) {
        let path = {
            let history = self.history.borrow();
            if history.current_index() == Some(index) {
                return;
            }
            match history.get(index) {
                Some(entry) => entry.path.clone(),
                None => return,
            }
        };
        self.confirm_unsaved_then(move |w| {
            w.remember_position();
            w.load(path.clone(), move |w| {
                let line = {
                    let mut history = w.history.borrow_mut();
                    // Guard against a trail that changed while a dialog was open.
                    let target = match history.get(index) {
                        Some(entry) if entry.path == path => index,
                        _ => history.follow(path),
                    };
                    history.go(target);
                    history.get(target).map_or(1, |e| e.line)
                };
                w.refresh_trail();
                w.reveal_line(line);
            });
        });
    }

    pub(super) fn refresh_trail(self: &Rc<Self>) {
        let history = self.history.borrow();
        let entries = history.entries();
        let current = history.current_index();

        self.set_action_enabled("go-back", history.back_index().is_some());
        self.set_action_enabled("go-forward", history.forward_index().is_some());
        self.set_action_enabled("go-start", current.is_some_and(|c| c > 0));
        self.trail.root.set_visible(entries.len() > 1);

        let crumbs = &self.trail.crumbs;
        while let Some(child) = crumbs.first_child() {
            crumbs.remove(&child);
        }

        let mut current_button = None;
        for (index, entry) in entries.iter().enumerate() {
            if index > 0 {
                let sep = gtk::Image::from_icon_name("pan-end-symbolic");
                sep.add_css_class("trail-sep");
                crumbs.append(&sep);
            }
            let button = self.crumb_button(entries, index, entry, current);
            if Some(index) == current {
                current_button = Some(button.clone());
            }
            crumbs.append(&button);
        }

        // Keep the current crumb in view once the bar is laid out.
        if let Some(button) = current_button {
            let scroller = self.trail.scroller.clone();
            let crumbs = crumbs.clone();
            glib::idle_add_local_once(move || {
                if let Some(bounds) = button.compute_bounds(&crumbs) {
                    let x = f64::from(bounds.x());
                    scroller
                        .hadjustment()
                        .clamp_page(x, x + f64::from(bounds.width()));
                }
            });
        }
    }

    fn crumb_button(
        self: &Rc<Self>,
        entries: &[Entry],
        index: usize,
        entry: &Entry,
        current: Option<usize>,
    ) -> gtk::Button {
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        if index == 0 {
            content.append(&gtk::Image::from_icon_name("go-home-symbolic"));
        }
        let label = gtk::Label::new(Some(&crumb_label(entries, &entry.path)));
        label.set_ellipsize(pango::EllipsizeMode::Middle);
        label.set_max_width_chars(32);
        content.append(&label);

        let full = entry.path.display().to_string();
        let tooltip = if index == 0 {
            format!("Einstieg: {full}")
        } else {
            full
        };
        let button = gtk::Button::builder()
            .child(&content)
            .has_frame(false)
            .tooltip_text(tooltip)
            .build();
        button.add_css_class("crumb");
        match current {
            Some(c) if index == c => button.add_css_class("trail-current"),
            Some(c) if index > c => button.add_css_class("trail-ahead"),
            _ => {}
        }
        let s = self.clone();
        button.connect_clicked(move |_| s.go_to(index));
        button
    }

    fn set_action_enabled(&self, name: &str, enabled: bool) {
        if let Some(action) = self
            .window
            .lookup_action(name)
            .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
        {
            action.set_enabled(enabled);
        }
    }

    /// Stores the reading position of the document being left.
    fn remember_position(&self) {
        let line = if self.mode.get().shows_editor() {
            let (iter, _) = self.view.line_at_y(self.view.visible_rect().y());
            Some(iter.line() as usize + 1)
        } else {
            self.preview.current_line()
        };
        if let Some(line) = line {
            self.history.borrow_mut().set_current_line(line);
        }
    }

    /// Scrolls editor and preview so `line` (1-based) is at the top.
    fn reveal_line(&self, line: usize) {
        self.refresh_preview();
        let zero_based = line.max(1) as i32 - 1;
        if let Some(iter) = self.buffer.iter_at_line(zero_based) {
            self.buffer.place_cursor(&iter);
        }
        if self.mode.get().shows_editor() {
            let view = self.view.clone();
            let buffer = self.buffer.clone();
            glib::idle_add_local_once(move || {
                if let Some(mut iter) = buffer.iter_at_line(zero_based) {
                    view.scroll_to_iter(&mut iter, 0.0, true, 0.0, 0.0);
                }
            });
        }
        if self.mode.get().shows_preview() {
            let fallback = if line <= 1 { 0.0 } else { 0.5 };
            self.preview.scroll_to_line(line as f64, fallback);
        }
    }

    /// Jumps to `#fragment`: heading id first, then GitHub-style slug, then raw HTML id.
    fn reveal_fragment(&self, fragment: &str) {
        self.refresh_preview();
        let slug = slugify(fragment);
        let headings = self.preview.headings();
        let heading = headings
            .iter()
            .find(|h| h.id == fragment)
            .or_else(|| headings.iter().find(|h| h.id == slug));
        match heading {
            Some(h) => self.jump_to_heading(&h.id, h.line),
            None => self.preview.scroll_to_heading(fragment),
        }
    }

    /// Non-blocking hint in the status bar; falls back to a dialog when it is hidden.
    fn notify(self: &Rc<Self>, message: &str) {
        if self.statusbar.is_visible() {
            self.flash_status(message);
        } else {
            self.show_error(message, "");
        }
    }
}

/// File name, or `parent/name` when another trail entry shares the file name.
fn crumb_label(entries: &[Entry], path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    let ambiguous = entries
        .iter()
        .filter(|e| e.path.file_name() == Some(name))
        .count()
        > 1;
    let shown: PathBuf = match (ambiguous, path.parent().and_then(Path::file_name)) {
        (true, Some(parent)) => Path::new(parent).join(name),
        _ => PathBuf::from(name),
    };
    shown.display().to_string()
}
