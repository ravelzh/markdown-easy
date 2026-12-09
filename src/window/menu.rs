//! Popovers: open/recent files and the main menu.

use std::rc::Rc;

use gtk::prelude::*;

use super::AppWindow;
use crate::io::recent_files;
use crate::settings::ThemeMode;

impl AppWindow {
    // --------------------------------------------------- Popovers & menu

    pub(super) fn refresh_open_popover(self: &Rc<Self>) {
        let list = &self.header.open.list;
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }
        let open_item = self.open_row("Datei öffnen…", None);
        open_item.set_action_name(Some("win.open"));
        list.append(&open_item);

        let recents = recent_files(8);
        if recents.is_empty() {
            return;
        }
        list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let heading = gtk::Label::new(Some("Zuletzt geöffnet"));
        heading.add_css_class("popover-heading");
        heading.set_xalign(0.0);
        list.append(&heading);
        for (name, path) in recents {
            let button = self.open_row(&name, Some(&path.display().to_string()));
            let s = self.clone();
            button.connect_clicked(move |_| {
                let target = path.clone();
                s.confirm_unsaved_then(move |w| w.load_path(target));
            });
            list.append(&button);
        }
    }

    /// Flat row in the open popover; closes the popover when clicked.
    fn open_row(&self, label: &str, tooltip: Option<&str>) -> gtk::Button {
        let button = gtk::Button::builder()
            .label(label)
            .has_frame(false)
            .halign(gtk::Align::Start)
            .build();
        button.set_tooltip_text(tooltip);
        let popover = self.header.open.popover.clone();
        button.connect_clicked(move |_| popover.popdown());
        button
    }

    /// Rebuilds the main menu: tools row, switches, then action groups.
    pub(super) fn build_menu(self: &Rc<Self>) {
        let list = &self.header.menu.list;
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }
        let tools = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        tools.add_css_class("menu-tools");
        tools.set_margin_bottom(6);
        tools.append(&self.zoom_stepper());
        tools.append(&self.theme_row());
        list.append(&tools);
        list.append(&self.width_switch_row());
        self.append_gpu_rows(list);

        for group in MENU_GROUPS {
            list.append(&menu_separator());
            for (label, accel, action) in group {
                list.append(&self.menu_entry(label, accel, action));
            }
        }
    }

    fn zoom_stepper(&self) -> gtk::Box {
        let stepper = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        stepper.add_css_class("linked");
        let step = |label: &str, tooltip: &str, width: i32, action: &str| {
            gtk::Button::builder()
                .label(label)
                .tooltip_text(tooltip)
                .width_request(width)
                .action_name(action)
                .build()
        };
        let zoom_button = step(
            &format!("{} %", self.zoom.percent()),
            "Zoom auf 100 % zurücksetzen (Ctrl+0)",
            66,
            "win.zoom-reset",
        );
        stepper.append(&step("−", "Verkleinern (Ctrl+-)", 38, "win.zoom-out"));
        stepper.append(&zoom_button);
        stepper.append(&step("+", "Vergrößern (Ctrl++)", 38, "win.zoom-in"));
        *self.zoom_button.borrow_mut() = zoom_button;
        stepper
    }

    fn theme_row(self: &Rc<Self>) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        row.add_css_class("linked");
        row.set_halign(gtk::Align::End);
        row.set_hexpand(true);
        let mut buttons: Vec<gtk::ToggleButton> = Vec::with_capacity(ThemeMode::ALL.len());
        for mode in ThemeMode::ALL {
            let button = gtk::ToggleButton::builder()
                .icon_name(mode.icon())
                .tooltip_text(mode.label())
                .active(mode == self.theme_mode.get())
                .width_request(40)
                .build();
            if let Some(first) = buttons.first() {
                button.set_group(Some(first));
            }
            let s = self.clone();
            button.connect_toggled(move |btn| {
                if !s.syncing_widgets.get() && btn.is_active() && s.theme_mode.get() != mode {
                    s.set_theme_mode(mode);
                }
            });
            row.append(&button);
            buttons.push(button);
        }
        *self.theme_buttons.borrow_mut() = buttons;
        row
    }

    fn width_switch_row(self: &Rc<Self>) -> gtk::Box {
        let switch = gtk::Switch::builder()
            .active(self.preview.is_full_width())
            .valign(gtk::Align::Center)
            .tooltip_text(
                "Nutzt die gesamte Fenster-/Vollbildbreite z. B. für breite Tabellen (F8)",
            )
            .build();
        let s = self.clone();
        switch.connect_active_notify(move |sw| {
            if !s.syncing_widgets.get() {
                s.set_full_width(sw.is_active());
            }
        });
        let row = switch_row(
            "Volle Seitenbreite",
            "Ideal für große Tabellen im Vollbild (F8)",
            &switch,
        );
        *self.width_switch.borrow_mut() = switch;
        row
    }

    fn append_gpu_rows(self: &Rc<Self>, list: &gtk::Box) {
        let reason = crate::gpu::fallback_reason();
        let tooltip = match reason {
            Some(reason) => format!("Automatisch aus: {reason}"),
            None => "WebKit sofort wirksam, GTK-Renderer nach Neustart".to_string(),
        };
        let switch = gtk::Switch::builder()
            .active(self.settings.borrow().gpu)
            .valign(gtk::Align::Center)
            .tooltip_text(&tooltip)
            .build();
        let s = self.clone();
        switch.connect_active_notify(move |sw| s.set_gpu(sw.is_active()));
        list.append(&switch_row("GPU-Beschleunigung", &tooltip, &switch));
        if reason.is_some() {
            let note = gtk::Label::new(Some(&tooltip));
            note.set_xalign(0.0);
            note.set_wrap(true);
            note.set_max_width_chars(30);
            note.add_css_class("dim-label");
            note.add_css_class("caption");
            note.set_margin_start(10);
            note.set_margin_end(10);
            note.set_margin_bottom(4);
            list.append(&note);
        }
    }

    pub(super) fn menu_entry(
        self: &Rc<Self>,
        label: &str,
        accel: &str,
        action: &str,
    ) -> gtk::Button {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 24);
        let text = gtk::Label::new(Some(label));
        text.set_xalign(0.0);
        text.set_hexpand(true);
        row.append(&text);

        let hint = gtk::Label::new(Some(accel));
        hint.add_css_class("menu-accel");
        row.append(&hint);

        // Bound to the action, so disabled actions (e.g. no history) grey out the row.
        let button = gtk::Button::builder()
            .child(&row)
            .has_frame(false)
            .action_name(format!("win.{action}"))
            .build();
        button.add_css_class("menu-row");
        let popover = self.header.menu.popover.clone();
        button.connect_clicked(move |_| popover.popdown());
        button
    }
}

fn switch_row(label_text: &str, tooltip: &str, switch: &gtk::Switch) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.add_css_class("menu-switch-row");
    let label = gtk::Label::new(Some(label_text));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    label.set_tooltip_text(Some(tooltip));
    row.append(&label);
    row.append(switch);
    row
}

fn menu_separator() -> gtk::Separator {
    let separator = gtk::Separator::new(gtk::Orientation::Horizontal);
    separator.add_css_class("menu-sep");
    separator
}

/// Menu entries per group: (label, shortcut shown, action name).
const MENU_GROUPS: [&[(&str, &str, &str)]; 4] = [
    &[
        ("Neu", "Ctrl+N", "new"),
        ("Öffnen…", "Ctrl+O", "open"),
        ("Speichern", "Ctrl+S", "save"),
        ("Speichern unter…", "Ctrl+Shift+S", "save-as"),
        ("Drucken / PDF…", "Ctrl+P", "print"),
    ],
    &[
        ("Zurück", "Alt+←", "go-back"),
        ("Vor", "Alt+→", "go-forward"),
        ("Zum Einstieg", "Alt+Pos1", "go-start"),
    ],
    &[
        ("Gliederung", "F7", "toc"),
        ("Suchen…", "Ctrl+F", "find"),
        ("Ersetzen…", "Ctrl+H", "find-replace"),
    ],
    &[
        ("Vollbild", "F11", "toggle-fullscreen"),
        ("Beenden", "Ctrl+Q", "quit"),
    ],
];
