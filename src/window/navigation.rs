//! Link navigation: follow links, back/forward, restore reading position.
//!
//! Shortcuts follow the GNOME HIG keyboard reference: Alt+← back, Alt+→ forward,
//! Alt+Home "navigates to the starting location". Mouse side buttons and
//! XF86Back/Forward are additional. Plain arrow keys stay reserved for the cursor.

use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};

use super::AppWindow;
use crate::link::DocTarget;
use crate::markdown::{extract_headings, slugify};

impl AppWindow {
    pub(super) fn wire_navigation(self: &Rc<Self>) {
        // Bind the index first: `go_to` may borrow the history mutably right away.
        self.add_simple_action("go-back", |s| {
            let target = s.history.borrow().back_index();
            target.inspect(|&i| s.go_to(i));
        });
        self.add_simple_action("go-forward", |s| {
            let target = s.history.borrow().forward_index();
            target.inspect(|&i| s.go_to(i));
        });
        self.add_simple_action("go-start", |s| s.go_to(0));
        // Trail entries: `win.go-to(u32 index)`.
        let go_to = gio::SimpleAction::new("go-to", Some(glib::VariantTy::UINT32));
        let s = self.clone();
        go_to.connect_activate(move |_, param| {
            if let Some(index) = param.and_then(|p| p.get::<u32>()) {
                s.go_to(index as usize);
            }
        });
        self.window.add_action(&go_to);

        let s = self.clone();
        self.preview
            .connect_open_link(move |target| s.follow_link(target));
        self.wire_mouse_nav();
        self.refresh_trail();
    }

    /// Mouse side buttons (8 = back, 9 = forward), captured before the WebView.
    fn wire_mouse_nav(self: &Rc<Self>) {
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
    }

    /// Keyboard shortcuts; consumed only when the action leads somewhere, so editor
    /// and WebView bindings keep working otherwise.
    pub(super) fn handle_nav_key(self: &Rc<Self>, key: gdk::Key, state: gdk::ModifierType) -> bool {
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
        let enabled = self
            .window
            .lookup_action(action)
            .is_some_and(|a| a.is_enabled());
        if enabled {
            self.activate_nav(action);
        }
        enabled
    }

    fn activate_nav(&self, action: &str) {
        gtk::prelude::ActionGroupExt::activate_action(&self.window, action, None);
    }

    /// A link in the preview was clicked.
    fn follow_link(self: &Rc<Self>, target: DocTarget) {
        let DocTarget { path, fragment } = target;
        if self.path.borrow().as_deref() == Some(path.as_path()) {
            self.cancel_pending_load();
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
                // Already here: drop a slower load of another entry that is still running.
                self.cancel_pending_load();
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

    /// Enables back/forward/start only when they lead somewhere (greys out buttons and menu rows).
    pub(super) fn sync_nav_actions(&self) {
        let (back, forward, start) = {
            let history = self.history.borrow();
            let current = history.current_index();
            (
                history.back_index().is_some(),
                history.forward_index().is_some(),
                current.is_some_and(|c| c > 0),
            )
        };
        self.set_action_enabled("go-back", back);
        self.set_action_enabled("go-forward", forward);
        self.set_action_enabled("go-start", start);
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
        // From the buffer, not the preview: the preview skips very large documents.
        let headings = extract_headings(&self.current_text());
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
        if self.status.bar.is_visible() {
            self.flash_status(message);
        } else {
            self.show_error(message, "");
        }
    }
}
