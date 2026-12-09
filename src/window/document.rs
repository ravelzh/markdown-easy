//! Document lifecycle: open, load, watch, save, unsaved-changes guard.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gtk::gio;
use gtk::prelude::*;

use super::AppWindow;
use crate::io::{SUPPORTED_PATTERNS, base_uri, mark_recent, read_file_async, write_file_async};
use crate::settings::ViewMode;

impl AppWindow {
    // ------------------------------------------------------------- Documents

    /// Asks before leaving unsaved edits (GNOME HIG: cancel first, Esc cancels,
    /// the non-destructive "Speichern" is the default).
    pub(super) fn confirm_unsaved_then(self: &Rc<Self>, next: impl FnOnce(&Rc<Self>) + 'static) {
        if !self.buffer.is_modified() {
            next(self);
            return;
        }
        let s = self.clone();
        unsaved_dialog(&self.suggested_name()).choose(
            Some(&self.window),
            gio::Cancellable::NONE,
            move |res| match res {
                Ok(DISCARD) => next(&s),
                Ok(SAVE) => {
                    let s2 = s.clone();
                    s.save(false, Some(Box::new(move || next(&s2))));
                }
                _ => {}
            },
        );
    }

    pub(super) fn open_dialog(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::builder()
            .title("Markdown-Datei öffnen")
            .build();

        let filters = gio::ListStore::new::<gtk::FileFilter>();
        let markdown = gtk::FileFilter::new();
        markdown.set_name(Some("Markdown & Text"));
        for pattern in SUPPORTED_PATTERNS {
            markdown.add_pattern(pattern);
        }
        filters.append(&markdown);

        let all = gtk::FileFilter::new();
        all.set_name(Some("Alle Dateien"));
        all.add_pattern("*");
        filters.append(&all);

        dialog.set_filters(Some(&filters));
        dialog.set_default_filter(Some(&markdown));

        let s = self.clone();
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |result| {
            if let Ok(file) = result {
                match file.path() {
                    Some(path) => s.confirm_unsaved_then(move |w| w.load_path(path)),
                    None => s.show_error(
                        "Nicht unterstützt",
                        "Nur lokale Dateipfade werden unterstützt.",
                    ),
                }
            }
        });
    }

    /// Opens a document as a new starting point (open dialog, CLI, drop, recent files).
    pub(super) fn load_path(self: &Rc<Self>, path: PathBuf) {
        // GIO normalizes `.`/`..` so trail entries compare equal to resolved link targets.
        let path = gio::File::for_path(&path).path().unwrap_or(path);
        self.load(path.clone(), move |w| {
            w.history.borrow_mut().reset(path);
            w.refresh_trail();
        });
    }

    /// Reads `path` into the editor; `on_loaded` runs only on success.
    pub(super) fn load(
        self: &Rc<Self>,
        path: PathBuf,
        on_loaded: impl FnOnce(&Rc<Self>) + 'static,
    ) {
        let ticket = self.cancel_pending_load();
        let edits = self.edit_seq.get();
        let target = path.clone();
        let s = self.clone();
        read_file_async(target, move |result| match result {
            _ if s.load_seq.get() != ticket => {}
            Ok(_) if s.edit_seq.get() != edits => {
                s.flash_status("Öffnen abgebrochen: Dokument wurde währenddessen bearbeitet");
            }
            Ok(text) => {
                s.set_text(&text, true);
                s.preview.set_base_uri(base_uri(&path));
                mark_recent(&path);
                *s.path.borrow_mut() = Some(path.clone());
                s.install_watcher(&path);
                s.update_chrome();
                s.update_status();
                on_loaded(&s);
            }
            Err(error) => s.show_error(
                &format!("Konnte {} nicht öffnen", path.display()),
                &error.to_string(),
            ),
        });
    }

    /// Invalidates any read still in flight; returns the new ticket.
    pub(super) fn cancel_pending_load(&self) -> u64 {
        let ticket = self.load_seq.get().wrapping_add(1);
        self.load_seq.set(ticket);
        ticket
    }

    pub(super) fn install_watcher(self: &Rc<Self>, path: &std::path::Path) {
        let weak = Rc::downgrade(self);
        self.watcher.watch(path, move |changed_path| {
            let Some(s) = weak.upgrade() else {
                return;
            };
            // Never silently overwrite unsaved local edits.
            if s.buffer.is_modified() {
                s.flash_status("Datei wurde extern geändert (lokale Änderungen behalten)");
                return;
            }
            let s2 = s.clone();
            read_file_async(changed_path, move |res| {
                if let Ok(disk_text) = res
                    && !s2.buffer.is_modified()
                    && disk_text != s2.current_text()
                {
                    s2.set_text(&disk_text, false);
                    s2.flash_status("Automatisch aktualisiert");
                }
            });
        });
    }

    pub(super) fn set_text(&self, text: &str, reset_cursor: bool) {
        let saved_offset = self.buffer.iter_at_mark(&self.buffer.get_insert()).offset();
        self.buffer.set_text(text);
        self.buffer.set_modified(false);
        self.buffer.set_enable_undo(false);
        self.buffer.set_enable_undo(true);
        if reset_cursor {
            self.buffer.place_cursor(&self.buffer.start_iter());
        } else {
            let clamped = saved_offset.min(self.buffer.char_count());
            let iter = self.buffer.iter_at_offset(clamped);
            self.buffer.place_cursor(&iter);
        }
    }

    pub(super) fn current_text(&self) -> String {
        self.buffer
            .text(&self.buffer.start_iter(), &self.buffer.end_iter(), true)
            .to_string()
    }

    pub(super) fn new_document(self: &Rc<Self>) {
        self.confirm_unsaved_then(|s| s.reset());
    }

    pub(super) fn reset(self: &Rc<Self>) {
        self.watcher.clear();
        self.set_text("", true);
        *self.path.borrow_mut() = None;
        self.history.borrow_mut().clear();
        self.refresh_trail();
        self.preview.set_base_uri(None);
        self.set_view_mode(ViewMode::Editor, false);
        self.update_chrome();
        self.update_status();
    }

    pub(super) fn save(self: &Rc<Self>, save_as: bool, after_save: Option<Box<dyn FnOnce()>>) {
        let existing = self.path.borrow().clone();
        match (existing, save_as) {
            (Some(path), false) => self.write_to(path, after_save),
            _ => {
                let dialog = gtk::FileDialog::builder()
                    .title("Speichern unter")
                    .initial_name(self.suggested_name())
                    .build();

                let s = self.clone();
                let after = RefCell::new(after_save);
                dialog.save(Some(&self.window), gio::Cancellable::NONE, move |result| {
                    if let Ok(file) = result {
                        match file.path() {
                            Some(path) => s.write_to(path, after.borrow_mut().take()),
                            None => s.show_error(
                                "Nicht unterstützt",
                                "Nur lokale Dateipfade werden unterstützt.",
                            ),
                        }
                    }
                });
            }
        }
    }

    pub(super) fn write_to(self: &Rc<Self>, path: PathBuf, after_save: Option<Box<dyn FnOnce()>>) {
        let data = self.current_text().into_bytes();
        let target = path.clone();
        let s = self.clone();
        write_file_async(target, data, move |result| match result {
            Ok(()) => {
                s.preview.set_base_uri(base_uri(&path));
                mark_recent(&path);
                *s.path.borrow_mut() = Some(path.clone());
                s.history.borrow_mut().rename_current(path.clone());
                s.refresh_trail();
                s.install_watcher(&path);
                s.buffer.set_modified(false);
                s.update_chrome();
                s.update_status();
                if let Some(done) = after_save {
                    done();
                }
            }
            Err(error) => s.show_error(
                &format!("Speichern fehlgeschlagen: {}", path.display()),
                &error.to_string(),
            ),
        });
    }

    pub(super) fn suggested_name(&self) -> String {
        self.path
            .borrow()
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Unbenannt.md".to_string())
    }
}

const DISCARD: i32 = 1;
const SAVE: i32 = 2;

fn unsaved_dialog(name: &str) -> gtk::AlertDialog {
    let dialog = gtk::AlertDialog::builder()
        .message("Änderungen speichern?")
        .detail(format!(
            "„{name}“ enthält ungespeicherte Änderungen. Nicht gespeicherte Änderungen gehen verloren."
        ))
        .modal(true)
        .build();
    dialog.set_buttons(&["Abbrechen", "Verwerfen", "Speichern"]);
    dialog.set_cancel_button(0);
    dialog.set_default_button(SAVE);
    dialog
}
