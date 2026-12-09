//! View state: view modes, chrome, preview refresh, status bar, persistence.

use std::rc::Rc;
use std::time::Duration;

use gtk::glib::variant::ToVariant;
use gtk::prelude::*;
use gtk::{gio, glib};
use sourceview5::prelude::*;

use super::AppWindow;
use crate::markdown::{DocStats, PREVIEW_LIMIT_CHARS};
use crate::settings::ViewMode;

impl AppWindow {
    // --------------------------------------------------- View & full width

    pub(super) fn set_view_mode(self: &Rc<Self>, mode: ViewMode, persist: bool) {
        let previous = self.mode.replace(mode);
        // Read before the preview is hidden: the reader's top line becomes the editor's.
        let reader_line = (!previous.shows_editor() && mode.shows_editor())
            .then(|| self.preview.current_line())
            .flatten();
        if persist {
            self.settings.borrow_mut().view = mode;
        }
        self.editor_scroller.set_visible(mode.shows_editor());
        self.preview_scroller.set_visible(mode.shows_preview());
        if mode == ViewMode::Split {
            self.paned.set_position(self.saved_paned.get());
        }
        self.sync_mode_widgets(mode);
        self.update_chrome();
        if let Some(line) = reader_line.filter(|&l| l > 1) {
            self.scroll_editor_to_line(line);
        }
        if previous == ViewMode::Editor && mode.shows_preview() {
            self.refresh_preview();
            self.sync_preview_scroll_now();
            self.update_status();
        } else {
            self.schedule_preview();
        }
        self.retarget_search(mode);
        if mode.shows_editor() {
            self.view.grab_focus();
        } else {
            self.preview.widget().grab_focus();
        }
    }

    /// Header toggle buttons and the `view-mode` action state follow the mode.
    fn sync_mode_widgets(&self, mode: ViewMode) {
        self.syncing_widgets.set(true);
        for (button, m) in self.header.mode_buttons.iter().zip(ViewMode::ALL) {
            button.set_active(m == mode);
        }
        self.syncing_widgets.set(false);
        if let Some(action) = self
            .window
            .lookup_action("view-mode")
            .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
        {
            action.set_state(&mode.as_str().to_variant());
        }
    }

    fn scroll_editor_to_line(&self, line: usize) {
        let Some(iter) = self.buffer.iter_at_line(line as i32 - 1) else {
            return;
        };
        self.buffer.place_cursor(&iter);
        let (view, buffer) = (self.view.clone(), self.buffer.clone());
        glib::idle_add_local_once(move || {
            if let Some(mut iter) = buffer.iter_at_line(line as i32 - 1) {
                view.scroll_to_iter(&mut iter, 0.08, true, 0.0, 0.08);
            }
        });
    }

    /// An open search bar switches between editor search and preview search.
    fn retarget_search(&self, mode: ViewMode) {
        if !self.search.bar.is_visible() {
            return;
        }
        if mode.shows_editor() {
            self.preview.search_finish();
        } else {
            self.search.replace_row.set_visible(false);
            self.search.settings.set_search_text(Some(""));
        }
        self.apply_search_text();
    }

    pub(super) fn set_full_width(&self, full_width: bool) {
        self.preview.set_full_width(full_width);
        {
            let mut settings = self.settings.borrow_mut();
            settings.full_width = full_width;
            settings.save();
        }
        self.syncing_widgets.set(true);
        self.header.width_toggle.set_active(full_width);
        self.width_switch.borrow().set_active(full_width);
        self.syncing_widgets.set(false);
        self.update_status();
    }

    pub(super) fn update_chrome(&self) {
        let modified = self.buffer.is_modified();
        let name = self.suggested_name();
        let marker = if modified { " •" } else { "" };
        let title_str = format!("{name}{marker}");
        self.window.set_title(Some(&title_str));
        self.header.title.set_text(&title_str);

        let full_path = self.path.borrow().as_ref().map(|p| p.display().to_string());
        self.header.title.set_tooltip_text(full_path.as_deref());

        let mode = self.mode.get();
        let fullscreen = self.window.is_fullscreen();

        // Hide Save in pure viewer mode unless the buffer has unsaved edits.
        self.header
            .save_box
            .set_visible(mode.shows_editor() || modified);
        self.header.width_toggle.set_visible(mode.shows_preview());
        self.header.unfullscreen.set_visible(fullscreen);
        self.status.bar.set_visible(!fullscreen);
    }

    // ------------------------------------------------------------- Preview

    pub(super) fn schedule_preview(self: &Rc<Self>) {
        if self.preview_pending.replace(true) {
            return;
        }
        let s = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(16), move || {
            s.preview_pending.set(false);
            s.refresh_preview();
            s.update_status();
        });
    }

    pub(super) fn refresh_preview(&self) {
        let chars = self.buffer.char_count() as usize;
        if chars > PREVIEW_LIMIT_CHARS {
            self.header.toc_button.set_visible(false);
            if self.preview_scroller.is_visible() {
                self.preview.set_notice(
                    "Vorschau für sehr große Dokumente deaktiviert (über 3 Mio. Zeichen).",
                );
            }
            return;
        }

        let text = self.current_text();
        if self.preview_scroller.is_visible() {
            self.preview.set_markdown(&text);
        } else {
            self.preview.update_headings_only(&text);
        }
        let has_headings = !self.preview.headings().is_empty();
        self.header.toc_button.set_visible(has_headings);
    }

    // ------------------------------------------------------------- Status & persistence

    pub(super) fn after_zoom(&self) {
        self.preview.set_zoom(self.zoom.percent());
        self.update_status();
        let mut settings = self.settings.borrow_mut();
        settings.zoom = self.zoom.level();
        settings.save();
    }

    pub(super) fn flash_status(self: &Rc<Self>, message: &str) {
        *self.status_flash.borrow_mut() = Some(message.to_string());
        self.update_status();
        let s = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(2800), move || {
            *s.status_flash.borrow_mut() = None;
            s.update_status();
        });
    }

    pub(super) fn update_status(&self) {
        let left_text = if let Some(flash) = self.status_flash.borrow().as_ref() {
            flash.clone()
        } else {
            self.path
                .borrow()
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "Neues Dokument".to_string())
        };
        self.status.path.set_text(&left_text);

        let stats = DocStats::compute(&self.current_text());
        let zoom = self.zoom.percent();
        let read_str = if stats.words == 0 {
            "0 Wörter".to_string()
        } else {
            format!(
                "{} Wörter · ~{} Min. Lesezeit",
                stats.words, stats.reading_minutes
            )
        };
        let width_badge = if self.preview.is_full_width() && self.mode.get().shows_preview() {
            " · Volle Breite"
        } else {
            ""
        };
        self.status.stats.set_text(&format!(
            "{} Zeilen · {read_str} · {zoom} %{width_badge}",
            stats.lines
        ));
        self.zoom_button.borrow().set_label(&format!("{zoom} %"));
    }

    pub(super) fn show_error(&self, message: &str, detail: &str) {
        let dialog = gtk::AlertDialog::builder()
            .message(message)
            .detail(detail)
            .modal(true)
            .build();
        dialog.set_buttons(&["OK"]);
        dialog.show(Some(&self.window));
    }

    pub(super) fn persist(&self) {
        let mut settings = self.settings.borrow_mut();
        settings.zoom = self.zoom.level();
        settings.view = self.mode.get();
        settings.theme = self.theme_mode.get();
        settings.full_width = self.preview.is_full_width();
        if !self.window.is_fullscreen() && !self.window.is_maximized() {
            settings.width = self.window.width().max(480);
            settings.height = self.window.height().max(360);
        }
        if self.mode.get() == ViewMode::Split {
            settings.paned = self.paned.position().max(180);
        } else {
            settings.paned = self.saved_paned.get().max(180);
        }
        settings.save();
    }
}
