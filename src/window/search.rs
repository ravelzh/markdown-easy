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

        self.search_bar.set_visible(true);
        self.replace_row
            .set_visible(with_replace && self.mode.get().shows_editor());
        self.syncing_widgets.set(true);
        self.search_toggle.set_active(true);
        self.syncing_widgets.set(false);
        self.search_entry.grab_focus();

        if self.search_entry.text().is_empty() && self.mode.get().shows_editor() {
            let selection = self
                .buffer
                .selection_bounds()
                .map(|(start, end)| self.buffer.text(&start, &end, true).to_string());
            if let Some(sel) = selection.filter(|s| !s.is_empty() && !s.contains('\n')) {
                self.search_entry.set_text(&sel);
            }
        }
        self.apply_search_text();
    }

    pub(super) fn hide_search(&self) {
        self.search_bar.set_visible(false);
        self.syncing_widgets.set(true);
        self.search_toggle.set_active(false);
        self.syncing_widgets.set(false);
        self.search_settings.set_search_text(Some(""));
        self.preview.search_finish();
        self.match_label.set_text("");

        if self.mode.get().shows_editor() {
            self.view.grab_focus();
        } else {
            self.preview.widget().grab_focus();
        }
    }

    pub(super) fn apply_search_text(&self) {
        let query = self.search_entry.text().to_string();
        if self.mode.get().shows_editor() {
            self.search_settings.set_search_text(Some(query.as_str()));
            self.update_editor_match_label();
            if !query.is_empty() {
                self.find_step(true);
            }
        } else {
            self.preview.search(&query, self.case_toggle.is_active());
        }
    }

    pub(super) fn update_editor_match_label(&self) {
        let query = self
            .search_settings
            .search_text()
            .map(|s| s.to_string())
            .unwrap_or_default();
        if query.is_empty() {
            self.set_match_count_text(None);
        } else {
            let count = self.search_context.occurrences_count();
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
        self.match_label.set_text(&label);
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

        let query = self
            .search_settings
            .search_text()
            .map(|s| s.to_string())
            .unwrap_or_default();
        if query.is_empty() {
            return;
        }

        // Continue from end (forward) or start (backward) of current selection.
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
            self.search_context.forward(&anchor)
        } else {
            self.search_context.backward(&anchor)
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
        let replacement = self.replace_entry.text().to_string();
        if self
            .search_context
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
        let replacement = self.replace_entry.text().to_string();
        if self.search_context.replace_all(&replacement).is_ok() {
            self.update_editor_match_label();
        }
    }
}
