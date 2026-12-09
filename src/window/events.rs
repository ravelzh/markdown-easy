//! Event wiring: widget signals, keys, scroll sync, zoom wheel, drop, close.

use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};

use super::{AppWindow, header};
use crate::settings::{ThemeMode, ViewMode};
use crate::theme;

impl AppWindow {
    pub(super) fn wire_events(self: &Rc<Self>) {
        self.wire_buffer_events();
        self.wire_header_events();
        self.wire_window_events();
        self.wire_keys();
        self.wire_search_events();
        self.wire_scroll_sync();
        self.wire_zoom_wheel(&self.view);
        self.wire_zoom_wheel(&self.preview.widget());
        self.wire_drag_and_drop();
        self.wire_close();
    }

    fn wire_buffer_events(self: &Rc<Self>) {
        let s = self.clone();
        self.buffer.connect_changed(move |_| {
            s.edit_seq.set(s.edit_seq.get().wrapping_add(1));
            s.schedule_preview();
        });
        let s = self.clone();
        self.buffer
            .connect_modified_changed(move |_| s.update_chrome());
    }

    fn wire_header_events(self: &Rc<Self>) {
        for (button, mode) in self.header.mode_buttons.iter().zip(ViewMode::ALL) {
            let s = self.clone();
            button.connect_toggled(move |btn| {
                if !s.syncing_widgets.get() && btn.is_active() && s.mode.get() != mode {
                    s.set_view_mode(mode, true);
                }
            });
        }
        let s = self.clone();
        self.header.width_toggle.connect_toggled(move |btn| {
            if !s.syncing_widgets.get() {
                s.set_full_width(btn.is_active());
            }
        });
        let s = self.clone();
        self.header
            .open
            .popover
            .connect_show(move |_| s.refresh_open_popover());
        let s = self.clone();
        self.header
            .toc
            .popover
            .connect_show(move |_| s.refresh_toc_popover());
        for list in [&self.header.menu, &self.header.open] {
            let window = self.window.clone();
            let target = list.clone();
            list.popover
                .connect_show(move |_| header::fit_popover(&target, &window));
        }
    }

    fn wire_window_events(self: &Rc<Self>) {
        let s = self.clone();
        self.paned.connect_position_notify(move |paned| {
            if s.mode.get() == ViewMode::Split {
                s.saved_paned.set(paned.position().max(180));
            }
        });
        let s = self.clone();
        self.window
            .connect_fullscreened_notify(move |_| s.update_chrome());
        let s = self.clone();
        theme::watch(move || s.refresh_scheme());
        let s = self.clone();
        self.window.connect_map(move |_| {
            s.log_backends();
            if s.theme_mode.get() == ThemeMode::System {
                s.refresh_scheme();
            } else {
                s.verify_gtk_theme();
            }
        });
    }

    /// Capture phase, so navigation keys and Esc win over editor/WebView bindings.
    fn wire_keys(self: &Rc<Self>) {
        let key_ctl = gtk::EventControllerKey::new();
        key_ctl.set_propagation_phase(gtk::PropagationPhase::Capture);
        let s = self.clone();
        key_ctl.connect_key_pressed(move |_, key, _, state| {
            if s.handle_nav_key(key, state) || (key == gdk::Key::Escape && s.handle_escape()) {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        self.window.add_controller(key_ctl);
    }

    /// Esc closes search first; in fullscreen reader mode it leaves fullscreen.
    fn handle_escape(&self) -> bool {
        if self.search.bar.is_visible() {
            self.hide_search();
            true
        } else if self.window.is_fullscreen() && !self.mode.get().shows_editor() {
            self.window.unfullscreen();
            true
        } else {
            false
        }
    }

    // --------------------------------------------------- Scroll, zoom & drop

    /// Line-accurate scroll sync using the top visible editor line.
    pub(super) fn wire_scroll_sync(self: &Rc<Self>) {
        let s = self.clone();
        let editor_adj = self.editor_scroller.vadjustment();
        editor_adj.connect_value_changed(move |_| {
            if s.preview_scroller.is_visible() && s.editor_scroller.is_visible() {
                s.sync_preview_scroll_now();
            }
        });
    }

    pub(super) fn sync_preview_scroll_now(&self) {
        let adj = self.editor_scroller.vadjustment();
        let span = (adj.upper() - adj.page_size()).max(0.0);
        let fraction = if span > 0.0 {
            ((adj.value() - adj.lower()) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let vis = self.view.visible_rect();
        let (iter, line_y) = self.view.line_at_y(vis.y());
        let (_, line_h) = self.view.line_yrange(&iter);
        let sub = if line_h > 0 {
            ((vis.y() - line_y) as f64 / line_h as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let exact_line = iter.line() as f64 + 1.0 + sub;
        self.preview.scroll_to_line(exact_line, fraction);
    }

    pub(super) fn wire_zoom_wheel(self: &Rc<Self>, widget: &impl IsA<gtk::Widget>) {
        let controller = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        controller.set_propagation_phase(gtk::PropagationPhase::Capture);
        let s = self.clone();
        controller.connect_scroll(move |ctl, _dx, dy| {
            let control = ctl.current_event().is_some_and(|ev| {
                ev.modifier_state()
                    .contains(gdk::ModifierType::CONTROL_MASK)
            });
            if !control {
                return glib::Propagation::Proceed;
            }
            let changed = if dy < 0.0 {
                s.zoom.step(1)
            } else if dy > 0.0 {
                s.zoom.step(-1)
            } else {
                false
            };
            if changed {
                s.after_zoom();
            }
            glib::Propagation::Stop
        });
        widget.as_ref().add_controller(controller);
    }

    pub(super) fn wire_drag_and_drop(self: &Rc<Self>) {
        let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let s = self.clone();
        drop.connect_drop(move |_, value, _, _| {
            let Ok(list) = value.get::<gdk::FileList>() else {
                return false;
            };
            let Some(path) = list.files().into_iter().find_map(|f| f.path()) else {
                return false;
            };
            s.confirm_unsaved_then(move |w| w.load_path(path));
            true
        });
        self.window.add_controller(drop);
    }

    pub(super) fn wire_close(self: &Rc<Self>) {
        let s = self.clone();
        self.window.connect_close_request(move |_| {
            if !s.closing.get() && s.buffer.is_modified() {
                s.confirm_unsaved_then(|w| {
                    w.closing.set(true);
                    w.window.close();
                });
                return glib::Propagation::Stop;
            }
            s.watcher.clear();
            s.persist();
            glib::Propagation::Proceed
        });
    }
}
