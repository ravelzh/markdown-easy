//! Popovers: open/recent, outline (TOC), and the main menu.

use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;

use super::AppWindow;
use crate::io::{is_markdown_path, recent_files};
use crate::settings::ThemeMode;

impl AppWindow {
    // ------------------------------------------------------- Outline (TOC)

    pub(super) fn refresh_toc_popover(self: &Rc<Self>) {
        while let Some(child) = self.toc_list.first_child() {
            self.toc_list.remove(&child);
        }

        let heading_label = gtk::Label::new(Some("Gliederung"));
        heading_label.add_css_class("popover-heading");
        heading_label.set_xalign(0.0);
        self.toc_list.append(&heading_label);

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
            let popover = self.toc_popover.clone();
            button.connect_clicked(move |_| {
                popover.popdown();
                s.jump_to_heading(&item.id, item.line);
            });
            self.toc_list.append(&button);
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

    // --------------------------------------------------- Popovers & menu

    pub(super) fn refresh_open_popover(self: &Rc<Self>) {
        while let Some(child) = self.open_list.first_child() {
            self.open_list.remove(&child);
        }

        let open_item = gtk::Button::builder()
            .label("Datei öffnen…")
            .has_frame(false)
            .halign(gtk::Align::Start)
            .action_name("win.open")
            .build();
        {
            let popover = self.open_popover.clone();
            open_item.connect_clicked(move |_| popover.popdown());
        }
        self.open_list.append(&open_item);

        let recents = recent_files(8);
        if recents.is_empty() {
            return;
        }

        self.open_list
            .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let heading = gtk::Label::new(Some("Zuletzt geöffnet"));
        heading.add_css_class("popover-heading");
        heading.set_xalign(0.0);
        self.open_list.append(&heading);

        for (name, path) in recents {
            if !is_markdown_path(&path) {
                continue;
            }
            let button = gtk::Button::builder()
                .label(&name)
                .has_frame(false)
                .halign(gtk::Align::Start)
                .tooltip_text(path.display().to_string())
                .build();
            let s = self.clone();
            let popover = self.open_popover.clone();
            button.connect_clicked(move |_| {
                popover.popdown();
                let target = path.clone();
                s.confirm_unsaved_then(move |w| w.load_path(target));
            });
            self.open_list.append(&button);
        }
    }

    pub(super) fn build_menu(self: &Rc<Self>) {
        let list = &self.menu_list;
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }

        let tools = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        tools.add_css_class("menu-tools");
        tools.set_margin_bottom(6);

        let stepper = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        stepper.add_css_class("linked");

        let zoom_out = gtk::Button::builder()
            .label("−")
            .tooltip_text("Verkleinern (Ctrl+-)")
            .width_request(38)
            .action_name("win.zoom-out")
            .build();
        let zoom_button = gtk::Button::builder()
            .label(format!("{} %", self.zoom.percent()))
            .tooltip_text("Zoom auf 100 % zurücksetzen (Ctrl+0)")
            .width_request(66)
            .action_name("win.zoom-reset")
            .build();
        let zoom_in = gtk::Button::builder()
            .label("+")
            .tooltip_text("Vergrößern (Ctrl++)")
            .width_request(38)
            .action_name("win.zoom-in")
            .build();

        stepper.append(&zoom_out);
        stepper.append(&zoom_button);
        stepper.append(&zoom_in);
        *self.zoom_button.borrow_mut() = zoom_button;
        tools.append(&stepper);

        let theme_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        theme_row.add_css_class("linked");
        theme_row.set_halign(gtk::Align::End);
        theme_row.set_hexpand(true);

        let mut theme_buttons: Vec<gtk::ToggleButton> = Vec::with_capacity(3);
        for mode in ThemeMode::ALL {
            let button = gtk::ToggleButton::builder()
                .icon_name(mode.icon())
                .tooltip_text(mode.label())
                .active(mode == self.theme_mode.get())
                .width_request(40)
                .build();
            if let Some(first) = theme_buttons.first() {
                button.set_group(Some(first));
            }
            let s = self.clone();
            button.connect_toggled(move |btn| {
                if !s.syncing_widgets.get() && btn.is_active() && s.theme_mode.get() != mode {
                    s.set_theme_mode(mode);
                }
            });
            theme_row.append(&button);
            theme_buttons.push(button);
        }
        tools.append(&theme_row);
        *self.theme_buttons.borrow_mut() = theme_buttons;
        list.append(&tools);

        let width_switch = gtk::Switch::builder()
            .active(self.preview.is_full_width())
            .valign(gtk::Align::Center)
            .tooltip_text(
                "Nutzt die gesamte Fenster-/Vollbildbreite z. B. für breite Tabellen (F8)",
            )
            .build();
        {
            let s = self.clone();
            width_switch.connect_active_notify(move |sw| {
                if !s.syncing_widgets.get() {
                    s.set_full_width(sw.is_active());
                }
            });
        }
        list.append(&switch_row(
            "Volle Seitenbreite",
            "Ideal für große Tabellen im Vollbild (F8)",
            &width_switch,
        ));
        *self.width_switch.borrow_mut() = width_switch;

        let gpu_tooltip = match crate::gpu::fallback_reason() {
            Some(reason) => format!("Automatisch aus: {reason}"),
            None => "WebKit sofort wirksam, GTK-Renderer nach Neustart".to_string(),
        };
        let gpu_switch = gtk::Switch::builder()
            .active(self.settings.borrow().gpu)
            .valign(gtk::Align::Center)
            .tooltip_text(&gpu_tooltip)
            .build();
        {
            let s = self.clone();
            gpu_switch.connect_active_notify(move |sw| s.set_gpu(sw.is_active()));
        }
        list.append(&switch_row("GPU-Beschleunigung", &gpu_tooltip, &gpu_switch));
        if let Some(reason) = crate::gpu::fallback_reason() {
            let note = gtk::Label::new(Some(&format!("Automatisch aus: {reason}")));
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

        let groups: [&[(&str, &str, &str)]; 3] = [
            &[
                ("Neu", "Ctrl+N", "new"),
                ("Öffnen…", "Ctrl+O", "open"),
                ("Speichern", "Ctrl+S", "save"),
                ("Speichern unter…", "Ctrl+Shift+S", "save-as"),
                ("Drucken / PDF…", "Ctrl+P", "print"),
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

        for group in groups {
            list.append(&menu_separator());
            for (label, accel, action) in group {
                list.append(&self.menu_entry(label, accel, action));
            }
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

        let button = gtk::Button::builder().child(&row).has_frame(false).build();
        button.add_css_class("menu-row");

        let s = self.clone();
        let popover = self.menu_popover.clone();
        let action = action.to_string();
        button.connect_clicked(move |_| {
            popover.popdown();
            if let Some(act) = s.window.lookup_action(&action) {
                act.activate(None);
            }
        });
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
