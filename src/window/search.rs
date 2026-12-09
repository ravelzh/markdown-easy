//! Search & replace across editor (GtkSourceView) and preview (WebKit).

use std::rc::Rc;

use gtk::prelude::*;
use sourceview5::prelude::*;

use super::AppWindow;
use crate::settings::ViewMode;

impl AppWindow {
    // ----------------------------------------------------- Search & replace

    pub(super) fn show_search(self: &Rc<Self>, with_replace: bool) {
        // Replace mutates source -> switch to split view if needed.
        if with_replace && !self.mode.get().shows_editor() {
            self.set_view_mode(ViewMode::Split, false);
        }

        self.search.bar.set_visible(true);
        self.search
            .replace_row
            .set_visible(with_replace && self.mode.get().shows_editor());
        self.syncing_widgets.set(true);
        self.header.search_toggle.set_active(true);
        self.syncing_widgets.set(false);
        self.search.entry.grab_focus();

        if self.search.entry.text().is_empty() && self.mode.get().shows_editor() {
            let selection = self
                .buffer
                .selection_bounds()
                .map(|(start, end)| self.buffer.text(&start, &end, true).to_string());
            if let Some(sel) = selection.filter(|s| !s.is_empty() && !s.contains('\n')) {
                self.search.entry.set_text(&sel);
            }
        }
        self.apply_search_text();
    }

    pub(super) fn hide_search(&self) {
        self.search.bar.set_visible(false);
        self.syncing_widgets.set(true);
        self.header.search_toggle.set_active(false);
        self.syncing_widgets.set(false);
        self.search.settings.set_search_text(Some(""));
        self.preview.search_finish();
        self.search.match_label.set_text("");

        if self.mode.get().shows_editor() {
            self.view.grab_focus();
        } else {
            self.preview.widget().grab_focus();
        }
    }

    pub(super) fn apply_search_text(&self) {
        let query = self.search.entry.text().to_string();
        if self.mode.get().shows_editor() {
            self.search.settings.set_search_text(Some(query.as_str()));
            self.update_editor_match_label();
            if !query.is_empty() {
                self.find_step(true);
            }
        } else {
            self.preview
                .search(&query, self.search.case_toggle.is_active());
        }
    }

    pub(super) fn update_editor_match_label(&self) {
        let query = self
            .search
            .settings
            .search_text()
            .map(|s| s.to_string())
            .unwrap_or_default();
        if query.is_empty() {
            self.set_match_count_text(None);
        } else {
            let count = self.search.context.occurrences_count();
            self.set_match_count_text((count >= 0).then_some(count));
        }
    }

    pub(super) fn set_match_count_text(&self, count: Option<i32>) {
        let label = match count {
            None => String::new(),
            Some(0) => "keine Treffer".to_string(),
            Some(1) => "1 Treffer".to_string(),
            Some(n) => format!("{n} Treffer"),
        };
        self.search.match_label.set_text(&label);
    }

    pub(super) fn find_step(&self, forward: bool) {
        if !self.mode.get().shows_editor() {
            if forward {
                self.preview.search_next();
            } else {
                self.preview.search_prev();
            }
            return;
        }
        if self
            .search
            .settings
            .search_text()
            .is_none_or(|q| q.is_empty())
        {
            return;
        }
        // Continue from the end (forward) or start (backward) of the current selection.
        let anchor = match self.buffer.selection_bounds() {
            Some((start, end)) => {
                if forward {
                    end
                } else {
                    start
                }
            }
            None => self.buffer.iter_at_mark(&self.buffer.get_insert()),
        };
        let found = if forward {
            self.search.context.forward(&anchor)
        } else {
            self.search.context.backward(&anchor)
        };
        if let Some((mut start, end, _wrapped)) = found {
            self.buffer.select_range(&start, &end);
            self.view.scroll_to_iter(&mut start, 0.15, false, 0.0, 0.0);
        }
    }

    pub(super) fn replace_current(&self) {
        if !self.mode.get().shows_editor() {
            return;
        }
        let Some((mut start, mut end)) = self.buffer.selection_bounds() else {
            self.find_step(true);
            return;
        };
        let replacement = self.search.replace_entry.text().to_string();
        if self
            .search
            .context
            .replace(&mut start, &mut end, &replacement)
            .is_ok()
        {
            self.buffer.select_range(&start, &end);
            self.update_editor_match_label();
            self.find_step(true);
        }
    }

    pub(super) fn replace_all(&self) {
        if !self.mode.get().shows_editor() {
            return;
        }
        let replacement = self.search.replace_entry.text().to_string();
        if self.search.context.replace_all(&replacement).is_ok() {
            self.update_editor_match_label();
        }
    }

    pub(super) fn wire_search_events(self: &Rc<Self>) {
        let s = self.clone();
        self.header.search_toggle.connect_toggled(move |btn| {
            if s.syncing_widgets.get() {
                return;
            }
            if btn.is_active() {
                s.show_search(false);
            } else {
                s.hide_search();
            }
        });
        let s = self.clone();
        self.search.case_toggle.connect_toggled(move |btn| {
            s.search.settings.set_case_sensitive(btn.is_active());
            s.apply_search_text();
        });
        self.wire_search_entries();
        let s = self.clone();
        self.preview.connect_search_count(move |count| {
            if !s.mode.get().shows_editor() {
                s.set_match_count_text(count.map(|c| c as i32));
            }
        });
        let s = self.clone();
        self.search
            .context
            .connect_occurrences_count_notify(move |_| {
                if s.mode.get().shows_editor() {
                    s.update_editor_match_label();
                }
            });
    }

    fn wire_search_entries(self: &Rc<Self>) {
        let s = self.clone();
        self.search
            .entry
            .connect_search_changed(move |_| s.apply_search_text());
        let s = self.clone();
        self.search
            .entry
            .connect_activate(move |_| s.find_step(true));
        let s = self.clone();
        self.search
            .entry
            .connect_stop_search(move |_| s.hide_search());
        let s = self.clone();
        self.search
            .replace_entry
            .connect_activate(move |_| s.replace_current());
    }
}
