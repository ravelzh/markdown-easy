//! Header bar construction (GNOME HIG: navigation and main actions at the start).

use gtk::prelude::*;
use gtk::{gio, pango};

use super::layout::{icon_button, set_margins};
use crate::settings::{Settings, ViewMode};

/// A popover whose content is a vertical list rebuilt on demand.
#[derive(Clone)]
pub(super) struct PopoverList {
    pub(super) popover: gtk::Popover,
    pub(super) list: gtk::Box,
}

pub(super) struct Header {
    pub(super) bar: gtk::HeaderBar,
    pub(super) title: gtk::Label,
    pub(super) save_box: gtk::Box,
    pub(super) mode_buttons: Vec<gtk::ToggleButton>,
    pub(super) width_toggle: gtk::ToggleButton,
    pub(super) unfullscreen: gtk::Button,
    pub(super) toc_button: gtk::MenuButton,
    pub(super) toc: PopoverList,
    pub(super) open: PopoverList,
    pub(super) menu_button: gtk::MenuButton,
    pub(super) menu: PopoverList,
    pub(super) search_toggle: gtk::ToggleButton,
}

pub(super) fn header(settings: &Settings) -> Header {
    let bar = gtk::HeaderBar::new();
    bar.add_css_class("flat");

    // GNOME HIG: back/forward lead the header bar's start, grouped by spacing.
    bar.pack_start(&icon_button(
        "go-previous-symbolic",
        "Zurück (Alt+←)",
        "win.go-back",
    ));
    bar.pack_start(&icon_button(
        "go-next-symbolic",
        "Vor (Alt+→)",
        "win.go-forward",
    ));
    bar.pack_start(&icon_button(
        "document-new-symbolic",
        "Neues Dokument (Ctrl+N)",
        "win.new",
    ));
    let open = popover_list(8, 2);
    bar.pack_start(
        &gtk::MenuButton::builder()
            .label("Öffnen")
            .tooltip_text("Datei öffnen oder zuletzt geöffnet (Ctrl+O)")
            .always_show_arrow(true)
            .popover(&open.popover)
            .build(),
    );
    let save_box = save_box();
    bar.pack_start(&save_box);

    let title = gtk::Label::new(Some("Unbenannt.md"));
    title.add_css_class("doc-title");
    title.set_ellipsize(pango::EllipsizeMode::Middle);
    bar.set_title_widget(Some(&title));

    let header = end_widgets(bar, title, save_box, open, settings);
    header.bar.pack_end(&header.menu_button);
    header.bar.pack_end(&header.unfullscreen);
    header.bar.pack_end(&header.search_toggle);
    header.bar.pack_end(&header.toc_button);
    header.bar.pack_end(&header.width_toggle);
    header.bar.pack_end(&mode_box(&header.mode_buttons));
    header
}

fn end_widgets(
    bar: gtk::HeaderBar,
    title: gtk::Label,
    save_box: gtk::Box,
    open: PopoverList,
    settings: &Settings,
) -> Header {
    let toc = toc_popover();
    let menu = popover_list(10, 1);
    menu.list.set_width_request(308);
    Header {
        bar,
        title,
        save_box,
        mode_buttons: mode_buttons(),
        width_toggle: gtk::ToggleButton::builder()
            .icon_name("object-flip-horizontal-symbolic")
            .active(settings.full_width)
            .tooltip_text("Volle Seitenbreite umschalten – ideal für große Tabellen (F8)")
            .build(),
        unfullscreen: gtk::Button::builder()
            .icon_name("view-restore-symbolic")
            .tooltip_text("Vollbild verlassen (F11 / Esc)")
            .action_name("win.toggle-fullscreen")
            .visible(false)
            .build(),
        toc_button: gtk::MenuButton::builder()
            .icon_name("view-list-symbolic")
            .tooltip_text("Gliederung / Inhaltsverzeichnis (F7)")
            .popover(&toc.popover)
            .visible(false)
            .build(),
        toc,
        open,
        menu_button: gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .tooltip_text("Menü (F10)")
            .popover(&menu.popover)
            .build(),
        menu,
        search_toggle: gtk::ToggleButton::builder()
            .icon_name("system-search-symbolic")
            .tooltip_text("Suchen (Ctrl+F)")
            .build(),
    }
}

fn save_box() -> gtk::Box {
    let save_as_model = gio::Menu::new();
    save_as_model.append(Some("Speichern unter…"), Some("win.save-as"));
    let save_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    save_box.add_css_class("linked");
    save_box.append(
        &gtk::Button::builder()
            .label("Speichern")
            .tooltip_text("Speichern (Ctrl+S)")
            .action_name("win.save")
            .build(),
    );
    save_box.append(
        &gtk::MenuButton::builder()
            .icon_name("pan-down-symbolic")
            .tooltip_text("Speichern unter… (Ctrl+Shift+S)")
            .menu_model(&save_as_model)
            .build(),
    );
    save_box
}

fn mode_buttons() -> Vec<gtk::ToggleButton> {
    let mut buttons: Vec<gtk::ToggleButton> = Vec::with_capacity(ViewMode::ALL.len());
    for mode in ViewMode::ALL {
        let button = gtk::ToggleButton::builder()
            .icon_name(mode.icon())
            .tooltip_text(mode.tooltip())
            .build();
        if let Some(first) = buttons.first() {
            button.set_group(Some(first));
        }
        buttons.push(button);
    }
    buttons
}

fn mode_box(buttons: &[gtk::ToggleButton]) -> gtk::Box {
    let mode_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    mode_box.add_css_class("linked");
    for button in buttons {
        mode_box.append(button);
    }
    mode_box
}

fn toc_popover() -> PopoverList {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 1);
    set_margins(&list, 6);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .propagate_natural_width(true)
        .max_content_height(420)
        .min_content_width(240)
        .max_content_width(420)
        .child(&list)
        .build();
    let popover = gtk::Popover::builder().child(&scroller).build();
    PopoverList { popover, list }
}

/// The list scrolls once it is taller than `max_height` (see `fit_popover`): a popover
/// that does not fit on screen is otherwise not shown at all.
fn popover_list(margin: i32, spacing: i32) -> PopoverList {
    let list = gtk::Box::new(gtk::Orientation::Vertical, spacing);
    set_margins(&list, margin);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .propagate_natural_width(true)
        .child(&list)
        .build();
    let popover = gtk::Popover::builder().child(&scroller).build();
    PopoverList { popover, list }
}

/// Caps a popover list at the window height minus the header bar.
pub(super) fn fit_popover(list: &PopoverList, window: &gtk::ApplicationWindow) {
    if let Some(scroller) = list.popover.child().and_downcast::<gtk::ScrolledWindow>() {
        scroller.set_max_content_height((window.height() - 80).max(200));
    }
}
