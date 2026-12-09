//! History trail bar: the documents reached by following links, oldest first.
//!
//! NN/g notes that breadcrumbs should show location, not session history, so this bar is
//! labelled as history ("Verlauf") rather than styled as a location breadcrumb.
//! Back/forward stay in the header bar (GNOME HIG). The current entry is plain text,
//! never a link (NN/g). Separators are images and never take focus.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{glib, pango};

use super::AppWindow;
use crate::history::Entry;

pub(super) struct TrailBar {
    pub(super) root: gtk::Box,
    scroller: gtk::ScrolledWindow,
    crumbs: gtk::Box,
}

impl TrailBar {
    pub(super) fn new() -> Self {
        let crumbs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .hexpand(true)
            .child(&crumbs)
            .build();

        let caption = gtk::Label::new(Some("Verlauf:"));
        caption.add_css_class("trail-caption");

        let root = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        root.add_css_class("trail-bar");
        root.set_visible(false);
        root.update_property(&[gtk::accessible::Property::Label("Dokumentverlauf")]);
        root.append(&caption);
        root.append(&scroller);
        TrailBar {
            root,
            scroller,
            crumbs,
        }
    }
}

impl AppWindow {
    /// Rebuilds the bar; visible once at least one link was followed.
    pub(super) fn refresh_trail(self: &Rc<Self>) {
        self.sync_nav_actions();
        let history = self.history.borrow();
        let entries = history.entries();
        self.trail.root.set_visible(entries.len() > 1);

        let crumbs = &self.trail.crumbs;
        while let Some(child) = crumbs.first_child() {
            crumbs.remove(&child);
        }
        let current = history.current_index();
        let mut current_widget = None;
        for index in 0..entries.len() {
            if index > 0 {
                let sep = gtk::Image::from_icon_name("pan-end-symbolic");
                sep.add_css_class("trail-sep");
                crumbs.append(&sep);
            }
            let widget = self.crumb(entries, index, current);
            if Some(index) == current {
                current_widget = Some(widget.clone());
            }
            crumbs.append(&widget);
        }
        if let Some(widget) = current_widget {
            self.scroll_trail_to(widget);
        }
    }

    /// Current entry: plain label. Others: flat buttons; entries ahead are dimmed.
    fn crumb(&self, entries: &[Entry], index: usize, current: Option<usize>) -> gtk::Widget {
        let content = crumb_content(entries, index);
        if Some(index) == current {
            content.add_css_class("crumb");
            content.add_css_class("trail-current");
            content
                .update_property(&[gtk::accessible::Property::Description("aktuelles Dokument")]);
            return content.upcast();
        }
        let button = gtk::Button::builder()
            .child(&content)
            .has_frame(false)
            .build();
        button.set_tooltip_text(content.tooltip_text().as_deref());
        button.add_css_class("crumb");
        if current.is_some_and(|c| index > c) {
            button.add_css_class("trail-ahead");
        }
        button.set_action_name(Some("win.go-to"));
        button.set_action_target_value(Some(&(index as u32).to_variant()));
        button.upcast()
    }

    /// Keeps the current crumb in view once the bar is laid out.
    fn scroll_trail_to(&self, widget: gtk::Widget) {
        let scroller = self.trail.scroller.clone();
        let crumbs = self.trail.crumbs.clone();
        glib::idle_add_local_once(move || {
            if let Some(bounds) = widget.compute_bounds(&crumbs) {
                let x = f64::from(bounds.x());
                scroller
                    .hadjustment()
                    .clamp_page(x, x + f64::from(bounds.width()));
            }
        });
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

/// Icon (start document only) + file name, with the full path as tooltip.
fn crumb_content(entries: &[Entry], index: usize) -> gtk::Box {
    let path = &entries[index].path;
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    if index == 0 {
        content.append(&gtk::Image::from_icon_name("go-home-symbolic"));
    }
    let label = gtk::Label::new(Some(&crumb_label(entries, path)));
    label.set_ellipsize(pango::EllipsizeMode::Middle);
    label.set_max_width_chars(32);
    content.append(&label);
    let full = path.display().to_string();
    let tooltip = if index == 0 {
        format!("Einstieg: {full}")
    } else {
        full
    };
    content.set_tooltip_text(Some(&tooltip));
    content
}
