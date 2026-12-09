//! Link trail: the path of followed Markdown links, with file-manager pathbar semantics.
//!
//! GTK-free so the navigation rules stay unit-testable:
//! - The first entry is the document the user started from (open dialog, CLI, drop, recent).
//! - Following a link appends after the current entry and drops everything ahead of it,
//!   unless the target is already in the trail: then the cursor just moves there
//!   (paths stay unique, so link cycles never grow the trail).
//! - Jumping back keeps the entries ahead, so the user can return to where they were.

use std::path::{Path, PathBuf};

/// Upper bound against unbounded growth; the oldest entries are dropped first.
const MAX_ENTRIES: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    /// Top visible source line (1-based), restored when returning to this entry.
    pub line: usize,
}

impl Entry {
    fn new(path: PathBuf) -> Self {
        Entry { path, line: 1 }
    }
}

#[derive(Debug, Default)]
pub struct History {
    entries: Vec<Entry>,
    current: usize,
}

impl History {
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn current_index(&self) -> Option<usize> {
        (!self.entries.is_empty()).then_some(self.current)
    }

    pub fn get(&self, index: usize) -> Option<&Entry> {
        self.entries.get(index)
    }

    pub fn back_index(&self) -> Option<usize> {
        self.current_index()?.checked_sub(1)
    }

    pub fn forward_index(&self) -> Option<usize> {
        let next = self.current_index()? + 1;
        (next < self.entries.len()).then_some(next)
    }

    /// Starts a new trail (the user went "somewhere else").
    pub fn reset(&mut self, path: PathBuf) {
        self.entries = vec![Entry::new(path)];
        self.current = 0;
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.current = 0;
    }

    /// Records a followed link and returns the new current index.
    pub fn follow(&mut self, path: PathBuf) -> usize {
        if self.entries.is_empty() {
            self.reset(path);
            return 0;
        }
        if let Some(existing) = self.position(&path) {
            self.current = existing;
            return existing;
        }
        self.entries.truncate(self.current + 1);
        self.entries.push(Entry::new(path));
        if self.entries.len() > MAX_ENTRIES {
            // Drop the oldest hop, never the starting document.
            self.entries.remove(1);
        }
        self.current = self.entries.len() - 1;
        self.current
    }

    /// Moves the cursor without changing the trail. Returns `false` if out of range.
    pub fn go(&mut self, index: usize) -> bool {
        let valid = index < self.entries.len();
        if valid {
            self.current = index;
        }
        valid
    }

    pub fn set_current_line(&mut self, line: usize) {
        if let Some(entry) = self.entries.get_mut(self.current) {
            entry.line = line.max(1);
        }
    }

    /// "Save as" moved the current document; keep the trail consistent.
    pub fn rename_current(&mut self, path: PathBuf) {
        match self.position(&path) {
            Some(index) if index == self.current => {}
            Some(_) => self.reset(path),
            None => match self.entries.get_mut(self.current) {
                Some(entry) => entry.path = path,
                None => self.reset(path),
            },
        }
    }

    fn position(&self, path: &Path) -> Option<usize> {
        self.entries.iter().position(|e| e.path == path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str) -> PathBuf {
        PathBuf::from(format!("/docs/{name}.md"))
    }

    fn names(h: &History) -> Vec<String> {
        h.entries()
            .iter()
            .map(|e| e.path.file_stem().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    fn trail(links: &[&str]) -> History {
        let mut h = History::default();
        h.reset(p(links[0]));
        for name in &links[1..] {
            h.follow(p(name));
        }
        h
    }

    #[test]
    fn empty_history_has_no_navigation() {
        let h = History::default();
        assert_eq!(h.current_index(), None);
        assert_eq!(h.back_index(), None);
        assert_eq!(h.forward_index(), None);
    }

    #[test]
    fn follow_builds_trail_from_entry_document() {
        let h = trail(&["readme", "index", "setup"]);
        assert_eq!(names(&h), ["readme", "index", "setup"]);
        assert_eq!(h.current_index(), Some(2));
        assert_eq!(h.back_index(), Some(1));
        assert_eq!(h.forward_index(), None);
    }

    #[test]
    fn jumping_back_keeps_entries_ahead() {
        let mut h = trail(&["readme", "index", "setup"]);
        assert!(h.go(0));
        assert_eq!(names(&h), ["readme", "index", "setup"]);
        assert_eq!(h.forward_index(), Some(1));
        assert!(h.go(2));
        assert_eq!(h.get(2).unwrap().path, p("setup"));
        assert_eq!(h.current_index(), Some(2));
    }

    #[test]
    fn new_link_after_jumping_back_drops_entries_ahead() {
        let mut h = trail(&["readme", "index", "setup"]);
        h.go(0);
        h.follow(p("faq"));
        assert_eq!(names(&h), ["readme", "faq"]);
        assert_eq!(h.forward_index(), None);
    }

    #[test]
    fn link_to_document_in_trail_moves_cursor_without_growing() {
        let mut h = trail(&["readme", "index", "setup"]);
        assert_eq!(h.follow(p("readme")), 0);
        assert_eq!(names(&h), ["readme", "index", "setup"]);
        assert_eq!(h.forward_index(), Some(1));
    }

    #[test]
    fn go_out_of_range_is_rejected() {
        let mut h = trail(&["readme"]);
        assert!(!h.go(5));
        assert_eq!(h.current_index(), Some(0));
    }

    #[test]
    fn reset_starts_new_trail() {
        let mut h = trail(&["readme", "index"]);
        h.reset(p("other"));
        assert_eq!(names(&h), ["other"]);
        h.clear();
        assert!(h.entries().is_empty());
    }

    #[test]
    fn line_is_stored_per_entry_and_clamped() {
        let mut h = trail(&["readme", "index"]);
        h.set_current_line(42);
        h.go(0);
        h.set_current_line(0);
        assert_eq!(h.get(0).unwrap().line, 1);
        assert_eq!(h.get(1).unwrap().line, 42);
    }

    #[test]
    fn trail_is_capped() {
        let mut h = History::default();
        h.reset(p("start"));
        for i in 0..MAX_ENTRIES + 10 {
            h.follow(p(&format!("n{i}")));
        }
        assert_eq!(h.entries().len(), MAX_ENTRIES);
        assert_eq!(h.current_index(), Some(MAX_ENTRIES - 1));
        assert_eq!(h.get(0).unwrap().path, p("start"));
    }

    #[test]
    fn rename_current_keeps_trail_consistent() {
        let mut h = trail(&["readme", "index"]);
        h.rename_current(p("renamed"));
        assert_eq!(names(&h), ["readme", "renamed"]);
        h.rename_current(p("readme"));
        assert_eq!(names(&h), ["readme"]);
        let mut empty = History::default();
        empty.rename_current(p("new"));
        assert_eq!(names(&empty), ["new"]);
    }
}
