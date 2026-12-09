//! Widget construction. Pure layout: no signal handlers, no state.

use gtk::pango;
use gtk::prelude::*;
use sourceview5::prelude::*;

use crate::preview::Preview;
use crate::settings::Settings;
use crate::theme;

pub(super) struct Editor {
    pub(super) buffer: sourceview5::Buffer,
    pub(super) view: sourceview5::View,
    pub(super) scroller: gtk::ScrolledWindow,
}

pub(super) struct SearchUi {
    pub(super) bar: gtk::Box,
    pub(super) replace_row: gtk::Box,
    pub(super) entry: gtk::SearchEntry,
    pub(super) case_toggle: gtk::ToggleButton,
    pub(super) replace_entry: gtk::Entry,
    pub(super) match_label: gtk::Label,
    pub(super) settings: sourceview5::SearchSettings,
    pub(super) context: sourceview5::SearchContext,
}

pub(super) struct StatusBar {
    pub(super) bar: gtk::Box,
    pub(super) path: gtk::Label,
    pub(super) stats: gtk::Label,
}

pub(super) fn editor() -> Editor {
    let buffer = sourceview5::Buffer::new(None::<&gtk::TextTagTable>);
    if let Some(language) = sourceview5::LanguageManager::default().language("markdown") {
        buffer.set_language(Some(&language));
    }
    buffer.set_highlight_syntax(true);
    buffer.set_max_undo_levels(1000);

    let view = sourceview5::View::with_buffer(&buffer);
    view.set_monospace(true);
    view.set_wrap_mode(gtk::WrapMode::Word);
    view.set_highlight_current_line(true);
    view.set_auto_indent(true);
    view.set_smart_backspace(true);
    view.set_tab_width(4);
    view.set_insert_spaces_instead_of_tabs(true);
    view.set_top_margin(18);
    view.set_bottom_margin(24);
    view.set_left_margin(22);
    view.set_right_margin(22);

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .hexpand(true)
        .child(&view)
        .build();
    Editor {
        buffer,
        view,
        scroller,
    }
}

/// Lazy WebView preview inside a scroller that never scrolls itself (WebKit does).
pub(super) fn preview(settings: &Settings) -> (Preview, gtk::ScrolledWindow) {
    let preview = Preview::new(
        theme::dark(),
        settings.full_width,
        settings.gpu && crate::gpu::is_active(),
    );
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .hexpand(true)
        .child(&preview.widget())
        .build();
    (preview, scroller)
}

pub(super) fn paned(
    start: &impl IsA<gtk::Widget>,
    end: &impl IsA<gtk::Widget>,
    pos: i32,
) -> gtk::Paned {
    let paned = gtk::Paned::builder()
        .orientation(gtk::Orientation::Horizontal)
        .wide_handle(true)
        .shrink_start_child(false)
        .shrink_end_child(false)
        .start_child(start)
        .end_child(end)
        .build();
    paned.set_position(pos);
    paned
}

// ------------------------------------------------------------- Search bar

pub(super) fn search(buffer: &sourceview5::Buffer) -> SearchUi {
    let settings = sourceview5::SearchSettings::new();
    settings.set_wrap_around(true);
    settings.set_case_sensitive(false);
    let context = sourceview5::SearchContext::new(buffer, Some(&settings));
    context.set_highlight(true);

    let entry = gtk::SearchEntry::builder()
        .placeholder_text("Im Dokument suchen…")
        .width_chars(28)
        .hexpand(true)
        .build();
    let case_toggle = gtk::ToggleButton::builder()
        .label("Aa")
        .tooltip_text("Groß-/Kleinschreibung beachten")
        .build();
    let match_label = gtk::Label::new(None);
    match_label.add_css_class("match-count");

    let (replace_row, replace_entry) = replace_row();
    let bar = gtk::Box::new(gtk::Orientation::Vertical, 4);
    bar.add_css_class("search-bar");
    bar.set_visible(false);
    bar.append(&search_row(&[
        entry.upcast_ref(),
        case_toggle.upcast_ref(),
        match_label.upcast_ref(),
    ]));
    bar.append(&replace_row);
    SearchUi {
        bar,
        replace_row,
        entry,
        case_toggle,
        replace_entry,
        match_label,
        settings,
        context,
    }
}

/// `leading` widgets followed by previous/next/close buttons.
fn search_row(leading: &[&gtk::Widget]) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    for widget in leading {
        row.append(*widget);
    }
    for (icon, tooltip, action) in [
        (
            "go-up-symbolic",
            "Vorheriger Treffer (Shift+F3)",
            "win.search-prev",
        ),
        (
            "go-down-symbolic",
            "Nächster Treffer (Enter / F3)",
            "win.search-next",
        ),
        (
            "window-close-symbolic",
            "Suche schließen (Esc)",
            "win.search-close",
        ),
    ] {
        row.append(&icon_button(icon, tooltip, action));
    }
    row
}

fn replace_row() -> (gtk::Box, gtk::Entry) {
    let entry = gtk::Entry::builder()
        .placeholder_text("Ersetzen durch…")
        .hexpand(true)
        .build();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.append(&entry);
    for (label, action) in [
        ("Ersetzen", "win.replace"),
        ("Alle ersetzen", "win.replace-all"),
    ] {
        row.append(
            &gtk::Button::builder()
                .label(label)
                .action_name(action)
                .build(),
        );
    }
    row.set_visible(false);
    (row, entry)
}

// ------------------------------------------------------------- Status bar & window

pub(super) fn status() -> StatusBar {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    bar.add_css_class("statusbar");
    let path = gtk::Label::new(Some("Neues Dokument"));
    path.set_xalign(0.0);
    path.set_hexpand(true);
    path.set_ellipsize(pango::EllipsizeMode::Middle);
    let stats = gtk::Label::new(None);
    stats.set_xalign(1.0);
    bar.append(&path);
    bar.append(&stats);
    StatusBar { bar, path, stats }
}

/// Top-level window; `rows` are stacked vertically below the header bar.
pub(super) fn window(
    app: &gtk::Application,
    settings: &Settings,
    header: &gtk::HeaderBar,
    rows: &[&gtk::Widget],
) -> gtk::ApplicationWindow {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    for row in rows {
        root.append(*row);
    }
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title(crate::APP_NAME)
        .default_width(settings.width)
        .default_height(settings.height)
        .child(&root)
        .build();
    window.set_titlebar(Some(header));
    window
}

pub(super) fn icon_button(icon: &str, tooltip: &str, action: &str) -> gtk::Button {
    gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .action_name(action)
        .build()
}

pub(super) fn set_margins(widget: &impl IsA<gtk::Widget>, margin: i32) {
    widget.set_margin_top(margin);
    widget.set_margin_bottom(margin);
    widget.set_margin_start(margin);
    widget.set_margin_end(margin);
}
