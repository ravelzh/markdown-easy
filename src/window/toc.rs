//! Heading outline (TOC) popover and heading jumps.

use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;

use super::AppWindow;

impl AppWindow {
    pub(super) fn refresh_toc_popover(self: &Rc<Self>) {
        while let Some(child) = self.header.toc.list.first_child() {
            self.header.toc.list.remove(&child);
        }

        let heading_label = gtk::Label::new(Some("Gliederung"));
        heading_label.add_css_class("popover-heading");
        heading_label.set_xalign(0.0);
        self.header.toc.list.append(&heading_label);

        for item in self.preview.headings().into_iter().filter(|h| h.level <= 4) {
            let label = gtk::Label::new(Some(&item.title));
            label.set_xalign(0.0);
            label.set_ellipsize(pango::EllipsizeMode::End);
            label.set_max_width_chars(46);

            let button = gtk::Button::builder()
                .child(&label)
                .has_frame(false)
                .build();
            button.add_css_class("toc-row");
            button.add_css_class(match item.level {
                1 => "toc-h1",
                2 => "toc-h2",
                3 => "toc-h3",
                _ => "toc-h4",
            });

            let s = self.clone();
            let popover = self.header.toc.popover.clone();
            button.connect_clicked(move |_| {
                popover.popdown();
                s.jump_to_heading(&item.id, item.line);
            });
            self.header.toc.list.append(&button);
        }
    }

    pub(super) fn jump_to_heading(&self, id: &str, line: usize) {
        // Move editor cursor to heading so switching modes lands at the same spot.
        let zero_based = line.saturating_sub(1) as i32;
        if let Some(mut iter) = self.buffer.iter_at_line(zero_based) {
            self.buffer.place_cursor(&iter);
            if self.mode.get().shows_editor() {
                self.view.scroll_to_iter(&mut iter, 0.12, false, 0.0, 0.0);
            }
        }
        if self.mode.get().shows_preview() {
            self.preview.scroll_to_heading(id);
        }
    }
}
